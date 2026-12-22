#![cfg_attr(not(test), windows_subsystem = "windows")]

use serde::Deserialize;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Theme, WindowBuilder};
use touchpad_core::config::AppConfig;
use touchpad_core::ipc::{IpcRequest, IpcResponse, PIPE_NAME};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, GENERIC_READ, GENERIC_WRITE, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, OPEN_EXISTING,
};
use windows::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, ResetEvent};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE};
use wry::WebViewBuilder;

const ERROR_IO_PENDING_CODE: u32 = 997;

#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum FrontendMsg {
    GetState,
    ToggleLock,
    SaveConfig { payload: AppConfig },
    SetLivePreview { payload: bool },
    Ping,
}

pub fn parse_frontend_message(raw: &str) -> Option<IpcRequest> {
    let msg: FrontendMsg = serde_json::from_str(raw.trim()).ok()?;
    Some(match msg {
        FrontendMsg::GetState => IpcRequest::GetState,
        FrontendMsg::ToggleLock => IpcRequest::ToggleTouchpadLock,
        FrontendMsg::SaveConfig { payload } => IpcRequest::SaveConfig(payload),
        FrontendMsg::SetLivePreview { payload } => IpcRequest::SetLivePreview(payload),
        FrontendMsg::Ping => IpcRequest::Ping,
    })
}

enum UserEvent {
    DaemonResponse(IpcResponse),
    ConnectionChanged(bool),
    FrontendRequest(IpcRequest),
}

struct PipeClient {
    handle: Arc<Mutex<Option<isize>>>,
}

impl PipeClient {
    fn new() -> Self {
        Self {
            handle: Arc::new(Mutex::new(None)),
        }
    }

    fn connect(&self) -> bool {
        let name = HSTRING::from(PIPE_NAME);
        let h = unsafe {
            CreateFileW(
                &name,
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        };
        match h {
            Ok(handle) if !handle.is_invalid() => {
                if let Ok(mut g) = self.handle.lock() {
                    *g = Some(handle.0 as isize);
                }
                true
            }
            _ => false,
        }
    }

    fn send(&self, req: &IpcRequest) -> bool {
        let Ok(line) = req.to_json_line() else {
            return false;
        };
        let bytes = line.as_bytes();
        let Ok(g) = self.handle.lock() else {
            return false;
        };
        let Some(raw) = *g else {
            return false;
        };
        let h = HANDLE(raw as *mut c_void);
        unsafe {
            let Ok(evt) = CreateEventW(None, true, false, None) else {
                return false;
            };
            let mut ov = OVERLAPPED {
                hEvent: evt,
                ..Default::default()
            };
            let mut written = 0u32;
            let res = WriteFile(h, Some(bytes), Some(&mut written), Some(&mut ov));
            let ok = match res {
                Ok(()) => true,
                Err(_) if GetLastError().0 == ERROR_IO_PENDING_CODE => {
                    let mut tr = 0u32;
                    GetOverlappedResult(h, &ov, &mut tr, true).is_ok()
                }
                Err(_) => false,
            };
            let _ = CloseHandle(evt);
            ok
        }
    }

    fn disconnect(&self) {
        if let Ok(mut g) = self.handle.lock() {
            if let Some(raw) = g.take() {
                unsafe {
                    let _ = CloseHandle(HANDLE(raw as *mut c_void));
                }
            }
        }
    }

    fn raw_handle(&self) -> Option<isize> {
        self.handle.lock().ok().and_then(|g| *g)
    }
}

fn build_embedded_html() -> String {
    let html = include_str!("ui/index.html");
    let css = include_str!("ui/styles.css");
    let js = include_str!("ui/app.js");
    html.replace("/*__STYLES__*/", css)
        .replace("/*__SCRIPT__*/", js)
}

fn focus_existing_window() {
    unsafe {
        if let Ok(hwnd) = FindWindowW(None, w!("Touchpad Studio")) {
            if !hwnd.0.is_null() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

fn main() {
    let _mutex = unsafe { CreateMutexW(None, true, w!("Local\\TouchpadStudioUiMutex")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        focus_existing_window();
        return;
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Touchpad Studio")
        .with_inner_size(LogicalSize::new(1020.0, 680.0))
        .with_min_inner_size(LogicalSize::new(860.0, 560.0))
        .with_theme(Some(Theme::Dark))
        .build(&event_loop)
        .expect("failed to create studio window");

    let ipc_proxy = proxy.clone();
    let html = build_embedded_html();
    let webview = WebViewBuilder::new()
        .with_html(html)
        .with_ipc_handler(move |req| {
            if let Some(parsed) = parse_frontend_message(req.body()) {
                let _ = ipc_proxy.send_event(UserEvent::FrontendRequest(parsed));
            }
        })
        .build(&window)
        .expect("failed to create WebView2 instance");

    let pipe = Arc::new(PipeClient::new());
    let reader_pipe = Arc::clone(&pipe);
    let reader_proxy = proxy.clone();

    std::thread::spawn(move || {
        loop {
            if reader_pipe.raw_handle().is_none() {
                if reader_pipe.connect() {
                    let _ = reader_proxy.send_event(UserEvent::ConnectionChanged(true));
                    let _ = reader_pipe.send(&IpcRequest::GetState);
                    let _ = reader_pipe.send(&IpcRequest::SetLivePreview(true));
                } else {
                    let _ = reader_proxy.send_event(UserEvent::ConnectionChanged(false));
                    std::thread::sleep(std::time::Duration::from_millis(800));
                    continue;
                }
            }

            let Some(raw) = reader_pipe.raw_handle() else {
                continue;
            };
            let h = HANDLE(raw as *mut c_void);
            let Ok(evt) = (unsafe { CreateEventW(None, true, false, None) }) else {
                std::thread::sleep(std::time::Duration::from_millis(200));
                continue;
            };

            let mut accum = Vec::<u8>::new();
            let mut chunk = [0u8; 8192];
            loop {
                let mut ov = OVERLAPPED {
                    hEvent: evt,
                    ..Default::default()
                };
                unsafe {
                    let _ = ResetEvent(evt);
                }
                let mut read_bytes = 0u32;
                let res = unsafe { ReadFile(h, Some(&mut chunk), Some(&mut read_bytes), Some(&mut ov)) };
                let got = match res {
                    Ok(()) => read_bytes as usize,
                    Err(_) if unsafe { GetLastError().0 } == ERROR_IO_PENDING_CODE => {
                        let mut tr = 0u32;
                        if unsafe { GetOverlappedResult(h, &ov, &mut tr, true) }.is_ok() {
                            tr as usize
                        } else {
                            0
                        }
                    }
                    Err(_) => 0,
                };
                if got == 0 {
                    break;
                }
                accum.extend_from_slice(&chunk[..got]);
                while let Some(pos) = accum.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = accum.drain(..=pos).collect();
                    if let Ok(text) = std::str::from_utf8(&line) {
                        if let Ok(resp) = IpcResponse::from_json_line(text) {
                            let _ = reader_proxy.send_event(UserEvent::DaemonResponse(resp));
                        }
                    }
                }
            }

            unsafe {
                let _ = CloseHandle(evt);
            }
            reader_pipe.disconnect();
            let _ = reader_proxy.send_event(UserEvent::ConnectionChanged(false));
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });

    let close_pipe = Arc::clone(&pipe);
    let mut webview_opt = Some(webview);
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let _ = close_pipe.send(&IpcRequest::SetLivePreview(false));
                close_pipe.disconnect();
                drop(webview_opt.take());
                std::process::exit(0);
            }
            Event::UserEvent(UserEvent::ConnectionChanged(connected)) => {
                if let Some(ref wv) = webview_opt {
                    let script = format!("window.__tpOnConnection({connected});");
                    let _ = wv.evaluate_script(&script);
                }
            }
            Event::UserEvent(UserEvent::DaemonResponse(resp)) => {
                if let Some(ref wv) = webview_opt {
                    if let Ok(json) = serde_json::to_string(&resp) {
                        let script = format!("window.__tpOnDaemonEvent({json});");
                        let _ = wv.evaluate_script(&script);
                    }
                }
            }
            Event::UserEvent(UserEvent::FrontendRequest(req)) => {
                let _ = close_pipe.send(&req);
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ui_command_payload_validates_save_config_and_toggle() {
        let cmd = parse_frontend_message(r#"{"cmd":"toggle_lock"}"#).unwrap();
        assert_eq!(cmd, IpcRequest::ToggleTouchpadLock);

        let cfg = AppConfig::default_with_profiles();
        let save_json = serde_json::json!({
            "cmd": "save_config",
            "payload": cfg,
        })
        .to_string();
        assert_eq!(
            parse_frontend_message(&save_json),
            Some(IpcRequest::SaveConfig(cfg))
        );
    }
}
