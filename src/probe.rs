#![allow(unsafe_op_in_unsafe_fn)]
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::mpsc;

use windows::core::{w, PCWSTR, Interface};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::WindowsAndMessaging::*;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;

fn log(s: &str) {
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(r"C:\Users\pc\AppData\Roaming\deskcal\probe.log")
        .unwrap();
    let _ = writeln!(f, "{}", s);
}

fn main() {
    unsafe { let _ = OleInitialize(None); }
    log("start");
    let (tx, rx) = mpsc::channel();
    let hr = unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR::null(),
            None,
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |e, env| {
                log(&format!("env callback {:?}", e));
                tx.send((e, env)).unwrap();
                Ok(())
            })),
        )
    };
    log(&format!("CreateEnv hr={:?}", hr));
    let (e, env) = webview2_com::wait_with_pump(rx).unwrap();
    if e.is_err() || env.is_none() { log("env failed"); return; }
    let env = env.unwrap();
    log("env ok");

    let hwnd = unsafe { CreateWindowExW(
        WS_EX_OVERLAPPEDWINDOW,
        w!("STATIC"),
        w!("probe"),
        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
        100, 100, 400, 300,
        None, None, None, None,
    ) }.unwrap();
    log(&format!("hwnd {:?}", hwnd));

    let (tx2, rx2) = mpsc::channel();
    let hr2 = unsafe {
        env.CreateCoreWebView2Controller(
            hwnd,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |e2, c| {
                log(&format!("controller callback {:?} {:?}", e2, c.is_some()));
                tx2.send((e2, c)).unwrap();
                Ok(())
            })),
        )
    };
    log(&format!("CreateController hr={:?}", hr2));
    let (e2, c) = webview2_com::wait_with_pump(rx2).unwrap();
    log(&format!("controller result {:?} {:?}", e2, c.is_some()));
    if let Some(c) = c.as_ref() {
        let wv = unsafe { c.CoreWebView2().unwrap() };
        let mut tok: i64 = 0;
        let (txn, rxn) = mpsc::channel();
        let txn_timeout = txn.clone();
        unsafe {
            wv.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    let mut ok = windows::core::BOOL(0);
                    if let Some(args) = args { let _ = args.IsSuccess(&mut ok); }
                    let _ = txn.send(ok.as_bool());
                    Ok(())
                })),
                &mut tok,
            ).unwrap();
            wv.NavigateToString(&windows::core::HSTRING::from("<h1>PROBE OK</h1>")).unwrap();
        }
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_secs(4)); let _ = txn_timeout.send(false); });
        let nav_ok = webview2_com::wait_with_pump(rxn).unwrap_or(false);
        log(&format!("probe navigation success={}", nav_ok));
    }

    // Test wry's exact path: Environment10 + ControllerOptions3 transparent background
    let env10: ICoreWebView2Environment10 = env.cast().unwrap();
    let opts = unsafe { env10.CreateCoreWebView2ControllerOptions().unwrap() };
    let opts3: ICoreWebView2ControllerOptions3 = opts.cast().unwrap();
    unsafe { opts3.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { R: 0, G: 0, B: 0, A: 0 }).unwrap() };
    unsafe { opts.SetIsInPrivateModeEnabled(false).unwrap() };
    let hwnd2 = unsafe { CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("STATIC"), w!("probe2"), WS_POPUP | WS_VISIBLE,
        100, 100, 330, 88, None, None, None, None,
    ) }.unwrap();
    let (tx3, rx3) = mpsc::channel();
    let hr3 = unsafe {
        env10.CreateCoreWebView2ControllerWithOptions(
            hwnd2, &opts,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |e3, c3| {
                log(&format!("controller2 callback {:?} {:?}", e3, c3.is_some()));
                tx3.send((e3, c3)).unwrap();
                Ok(())
            })),
        )
    };
    log(&format!("CreateController2 hr={:?}", hr3));
    let (e3, c3) = webview2_com::wait_with_pump(rx3).unwrap();
    log(&format!("controller2 result {:?} {:?}", e3, c3.is_some()));

    // Test tao window HWND
    let el = tao::event_loop::EventLoop::new();
    let win = tao::window::WindowBuilder::new()
        .with_title("tao probe")
        .with_inner_size(tao::dpi::LogicalSize::new(330.0, 88.0))
        .with_decorations(false)
        .with_transparent(true)
        .build(&el)
        .unwrap();
    let raw = tao::platform::windows::WindowExtWindows::hwnd(&win) as *mut std::ffi::c_void;
    let tao_hwnd = windows::Win32::Foundation::HWND(raw);
    log(&format!("tao hwnd {:?}", tao_hwnd));
    let (tx4, rx4) = mpsc::channel();
    let hr4 = unsafe {
        env10.CreateCoreWebView2ControllerWithOptions(
            tao_hwnd, &opts,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |e4, c4| {
                log(&format!("controller3 callback {:?} {:?}", e4, c4.is_some()));
                tx4.send((e4, c4)).unwrap();
                Ok(())
            })),
        )
    };
    log(&format!("CreateController3 hr={:?}", hr4));
    let (e4, c4) = webview2_com::wait_with_pump(rx4).unwrap();
    log(&format!("controller3 result {:?} {:?}", e4, c4.is_some()));
}
