#![allow(unsafe_op_in_unsafe_fn)]
use windows::Win32::Graphics::GdiPlus::*;
use windows::core::w;
use windows::core::PCWSTR;
use std::result::Result::{Ok, Err};

use crate::data::*;

pub const PAD: i32 = 6;
pub const BAR_H: i32 = 88;
pub const CAL_H: i32 = 336;
pub const FC_H: i32 = 286;
pub const SET_H: i32 = 342;
pub const CARD_R: f32 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    None,
    Calendar,
    Forecast,
    Settings,
}

impl Panel {
    pub fn extra_h(self) -> i32 {
        match self {
            Panel::None => 0,
            Panel::Calendar => CAL_H,
            Panel::Forecast => FC_H,
            Panel::Settings => SET_H,
        }
    }
}

pub fn win_size(cfg: &Config, panel: Panel) -> (i32, i32) {
    (cfg.width as i32 + PAD * 2, BAR_H + panel.extra_h() + PAD * 2)
}

pub fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

pub struct Painter {
    g: *mut GpGraphics,
    family: *mut GpFontFamily,
}

impl Painter {
    pub unsafe fn new(graphics: *mut GpGraphics) -> Option<Self> {
        let mut family: *mut GpFontFamily = std::ptr::null_mut();
        let hr = GdipCreateFontFamilyFromName(
            w!("Microsoft YaHei UI"),
            std::ptr::null_mut(),
            &mut family,
        );
        if hr != Status(0) || family.is_null() {
            let _ = GdipCreateFontFamilyFromName(
                w!("Segoe UI"),
                std::ptr::null_mut(),
                &mut family,
            );
        }
        if family.is_null() { return None; }
        unsafe {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAliasGridFit);
            GdipSetCompositingMode(graphics, CompositingModeSourceOver);
        }
        Some(Self { g: graphics, family })
    }

    unsafe fn free(&mut self) {
        if !self.family.is_null() {
            let _ = GdipDeleteFontFamily(self.family);
            self.family = std::ptr::null_mut();
        }
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        unsafe { self.free() };
    }
}

impl Painter {

    unsafe fn brush(&self, color: u32) -> *mut GpSolidFill {
        let mut b: *mut GpSolidFill = std::ptr::null_mut();
        let _ = GdipCreateSolidFill(color, &mut b);
        b
    }

    pub unsafe fn rect(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let b = self.brush(color);
        let _ = GdipFillRectangle(self.g, b as *mut GpBrush, x, y, w, h);
        let _ = GdipDeleteBrush(b as *mut GpBrush);
    }

    pub unsafe fn ellipse(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let b = self.brush(color);
        let _ = GdipFillEllipse(self.g, b as *mut GpBrush, x, y, w, h);
        let _ = GdipDeleteBrush(b as *mut GpBrush);
    }

    pub unsafe fn round_path(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
        let mut path: *mut GpPath = std::ptr::null_mut();
        let _ = GdipCreatePath(FillModeAlternate, &mut path);
        let d = r * 2.0;
        let _ = GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        let _ = GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        let _ = GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        let _ = GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        let _ = GdipClosePathFigure(path);
        path
    }

    pub unsafe fn round_rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: u32, stroke: Option<(u32, f32)>) {
        let path = self.round_path(x, y, w, h, r);
        if fill != 0 {
            let b = self.brush(fill);
            let _ = GdipFillPath(self.g, b as *mut GpBrush, path);
            let _ = GdipDeleteBrush(b as *mut GpBrush);
        }
        if let Some((c, sw)) = stroke {
            let mut p: *mut GpPen = std::ptr::null_mut();
            let _ = GdipCreatePen1(c, sw, UnitPixel, &mut p);
            let _ = GdipDrawPath(self.g, p, path);
            let _ = GdipDeletePen(p);
        }
        let _ = GdipDeletePath(path);
    }

    pub unsafe fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: u32, width: f32) {
        let mut p: *mut GpPen = std::ptr::null_mut();
        let _ = GdipCreatePen1(color, width, UnitPixel, &mut p);
        let _ = GdipDrawLine(self.g, p, x1, y1, x2, y2);
        let _ = GdipDeletePen(p);
    }

    pub unsafe fn text(&self, s: &str, x: f32, y: f32, w: f32, h: f32, size: f32, bold: bool, color: u32, align: i32) {
        let style = if bold { 1 } else { 0 };
        let mut font: *mut GpFont = std::ptr::null_mut();
        if GdipCreateFont(self.family, size, style, UnitPixel, &mut font) != Status(0) || font.is_null() {
            return;
        }
        let mut fmt: *mut GpStringFormat = std::ptr::null_mut();
        if GdipCreateStringFormat(0x1000, 0x0804, &mut fmt) != Status(0) || fmt.is_null() {
            let _ = GdipDeleteFont(font);
            return;
        }
        let a = match align { 1 => StringAlignmentCenter, 2 => StringAlignmentFar, _ => StringAlignmentNear };
        let _ = GdipSetStringFormatAlign(fmt, a);
        let _ = GdipSetStringFormatLineAlign(fmt, StringAlignmentCenter);
        let b = self.brush(color);
        let rect = RectF { X: x, Y: y, Width: w, Height: h };
        let mut wide: Vec<u16> = s.encode_utf16().collect();
        wide.push(0); // GdipDrawString 需要明确的 NUL 结尾，否则会越界读栈内存产生乱码
        let _ = GdipDrawString(self.g, PCWSTR(wide.as_ptr()), wide.len() as i32 - 1, font, &rect, fmt, b as *mut GpBrush);
        let _ = GdipDeleteBrush(b as *mut GpBrush);
        let _ = GdipDeleteStringFormat(fmt);
        let _ = GdipDeleteFont(font);
    }

    pub unsafe fn weather_icon(&self, cx: f32, cy: f32, r: f32, code: i32) {
        let sunny = argb(255, 255, 196, 76);
        let cloud = argb(240, 222, 232, 245);
        let rain = argb(255, 110, 185, 255);
        let snow = argb(255, 235, 245, 255);
        let is_rain = matches!(code, 51..=67 | 80..=82 | 95..=99);
        let is_snow = matches!(code, 71..=77 | 85 | 86);
        let is_cloud = code >= 1;

        if !is_cloud || code == 1 || code == 2 {
            // sun
            self.ellipse(cx - r * 0.42, cy - r * 0.42, r * 0.84, r * 0.84, sunny);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::PI / 4.0;
                let x1 = cx + a.cos() * r * 0.58;
                let y1 = cy + a.sin() * r * 0.58;
                let x2 = cx + a.cos() * r * 0.82;
                let y2 = cy + a.sin() * r * 0.82;
                self.line(x1, y1, x2, y2, sunny, 1.6);
            }
        }
        if is_cloud {
            self.ellipse(cx - r * 0.55, cy - r * 0.12, r * 0.72, r * 0.56, cloud);
            self.ellipse(cx - r * 0.15, cy - r * 0.42, r * 0.80, r * 0.72, cloud);
            self.ellipse(cx + r * 0.28, cy - r * 0.08, r * 0.68, r * 0.56, cloud);
            self.rect(cx - r * 0.5, cy + r * 0.08, r * 1.4, r * 0.34, cloud);
        }
        if is_rain {
            for dx in [-0.35, 0.0, 0.35] {
                self.line(cx + dx * r, cy + r * 0.48, cx + dx * r - 2.0, cy + r * 0.82, rain, 2.0);
            }
        } else if is_snow {
            for dx in [-0.35, 0.05, 0.4] {
                self.ellipse(cx + dx * r - 2.0, cy + r * 0.52, 4.0, 4.0, snow);
            }
        }
    }
}

pub struct ViewState {
    pub cfg: Config,
    pub panel: Panel,
    pub now: LocalDateTime,
    pub weather: Weather,
    pub cal_year: i32,
    pub cal_month: u32,
    pub city_input: String,
    pub editing_city: bool,
    pub hover: Option<(i32, i32)>,
}

pub const CITIES: [(&str, f64, f64); 6] = [
    ("北京", 39.9042, 116.4074),
    ("上海", 31.2304, 121.4737),
    ("广州", 23.1291, 113.2644),
    ("深圳", 22.5431, 114.0579),
    ("杭州", 30.2741, 120.1551),
    ("成都", 30.5728, 104.0668),
];

pub unsafe fn render(p: &Painter, st: &ViewState) {
    let (win_w, win_h) = win_size(&st.cfg, st.panel);
    let a = 255u8; // 整体透明度由 SetLayeredWindowAttributes 控制
    let cw = win_w - PAD * 2;
    let ch = win_h - PAD * 2;
    let x = PAD as f32;
    let y = PAD as f32;

    // 阴影
    for i in (1..=5).rev() {
        let o = i as f32;
        p.round_rect(x - o * 0.4, y + o * 0.5, cw as f32 + o * 0.8, ch as f32 + o * 0.3,
            CARD_R + o * 0.3, argb(16, 0, 0, 0), None);
    }
    // 卡片
    p.round_rect(x, y, cw as f32, ch as f32, CARD_R,
        argb(a, 28, 32, 42), Some((argb((a as f32 * 0.55) as u8, 255, 255, 255), 1.0)));
    // 顶部高光
    p.line(x + 14.0, y + 1.0, x + cw as f32 - 14.0, y + 1.0, argb(30, 255, 255, 255), 1.0);

    draw_bar(p, st, x, y, cw as f32);
    match st.panel {
        Panel::None => {}
        Panel::Calendar => draw_calendar(p, st, x, y + BAR_H as f32, cw as f32),
        Panel::Forecast => draw_forecast(p, st, x, y + BAR_H as f32, cw as f32),
        Panel::Settings => draw_settings(p, st, x, y + BAR_H as f32, cw as f32),
    }
}

unsafe fn draw_bar(p: &Painter, st: &ViewState, x: f32, y: f32, w: f32) {
    let n = st.now;
    let white = argb(255, 245, 248, 255);
    let muted = argb(200, 168, 178, 196);
    let accent = argb(255, 110, 190, 255);

    let split = x + w * 0.60;
    // 分割线
    p.line(split, y + 16.0, split, y + BAR_H as f32 - 16.0, argb(45, 255, 255, 255), 1.0);

    // 时间
    let hm = format!("{:02}:{:02}", n.hour, n.minute);
    p.text(&hm, x + 12.0, y + 10.0, 112.0, 38.0, 30.0, true, white, 0);
    p.text(&format!(":{:02}", n.second), x + 124.0, y + 24.0, 34.0, 20.0, 14.0, false, muted, 0);

    // 公历 + 农历
    let wd = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][n.weekday as usize];
    let date = format!("{}月{}日 {}", n.month, n.day, wd);
    p.text(&date, x + 14.0, y + 53.0, 100.0, 20.0, 12.0, false, white, 0);
    let solar = lunar_lite::SolarDate { year: n.year, month: n.month as u8, day: n.day as u8 };
    let lunar_left = lunar_lite::solar_to_lunar(solar).ok();
    let lunar_text = match lunar_left {
        Some(l) => {
            let (lab, _) = day_label(n.year, n.month, n.day, l);
            format!("{}月{}", LUNAR_MONTHS[(l.month - 1) as usize], lab)
        }
        None => String::new(),
    };
    p.text(&lunar_text, x + 114.0, y + 53.0, split - x - 118.0, 20.0, 11.0, false, muted, 0);

    // 天气
    let wx = split + 8.0;
    p.weather_icon(wx + 20.0, y + 30.0, 16.0, st.weather.code);
    let temp = if st.weather.updated { format!("{}°", st.weather.temp) } else { "--°".into() };
    p.text(&temp, wx + 42.0, y + 10.0, 60.0, 36.0, 24.0, true, white, 0);
    let desc = if st.weather.updated {
        let d = weather_desc(st.weather.code);
        if st.weather.daily.len() > 1 {
            format!("{} {}/{}°", d, st.weather.daily[0].min, st.weather.daily[0].max)
        } else { d.into() }
    } else { "获取中…".into() };
    p.text(&desc, wx + 4.0, y + 50.0, w - (wx - x) - 36.0, 20.0, 11.0, false, muted, 0);

    // 齿轮
    let gx = x + w - 28.0;
    let gy = y + 24.0;
    let gear_c = if st.panel == Panel::Settings { accent } else { muted };
    p.ellipse(gx + 5.0, gy + 5.0, 10.0, 10.0, 0);
    for i in 0..8 {
        let ang = i as f32 * std::f32::consts::PI / 4.0;
        let px = gx + 10.0 + ang.cos() * 8.0;
        let py = gy + 10.0 + ang.sin() * 8.0;
        p.line(px, py, gx + 10.0 + ang.cos() * 10.5, gy + 10.0 + ang.sin() * 10.5, gear_c, 1.8);
    }
    p.ellipse(gx + 6.0, gy + 6.0, 8.0, 8.0, gear_c);
    p.ellipse(gx + 8.2, gy + 8.2, 3.6, 3.6, argb(255, 28, 32, 42));
}

unsafe fn draw_calendar(p: &Painter, st: &ViewState, x: f32, y: f32, w: f32) {
    let white = argb(255, 245, 248, 255);
    let muted = argb(190, 168, 178, 196);
    let accent = argb(255, 110, 190, 255);
    let line = argb(40, 255, 255, 255);

    p.line(x + 12.0, y, x + w - 12.0, y, line, 1.0);

    // 月份头
    p.text(&format!("{}年{}月", st.cal_year, st.cal_month), x + 12.0, y + 8.0, 130.0, 28.0, 15.0, true, white, 1);
    p.text("‹", x + 12.0, y + 6.0, 26.0, 30.0, 22.0, false, muted, 1);
    p.text("›", x + w - 38.0, y + 6.0, 26.0, 30.0, 22.0, false, muted, 1);
    p.round_rect(x + w - 92.0, y + 11.0, 44.0, 22.0, 6.0, argb(28, 255, 255, 255), None);
    p.text("今天", x + w - 92.0, y + 11.0, 44.0, 22.0, 11.0, false, accent, 1);

    let start_y = y + 40.0;
    let cw = (w - 20.0) / 7.0;
    for (i, wd) in ["日", "一", "二", "三", "四", "五", "六"].iter().enumerate() {
        p.text(wd, x + 10.0 + i as f32 * cw, start_y, cw, 22.0, 11.0, false, muted, 1);
    }

    let first = days_from_civil(st.cal_year, st.cal_month, 1);
    let lead = ((first + 4) % 7) as i32; // 1970-01-01 周四 → +4 => 周日=0
    let lead = (lead + 7) % 7;
    let dim = days_in_month(st.cal_year, st.cal_month);
    let n = st.now;
    let today_days = days_from_civil(n.year, n.month, n.day);
    let rows = ((lead as u32 + dim + 6) / 7) as i32;

    let cell_top = start_y + 26.0;
    let cell_h = 36.0;
    for idx in 0..(rows * 7) {
        let d = idx - lead;
        let col = (idx % 7) as f32;
        let row = (idx / 7) as f32;
        let cx = x + 10.0 + col * cw;
        let cy = cell_top + row * cell_h;
        if d < 0 || d >= dim as i32 { continue; }
        let day = d as u32 + 1;
        let is_today = days_from_civil(st.cal_year, st.cal_month, day) == today_days;
        let solar = lunar_lite::SolarDate { year: st.cal_year, month: st.cal_month as u8, day: day as u8 };
        let (label, special) = lunar_lite::solar_to_lunar(solar)
            .map(|l| day_label(st.cal_year, st.cal_month, day, l))
            .unwrap_or((String::new(), false));

        if is_today {
            p.ellipse(cx + cw * 0.5 - 15.0, cy + 1.0, 30.0, 30.0, argb(230, 66, 133, 244));
        }
        let num_col = if is_today { argb(255, 255, 255, 255) } else if special { accent } else { white };
        p.text(&day.to_string(), cx, cy, cw, 20.0, 13.0, is_today || special, num_col, 1);
        let lab_col = if is_today { argb(255, 235, 245, 255) } else if special { accent } else { muted };
        p.text(&label, cx, cy + 18.0, cw, 15.0, 9.0, false, lab_col, 1);
    }
}

unsafe fn draw_forecast(p: &Painter, st: &ViewState, x: f32, y: f32, w: f32) {
    let white = argb(255, 245, 248, 255);
    let muted = argb(190, 168, 178, 196);
    let accent = argb(255, 110, 190, 255);
    p.line(x + 12.0, y, x + w - 12.0, y, argb(40, 255, 255, 255), 1.0);
    p.text(&format!("七日天气 · {}", st.cfg.city), x + 14.0, y + 8.0, w - 28.0, 26.0, 14.0, true, white, 0);
    p.line(x + 12.0, y + 36.0, x + w - 12.0, y + 36.0, argb(35, 255, 255, 255), 1.0);

    let row_h = 32.0;
    for (i, d) in st.weather.daily.iter().enumerate().take(7) {
        let ry = y + 40.0 + i as f32 * row_h;
        let wd = weekday_from_date(&d.date);
        let label = if i == 0 { "今天".to_string() } else { wd };
        p.text(&label, x + 16.0, ry, 44.0, row_h, 12.0, i == 0, if i == 0 { accent } else { white }, 0);
        p.weather_icon(x + 76.0, ry + row_h * 0.5, 11.0, d.code);
        p.text(weather_desc(d.code), x + 94.0, ry, 68.0, row_h, 11.0, false, muted, 0);
        p.text(&format!("{}°", d.min), x + w - 106.0, ry, 36.0, row_h, 12.0, false, muted, 2);
        // 温度条
        let (gmin, gmax) = st.weather.daily.iter().fold((999, -999), |(a, b), x| (a.min(x.min), b.max(x.max)));
        let span = (gmax - gmin).max(1) as f32;
        let bx = x + w - 100.0;
        let bw = 48.0;
        let l = (d.min - gmin) as f32 / span * bw;
        let r = (d.max - gmin) as f32 / span * bw;
        p.round_rect(bx, ry + 14.0, bw, 4.0, 2.0, argb(60, 255, 255, 255), None);
        if r > l {
            p.round_rect(bx + l, ry + 14.0, (r - l).max(5.0), 4.0, 2.0, argb(255, 255, 175, 85), None);
        }
        p.text(&format!("{}°", d.max), x + w - 46.0, ry, 34.0, row_h, 12.0, true, white, 2);
    }
}

fn weekday_from_date(s: &str) -> String {
    let parts: Vec<i32> = s.split('-').filter_map(|x| x.parse().ok()).collect();
    if parts.len() < 3 { return s.to_string(); }
    let z = days_from_civil(parts[0], parts[1] as u32, parts[2] as u32);
    let w = ((z + 4).rem_euclid(7)) as usize;
    ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][w].into()
}

unsafe fn draw_settings(p: &Painter, st: &ViewState, x: f32, y: f32, w: f32) {
    let white = argb(255, 245, 248, 255);
    let muted = argb(190, 168, 178, 196);
    let accent = argb(255, 110, 190, 255);
    p.line(x + 12.0, y, x + w - 12.0, y, argb(40, 255, 255, 255), 1.0);
    p.text("设置", x + 14.0, y + 6.0, 80.0, 24.0, 14.0, true, white, 0);

    // 城市快捷按钮 3x2
    let bx = x + 12.0;
    let by = y + 34.0;
    let bw = (w - 36.0) / 3.0;
    for (i, (name, _, _)) in CITIES.iter().enumerate() {
        let col = (i % 3) as f32;
        let row = (i / 3) as f32;
        let rx = bx + col * (bw + 6.0);
        let ry = by + row * 30.0;
        let sel = st.cfg.city == *name;
        p.round_rect(rx, ry, bw, 25.0, 6.0,
            if sel { argb(220, 66, 133, 244) } else { argb(28, 255, 255, 255) }, None);
        p.text(name, rx, ry, bw, 25.0, 11.0, sel, if sel { white } else { muted }, 1);
    }

    // 自定义城市输入
    let iy = by + 64.0;
    p.round_rect(bx, iy, w - 24.0, 28.0, 6.0, argb(35, 0, 0, 0),
        Some((if st.editing_city { accent } else { argb(50, 255, 255, 255) }, 1.0)));
    let input_text = if st.city_input.is_empty() { "输入城市名后按回车（如：南京）".to_string() } else { st.city_input.clone() };
    p.text(&input_text, bx + 10.0, iy, w - 44.0, 28.0, 11.0, false,
        if st.city_input.is_empty() { muted } else { white }, 0);
    p.text("↵", bx + w - 42.0, iy, 26.0, 28.0, 14.0, false, accent, 1);

    // 透明度
    let oy = iy + 40.0;
    p.text(&format!("透明度 {}%", (st.cfg.opacity * 100.0) as i32), bx, oy, 100.0, 20.0, 11.0, false, muted, 0);
    let sx = bx + 104.0;
    let sw = w - 24.0 - 104.0;
    p.round_rect(sx, oy + 8.0, sw, 4.0, 2.0, argb(55, 255, 255, 255), None);
    let frac = ((st.cfg.opacity - 0.3) / 0.7) as f32;
    p.ellipse(sx + frac * sw - 5.0, oy + 3.0, 10.0, 10.0, accent);

    // 宽度
    let wy = oy + 28.0;
    p.text(&format!("宽度 {}", st.cfg.width), bx, wy, 100.0, 20.0, 11.0, false, muted, 0);
    p.round_rect(sx, wy + 8.0, sw, 4.0, 2.0, argb(55, 255, 255, 255), None);
    let wf = (st.cfg.width as f64 - 260.0) / 180.0;
    p.ellipse(sx + ((wf * sw as f64) as f32) - 5.0, wy + 3.0, 10.0, 10.0, accent);

    // 显示模式：置顶 / 桌面（桌面模式挂在 WorkerW，不遮挡其他窗口）
    let my = wy + 28.0;
    p.text("层级", bx, my, 100.0, 24.0, 11.0, false, muted, 0);
    let mbw = 62.0;
    let mx1 = sx;
    let mx2 = sx + mbw + 8.0;
    p.round_rect(mx1, my, mbw, 24.0, 6.0,
        if !st.cfg.desktop_mode { argb(220, 66, 133, 244) } else { argb(28, 255, 255, 255) }, None);
    p.text("置顶", mx1, my, mbw, 24.0, 11.0, !st.cfg.desktop_mode,
        if !st.cfg.desktop_mode { white } else { muted }, 1);
    p.round_rect(mx2, my, mbw, 24.0, 6.0,
        if st.cfg.desktop_mode { argb(220, 66, 133, 244) } else { argb(28, 255, 255, 255) }, None);
    p.text("桌面", mx2, my, mbw, 24.0, 11.0, st.cfg.desktop_mode,
        if st.cfg.desktop_mode { white } else { muted }, 1);

    // 开机自启
    let ay = my + 28.0;
    p.text("开机自启", bx, ay, 100.0, 24.0, 11.0, false, muted, 0);
    p.round_rect(mx1, ay, mbw, 24.0, 6.0,
        if st.cfg.autostart { argb(220, 66, 133, 244) } else { argb(28, 255, 255, 255) }, None);
    p.text("开", mx1, ay, mbw, 24.0, 11.0, st.cfg.autostart,
        if st.cfg.autostart { white } else { muted }, 1);
    p.round_rect(mx2, ay, mbw, 24.0, 6.0,
        if !st.cfg.autostart { argb(220, 66, 133, 244) } else { argb(28, 255, 255, 255) }, None);
    p.text("关", mx2, ay, mbw, 24.0, 11.0, !st.cfg.autostart,
        if !st.cfg.autostart { white } else { muted }, 1);

    // 托盘图标
    let ty = ay + 28.0;
    p.text("托盘图标", bx, ty, 100.0, 24.0, 11.0, false, muted, 0);
    p.round_rect(mx1, ty, mbw, 24.0, 6.0,
        if st.cfg.tray_icon { argb(220, 66, 133, 244) } else { argb(28, 255, 255, 255) }, None);
    p.text("开", mx1, ty, mbw, 24.0, 11.0, st.cfg.tray_icon,
        if st.cfg.tray_icon { white } else { muted }, 1);
    p.round_rect(mx2, ty, mbw, 24.0, 6.0,
        if !st.cfg.tray_icon { argb(220, 66, 133, 244) } else { argb(28, 255, 255, 255) }, None);
    p.text("关", mx2, ty, mbw, 24.0, 11.0, !st.cfg.tray_icon,
        if !st.cfg.tray_icon { white } else { muted }, 1);

    // 底部按钮
    let fy = y + SET_H as f32 - 36.0;
    p.round_rect(bx, fy, 76.0, 26.0, 6.0, argb(28, 255, 255, 255), None);
    p.text("重置位置", bx, fy, 76.0, 26.0, 11.0, false, muted, 1);
    p.round_rect(bx + w - 24.0 - 62.0, fy, 62.0, 26.0, 6.0, argb(80, 220, 70, 70), None);
    p.text("退出", bx + w - 24.0 - 62.0, fy, 62.0, 26.0, 11.0, false, white, 1);
}
