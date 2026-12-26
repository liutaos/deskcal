#![allow(unsafe_op_in_unsafe_fn)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod data;
mod draw;

use std::ffi::c_void;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::ptr;
use std::sync::Mutex;

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use std::result::Result::{Ok, Err};
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use data::*;
use draw::*;

struct App {
    hwnd: HWND,
    cfg: Config,
    panel: Panel,
    weather: Weather,
    cal_year: i32,
    cal_month: u32,
    pos: (i32, i32), // physical screen coords of window top-left
    city_input: String,
    editing_city: bool,
    drag: Option<(i32, i32, i32, i32, bool)>, // down x,y, last x,y, moved
    hdc_mem: HDC,
    hbmp: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u8,
    cur_w: i32,
    cur_h: i32,
    gdiplus_token: usize,
    weather_sec: u32,
    tray_added: bool,
}

static mut APP: Option<App> = None;
static WEATHER: Mutex<Option<Weather>> = Mutex::new(None);
static CITY_GEOCODE: Mutex<Option<(String, f64, f64)>> = Mutex::new(None);

fn config_path() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_default());
    let dir = base.join("deskcal");
    let _ = fs::create_dir_all(&dir);
    dir.join("config.json")
}

fn load_config() -> Config {
    fs::read_to_string(config_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_config(cfg: &Config) {
    if let Ok(s) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(config_path(), s);
    }
}

const TRAY_MSG: u32 = WM_APP + 1;
const TRAY_ID: u32 = 1;
const TRAY_TOPMOST: usize = 1;
const TRAY_DESKTOP: usize = 2;
const TRAY_EXIT: usize = 3;

fn set_autostart(enable: bool) -> bool {
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
    }.is_err() {
        return false;
    }
    let res = if enable {
        let mut buf = [0u16; 32768];
        let n = unsafe { GetModuleFileNameW(None, &mut buf) } as usize;
        if n == 0 || n >= buf.len() {
            let _ = unsafe { RegCloseKey(hkey) };
            return false;
        }
        let cmd = format!("\"{}\"", String::from_utf16_lossy(&buf[..n]));
        let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = unsafe {
            std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2)
        };
        unsafe { RegSetValueExW(hkey, w!("DeskCal"), Some(0), REG_SZ, Some(bytes)) }
    } else {
        unsafe { RegDeleteValueW(hkey, w!("DeskCal")) }
    };
    let _ = unsafe { RegCloseKey(hkey) };
    res.is_ok()
}

unsafe fn tray_set(app: &mut App, add: bool) {
    if add == app.tray_added { return; }
    let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let icon = unsafe { LoadIconW(Some(windows::Win32::Foundation::HINSTANCE(hinst.0)), PCWSTR(1 as *const u16)) }
        .or_else(|_| unsafe { LoadIconW(None, IDI_APPLICATION) })
        .unwrap_or_default();
    let mut tip = [0u16; 128];
    for (i, ch) in "桌面日历".encode_utf16().enumerate() {
        if i + 1 < tip.len() { tip[i] = ch; }
    }
    let data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: app.hwnd,
        uID: TRAY_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY_MSG,
        hIcon: icon,
        szTip: tip,
        ..Default::default()
    };
    let _ = unsafe { Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &data) };
    app.tray_added = add;
}

unsafe fn tray_menu(app: &mut App) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let top = if !app.cfg.desktop_mode { MF_CHECKED } else { MF_UNCHECKED };
    let desk = if app.cfg.desktop_mode { MF_CHECKED } else { MF_UNCHECKED };
    let _ = unsafe { AppendMenuW(menu, MENU_ITEM_FLAGS(MF_STRING.0 | top.0), TRAY_TOPMOST, w!("置顶")) };
    let _ = unsafe { AppendMenuW(menu, MENU_ITEM_FLAGS(MF_STRING.0 | desk.0), TRAY_DESKTOP, w!("桌面")) };
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
    let _ = unsafe { AppendMenuW(menu, MF_STRING, TRAY_EXIT, w!("退出")) };
    let mut cp = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut cp) };
    let _ = unsafe { SetForegroundWindow(app.hwnd) };
    let cmd = unsafe {
        TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, cp.x, cp.y, Some(0), app.hwnd, None)
    };
    let _ = unsafe { DestroyMenu(menu) };
    let _ = unsafe { PostMessageW(Some(app.hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    match cmd.0 as usize {
        TRAY_TOPMOST => {
            if app.cfg.desktop_mode {
                app.cfg.desktop_mode = false;
                save_config(&app.cfg);
                unsafe { apply_mode(app) };
            }
        }
        TRAY_DESKTOP => {
            if !app.cfg.desktop_mode {
                app.cfg.desktop_mode = true;
                save_config(&app.cfg);
                unsafe { apply_mode(app) };
            }
        }
        TRAY_EXIT => {
            unsafe { tray_set(app, false) };
            unsafe { PostQuitMessage(0) };
        }
        _ => {}
    }
}

fn debug_log(msg: &str) {
    let path = config_path().with_file_name("debug.txt");
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}", msg);
        let _ = f.flush();
    }
}

unsafe fn prepare_window_style(hwnd: HWND) {
    let style = WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32);
    let style = WINDOW_STYLE(
        (style.0
            & !(WS_CAPTION.0 | WS_THICKFRAME.0 | WS_SYSMENU.0
                | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0 | WS_GROUP.0 | WS_TABSTOP.0))
            | WS_POPUP.0 | WS_CLIPSIBLINGS.0 | WS_CLIPCHILDREN.0,
    );
    SetWindowLongPtrW(hwnd, GWL_STYLE, style.0 as isize);
    let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
    let ex = WINDOW_EX_STYLE(
        (ex.0 & !WS_EX_APPWINDOW.0)
            | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_LAYERED.0,
    );
    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex.0 as isize);
}

unsafe fn apply_pos(app: &mut App) {
    let (w, h) = win_size(&app.cfg, app.panel);
    // 只移动/改尺寸，不改 Z 序、不带 SWP_SHOWWINDOW，避免拖动时反复重插 Z 序导致闪烁
    let _ = SetWindowPos(
        app.hwnd, None, app.pos.0, app.pos.1, w, h,
        SWP_NOACTIVATE | SWP_NOZORDER,
    );
}

unsafe fn apply_mode(app: &mut App) -> bool {
    prepare_window_style(app.hwnd);
    // 桌面模式用 HWND_BOTTOM（顶层窗口压到普通窗口之下），不挂 WorkerW 子窗口：
    // 挂子窗口会导致本机 UpdateLayeredWindow 不合成、圆角绘制不可见。
    let z = if app.cfg.desktop_mode { HWND_BOTTOM } else { HWND_TOPMOST };
    if app.cfg.desktop_mode {
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(app.hwnd, GWL_EXSTYLE) as u32 & !WS_EX_TOPMOST.0);
        SetWindowLongPtrW(app.hwnd, GWL_EXSTYLE, ex.0 as isize);
    }
    let _ = SetWindowPos(
        app.hwnd, Some(z), 0, 0, 0, 0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
    );
    apply_pos(app);
    true
}

unsafe fn ensure_dib(app: &mut App, w: i32, h: i32) {
    if app.hbmp.0.is_null() || app.cur_w != w || app.cur_h != h {
        if !app.hbmp.0.is_null() {
            SelectObject(app.hdc_mem, app.old_bmp);
            DeleteObject(HGDIOBJ(app.hbmp.0 as *mut c_void));
        }
        let bih = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let bmi = BITMAPINFO { bmiHeader: bih, bmiColors: [RGBQUAD::default(); 1] };
        let mut bits: *mut c_void = ptr::null_mut();
        let hbmp = CreateDIBSection(
            Some(app.hdc_mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0,
        );
        if let Ok(hbmp) = hbmp {
            app.hbmp = hbmp;
            app.old_bmp = SelectObject(app.hdc_mem, HGDIOBJ(hbmp.0 as *mut c_void));
            app.bits = bits as *mut u8;
            app.cur_w = w;
            app.cur_h = h;
        }
    }
}

unsafe fn paint(app: &mut App) {
    let (w, h) = win_size(&app.cfg, app.panel);
    ensure_dib(app, w, h);
    if app.bits.is_null() { return; }
    // 底色全透明：GDI+ 在透明底上绘制抗锯齿圆角与阴影，产出每像素预乘 alpha
    for px in std::slice::from_raw_parts_mut(app.bits, (w * h * 4) as usize).chunks_exact_mut(4) {
        px[0] = 0; px[1] = 0; px[2] = 0; px[3] = 0;
    }

    let mut bitmap: *mut GpBitmap = ptr::null_mut();
    let status = GdipCreateBitmapFromScan0(
        w, h, w * 4, 0x000E200B, Some(app.bits as *const u8), &mut bitmap,
    );
    if status != Status(0) || bitmap.is_null() { return; }
    let mut g: *mut GpGraphics = ptr::null_mut();
    if GdipGetImageGraphicsContext(bitmap as *mut GpImage, &mut g) == Status(0) && !g.is_null() {
        if let Some(painter) = Painter::new(g) {
            let st = ViewState {
                cfg: app.cfg.clone(),
                panel: app.panel,
                now: now_local(),
                weather: app.weather.clone(),
                cal_year: app.cal_year,
                cal_month: app.cal_month,
                city_input: app.city_input.clone(),
                editing_city: app.editing_city,
                hover: None,
            };
            render(&painter, &st);
        }
        let _ = GdipDeleteGraphics(g);
    }
    let _ = GdipDisposeImage(bitmap as *mut GpImage);

    // 用 UpdateLayeredWindow + 每像素 alpha 合成，圆角/阴影由 GDI+ 抗锯齿生成，无 SetWindowRgn 硬边锯齿
    let mut dst = POINT { x: app.pos.0, y: app.pos.1 };
    let mut size = SIZE { cx: w, cy: h };
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: (app.cfg.opacity.clamp(0.3, 1.0) * 255.0) as u8,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let _ = UpdateLayeredWindow(
        app.hwnd, None, Some(&mut dst), Some(&mut size),
        Some(app.hdc_mem), Some(&src), COLORREF(0), Some(&blend as *const BLENDFUNCTION), ULW_ALPHA,
    );
}

fn spawn_weather(lat: f64, lon: f64) {
    std::thread::spawn(move || {
        if let Some(w) = fetch_weather(lat, lon) {
            *WEATHER.lock().unwrap() = Some(w);
        }
    });
}

fn poll_weather(app: &mut App) {
    if let Some(w) = WEATHER.lock().unwrap().take() {
        app.weather = w;
        app.weather_sec = 0;
        debug_log(&format!("weather {}° {}", app.weather.temp, weather_desc(app.weather.code)));
    }
    if let Some((name, lat, lon)) = CITY_GEOCODE.lock().unwrap().take() {
        app.cfg.city = name;
        app.cfg.latitude = lat;
        app.cfg.longitude = lon;
        save_config(&app.cfg);
        spawn_weather(lat, lon);
    }
}

fn spawn_geocode(name: String) {
    std::thread::spawn(move || {
        if let Some(r) = geocode_city(&name) {
            *CITY_GEOCODE.lock().unwrap() = Some(r);
        }
    });
}

#[derive(Debug, Clone, Copy)]
enum Hit {
    None,
    BarDate,
    BarWeather,
    Gear,
    CalPrev,
    CalNext,
    CalToday,
    SetCity(usize),
    SetInput,
    SetOpacity(f64),
    SetWidth(u32),
    SetMode(bool),
    SetAutostart(bool),
    SetTray(bool),
    SetReset,
    SetQuit,
}

fn hit_test(cfg: &Config, panel: Panel, x: i32, y: i32) -> Hit {
    let w = cfg.width as i32;
    let cx = x - PAD;
    let cy = y - PAD;
    if cx < 0 || cy < 0 || cx > w || cy > BAR_H + panel.extra_h() {
        return Hit::None;
    }
    if cy <= BAR_H {
        if cx >= w - 30 { return Hit::Gear; }
        if cx <= (w as f32 * 0.60) as i32 { return Hit::BarDate; }
        return Hit::BarWeather;
    }
    let py = cy - BAR_H;
    match panel {
        Panel::None => Hit::None,
        Panel::Calendar => {
            if py < 40 {
                if cx < 40 { return Hit::CalPrev; }
                if cx > w - 40 { return Hit::CalNext; }
                if cx >= w - 92 && cx <= w - 48 && py >= 11 && py <= 33 { return Hit::CalToday; }
                return Hit::None;
            }
            Hit::None
        }
        Panel::Forecast => Hit::None,
        Panel::Settings => {
            let bx = 12.0;
            let bw = (w as f32 - 36.0) / 3.0;
            if py >= 34 && py < 94 {
                for i in 0..6 {
                    let col = (i % 3) as f32;
                    let row = (i / 3) as f32;
                    let rx = bx + col * (bw + 6.0);
                    let ry = 34.0 + row * 30.0;
                    if cx as f32 >= rx && cx as f32 <= rx + bw && py as f32 >= ry && py as f32 <= ry + 25.0 {
                        return Hit::SetCity(i);
                    }
                }
                return Hit::None;
            }
            let iy = 34.0 + 64.0;
            if py as f32 >= iy && py as f32 <= iy + 28.0 { return Hit::SetInput; }
            let oy = iy + 40.0;
            if py as f32 >= oy && py as f32 <= oy + 20.0 {
                let frac = ((cx as f32 - (bx + 104.0)) / (w as f32 - 24.0 - 104.0)).clamp(0.0, 1.0);
                return Hit::SetOpacity(0.3 + frac as f64 * 0.7);
            }
            let wy = oy + 28.0;
            if py as f32 >= wy && py as f32 <= wy + 20.0 {
                let frac = ((cx as f32 - (bx + 104.0)) / (w as f32 - 24.0 - 104.0)).clamp(0.0, 1.0);
                return Hit::SetWidth((260.0 + frac as f64 * 180.0).round() as u32);
            }
            let my = wy + 28.0;
            if py as f32 >= my && py as f32 <= my + 24.0 {
                let sx = bx + 104.0;
                if cx as f32 >= sx && cx as f32 <= sx + 62.0 { return Hit::SetMode(false); }
                if cx as f32 >= sx + 70.0 && cx as f32 <= sx + 132.0 { return Hit::SetMode(true); }
            }
            let ay = my + 28.0;
            if py as f32 >= ay && py as f32 <= ay + 24.0 {
                let sx = bx + 104.0;
                if cx as f32 >= sx && cx as f32 <= sx + 62.0 { return Hit::SetAutostart(true); }
                if cx as f32 >= sx + 70.0 && cx as f32 <= sx + 132.0 { return Hit::SetAutostart(false); }
            }
            let ty = ay + 28.0;
            if py as f32 >= ty && py as f32 <= ty + 24.0 {
                let sx = bx + 104.0;
                if cx as f32 >= sx && cx as f32 <= sx + 62.0 { return Hit::SetTray(true); }
                if cx as f32 >= sx + 70.0 && cx as f32 <= sx + 132.0 { return Hit::SetTray(false); }
            }
            let fy = SET_H as f32 - 36.0;
            if py as f32 >= fy && py as f32 <= fy + 26.0 {
                if cx <= 88 { return Hit::SetReset; }
                if cx >= w - 86 { return Hit::SetQuit; }
            }
            Hit::None
        }
    }
}

unsafe fn on_click(app: &mut App, x: i32, y: i32) {
    let hit = hit_test(&app.cfg, app.panel, x, y);
    let now = now_local();
    match hit {
        Hit::BarDate => {
            app.panel = if app.panel == Panel::Calendar { Panel::None } else { Panel::Calendar };
            app.cal_year = now.year;
            app.cal_month = now.month;
            app.editing_city = false;
            apply_pos(app);
        }
        Hit::BarWeather => {
            app.panel = if app.panel == Panel::Forecast { Panel::None } else { Panel::Forecast };
            app.editing_city = false;
            apply_pos(app);
        }
        Hit::Gear => {
            app.panel = if app.panel == Panel::Settings { Panel::None } else { Panel::Settings };
            app.editing_city = false;
            apply_pos(app);
        }
        Hit::CalPrev => {
            if app.cal_month == 1 { app.cal_month = 12; app.cal_year -= 1; }
            else { app.cal_month -= 1; }
        }
        Hit::CalNext => {
            if app.cal_month == 12 { app.cal_month = 1; app.cal_year += 1; }
            else { app.cal_month += 1; }
        }
        Hit::CalToday => { app.cal_year = now.year; app.cal_month = now.month; }
        Hit::SetCity(i) => {
            let (name, lat, lon) = CITIES[i];
            app.cfg.city = name.into();
            app.cfg.latitude = lat;
            app.cfg.longitude = lon;
            save_config(&app.cfg);
            spawn_weather(lat, lon);
        }
        Hit::SetInput => {
            app.editing_city = true;
            app.city_input.clear();
            // WS_EX_NOACTIVATE 窗口需要显式激活 + 设焦点，否则收不到 WM_CHAR
            unsafe {
                let _ = SetForegroundWindow(app.hwnd);
                let _ = SetFocus(Some(app.hwnd));
            }
        }
        Hit::SetOpacity(v) => { app.cfg.opacity = v; save_config(&app.cfg); }
        Hit::SetWidth(v) => { app.cfg.width = v; save_config(&app.cfg); apply_pos(app); }
        Hit::SetMode(desktop) => {
            app.cfg.desktop_mode = desktop;
            save_config(&app.cfg);
            unsafe {
                apply_mode(app);
                // 切换层级后短时多次校正位置
                SetTimer(Some(app.hwnd), 3, 300, None);
            }
        }
        Hit::SetAutostart(on) => {
            app.cfg.autostart = on;
            set_autostart(on);
            save_config(&app.cfg);
        }
        Hit::SetTray(on) => {
            app.cfg.tray_icon = on;
            unsafe { tray_set(app, on) };
            save_config(&app.cfg);
        }
        Hit::SetReset => {
            app.cfg.x = -1;
            app.cfg.y = 140;
            save_config(&app.cfg);
            let scale = GetDpiForSystem() as f64 / 96.0;
            let (w, _) = win_size(&app.cfg, app.panel);
            app.pos = (GetSystemMetrics(SM_CXSCREEN) - w - (28.0 * scale).round() as i32, (24.0 * scale).round() as i32);
            apply_pos(app);
        }
        Hit::SetQuit => { PostQuitMessage(0); return; }
        Hit::None => {
            if app.editing_city {
                app.editing_city = false;
                app.city_input.clear();
            }
        }
    }
    unsafe { paint(app) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = unsafe { APP.as_mut() };
    let Some(app) = app else { return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) } };
    match msg {
        WM_DESTROY => {
            unsafe { tray_set(app, false) };
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        msg if msg == TRAY_MSG => {
            let ev = lparam.0 as u32;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
                unsafe { tray_menu(app) };
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            // 显式声明箭头光标，避免系统等待光标残留在顶层浮窗上一直转圈
            if (lparam.0 & 0xffff) as u32 == HTCLIENT as u32 {
                unsafe {
                    let _ = SetCursor(LoadCursorW(None, IDC_ARROW).ok());
                }
                LRESULT(1)
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_PAINT => {
            // 分层窗口由 UpdateLayeredWindow 直接合成，不走 WM_PAINT/BitBlt
            let mut ps = PAINTSTRUCT::default();
            unsafe { BeginPaint(hwnd, &mut ps); EndPaint(hwnd, &ps); }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let mut cp = POINT { x: 0, y: 0 };
            unsafe { GetCursorPos(&mut cp) };
            // (按下点 x, 按下点 y, 上帧 x, 上帧 y, 是否已进入拖动)
            app.drag = Some((cp.x, cp.y, cp.x, cp.y, false));
            unsafe { let _ = SetCapture(hwnd); };
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let drag = app.drag.take();
            if let Some((down_x, down_y, mut lx, mut ly, mut moved)) = drag {
                let mut cp = POINT { x: 0, y: 0 };
                unsafe { GetCursorPos(&mut cp) };
                // 判定用「相对按下点的累计位移」，否则慢拖每步 <4px 永远触发不了
                if !moved && ((cp.x - down_x).abs() > 4 || (cp.y - down_y).abs() > 4) {
                    moved = true;
                    lx = down_x;
                    ly = down_y;
                }
                if moved {
                    let dx = cp.x - lx;
                    let dy = cp.y - ly;
                    app.pos.0 += dx;
                    app.pos.1 += dy;
                    let scale = GetDpiForSystem() as f64 / 96.0;
                    app.cfg.x = (app.pos.0 as f64 / scale).round() as i32;
                    app.cfg.y = (app.pos.1 as f64 / scale).round() as i32;
                    // 拖动中只移动窗口，不写磁盘、不重绘、不碰 Z 序
                    unsafe { apply_pos(app) };
                }
                lx = cp.x;
                ly = cp.y;
                app.drag = Some((down_x, down_y, lx, ly, moved));
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            unsafe { let _ = ReleaseCapture(); };
            let x = (lparam.0 & 0xffff) as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as i32;
            if let Some((_, _, _, _, moved)) = app.drag.take() {
                if moved {
                    save_config(&app.cfg);
                    unsafe { paint(app) };
                } else {
                    unsafe { on_click(app, x, y) };
                }
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if app.editing_city {
                let ch = (wparam.0 & 0xffff) as u32;
                if ch == 13 {
                    let name = app.city_input.trim().to_string();
                    app.editing_city = false;
                    app.city_input.clear();
                    if !name.is_empty() {
                        spawn_geocode(name);
                    }
                } else if ch == 27 {
                    app.editing_city = false;
                    app.city_input.clear();
                } else if ch == 8 {
                    app.city_input.pop();
                } else if ch >= 32 {
                    if let Some(c) = char::from_u32(ch) { app.city_input.push(c); }
                }
                unsafe { paint(app) };
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if app.panel == Panel::Calendar {
                let delta = (wparam.0 as i32) >> 16;
                if delta > 0 {
                    if app.cal_month == 1 { app.cal_month = 12; app.cal_year -= 1; }
                    else { app.cal_month -= 1; }
                } else if app.cal_month == 12 { app.cal_month = 1; app.cal_year += 1; }
                else { app.cal_month += 1; }
                unsafe { paint(app) };
            }
            LRESULT(0)
        }
        WM_TIMER => {
            let tid = wparam.0 as usize;
            if tid == 3 {
                unsafe { apply_pos(app) };
                static TICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if TICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 12 {
                    unsafe { KillTimer(Some(hwnd), 3) };
                    TICKS.store(0, std::sync::atomic::Ordering::Relaxed);
                }
            } else if tid == 1 {
                unsafe { poll_weather(app) };
                app.weather_sec += 1;
                let interval = app.cfg.refresh_min.max(1) * 60;
                if app.weather_sec >= interval {
                    app.weather_sec = 0;
                    spawn_weather(app.cfg.latitude, app.cfg.longitude);
                }
                if app.drag.is_none() { unsafe { paint(app) }; }
            } else if tid == 2 {
                // 只在层级标志与设定不一致时才修正，避免每 5 秒无条件重插 Z 序造成周期性闪烁
                unsafe {
                    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                    let topmost = (ex & WS_EX_TOPMOST.0) != 0;
                    if topmost == app.cfg.desktop_mode {
                        let new_ex = WINDOW_EX_STYLE(
                            if app.cfg.desktop_mode { ex & !WS_EX_TOPMOST.0 } else { ex | WS_EX_TOPMOST.0 }
                        );
                        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex.0 as isize);
                        let z = if app.cfg.desktop_mode { HWND_BOTTOM } else { HWND_TOPMOST };
                        let _ = SetWindowPos(hwnd, Some(z), 0, 0, 0, 0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
                    }
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe fn init_gdiplus() -> Option<usize> {
    let mut token: usize = 0;
    let input = GdiplusStartupInput {
        GdiplusVersion: 1,
        DebugEventCallback: 0,
        SuppressBackgroundThread: BOOL(0),
        SuppressExternalCodecs: BOOL(0),
    };
    let st = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
    if st == Status(0) { Some(token) } else { None }
}

fn main() {
    // 进程声明 DPI 感知，保证 GetSystemMetrics 与 GetDpiForSystem 坐标系一致
    unsafe { let _ = SetProcessDPIAware(); }
    unsafe { let _ = OleInitialize(None); }
    unsafe {
        if CreateMutexW(None, true, w!("Local\\DeskCal_Junjie_SingleInstance")).is_err()
            || GetLastError() == windows::Win32::Foundation::ERROR_ALREADY_EXISTS
        {
            return;
        }
    }
    let gdiplus_token = match unsafe { init_gdiplus() } {
        Some(t) => t,
        None => { debug_log("gdiplus init failed"); return; }
    };

    let cfg = load_config();
    let scale = unsafe { GetDpiForSystem() } as f64 / 96.0;
    let (w, h) = win_size(&cfg, Panel::None);
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let margin = (28.0 * scale).round() as i32;
    let pos = if cfg.x < 0 {
        (screen_w - w - margin, (cfg.y as f64 * scale).round() as i32)
    } else {
        ((cfg.x as f64 * scale).round() as i32, (cfg.y as f64 * scale).round() as i32)
    };
    let pos = (pos.0, pos.1.clamp(0, screen_h - h));

    let hinstance = unsafe { GetModuleHandleW(None) }.unwrap();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: windows::Win32::Foundation::HINSTANCE(hinstance.0),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        hIcon: unsafe { LoadIconW(Some(windows::Win32::Foundation::HINSTANCE(hinstance.0)), PCWSTR(1 as *const u16)).unwrap_or_default() },
        lpszClassName: w!("DeskCalGdi"),
        style: CS_HREDRAW | CS_VREDRAW,
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("DeskCalGdi"), w!("DeskCal"),
            WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
            pos.0, pos.1, w, h,
            None, None, Some(windows::Win32::Foundation::HINSTANCE(hinstance.0)), None,
        )
    }.expect("window create failed");

    let hdc_mem = unsafe { CreateCompatibleDC(None) };
    let now = now_local();
    let app = App {
        hwnd,
        cfg,
        panel: Panel::None,
        weather: Weather::default(),
        cal_year: now.year,
        cal_month: now.month,
        pos,
        city_input: String::new(),
        editing_city: false,
        drag: None,
        hdc_mem,
        hbmp: HBITMAP(ptr::null_mut()),
        old_bmp: HGDIOBJ(ptr::null_mut()),
        bits: ptr::null_mut(),
        cur_w: 0,
        cur_h: 0,
        gdiplus_token,
        weather_sec: 0,
        tray_added: false,
    };
    unsafe { APP = Some(app) };

    let app = unsafe { APP.as_mut().unwrap() };
    if app.cfg.autostart { set_autostart(true); }
    unsafe { tray_set(app, app.cfg.tray_icon) };
    let attached = unsafe { apply_mode(app) };
    unsafe { SetTimer(Some(hwnd), 3, 300, None) };
    debug_log(&format!("start attached={} pos=({},{}) size={}x{}", attached, pos.0, pos.1, w, h));
    unsafe { paint(app) };
    spawn_weather(app.cfg.latitude, app.cfg.longitude);
    unsafe {
        SetTimer(Some(hwnd), 1, 1000, None);
        SetTimer(Some(hwnd), 2, 5000, None);
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0).as_bool() } {
        unsafe { TranslateMessage(&msg) };
        unsafe { DispatchMessageW(&msg) };
    }
    unsafe { GdiplusShutdown(app.gdiplus_token) };
    debug_log("exit");
}
