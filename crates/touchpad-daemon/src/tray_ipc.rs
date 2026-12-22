use std::ffi::c_void;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use touchpad_core::ipc::{IpcRequest, IpcResponse, PIPE_NAME};
use touchpad_core::types::TouchFrame;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Storage::FileSystem::{
    ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    PostMessageW, SetForegroundWindow, TrackPopupMenu, HICON, ICONINFO, MF_CHECKED, MF_GRAYED,
    MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_COMMAND, WM_RBUTTONUP,
    WM_USER,
};

pub const WM_APP_TRAY: u32 = WM_USER + 20;
pub const WM_APP_IPC: u32 = WM_APP + 21;

pub const CMD_TRAY_TOGGLE_LOCK: usize = 2001;
pub const CMD_TRAY_OPEN_STUDIO: usize = 2002;
pub const CMD_TRAY_TOGGLE_AUTOSTART: usize = 2003;
pub const CMD_TRAY_EXIT: usize = 2004;

const TRAY_ICON_ID: u32 = 1;
const ERROR_IO_PENDING_CODE: u32 = 997;
const ERROR_PIPE_CONNECTED_CODE: u32 = 535;
const RUN_REG_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_REG_VALUE: &str = "TouchpadStudioDaemon";

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
}

fn create_simple_tray_icon() -> HICON {
    let w = 16usize;
    let h = 16usize;
    let mut color_bits = vec![0u32; w * h];
    let mask_bits = vec![0u8; (w * h) / 8];
    for y in 0..h {
        for x in 0..w {
            let border = x <= 1 || x >= w - 2 || y <= 2 || y >= h - 3;
            let bar = x >= 11 && x <= 13 && y >= 4 && y <= 11;
            if border {
                color_bits[y * w + x] = 0xFF38_BDF8;
            } else if bar {
                color_bits[y * w + x] = 0xFFA7_8BFA;
            } else if x > 1 && x < w - 2 && y > 2 && y < h - 3 {
                color_bits[y * w + x] = 0xFF18_181B;
            }
        }
    }
    unsafe {
        let color_bmp = windows::Win32::Graphics::Gdi::CreateBitmap(
            w as i32,
            h as i32,
            1,
            32,
            Some(color_bits.as_ptr() as *const c_void),
        );
        let mask_bmp = windows::Win32::Graphics::Gdi::CreateBitmap(
            w as i32,
            h as i32,
            1,
            1,
            Some(mask_bits.as_ptr() as *const c_void),
        );
        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = windows::Win32::Graphics::Gdi::DeleteObject(color_bmp.into());
        let _ = windows::Win32::Graphics::Gdi::DeleteObject(mask_bmp.into());
        icon
    }
}

fn fill_tip(dst: &mut [u16; 128], text: &str) {
    dst.fill(0);
    for (i, ch) in text.encode_utf16().take(127).enumerate() {
        dst[i] = ch;
    }
}

impl TrayIcon {
    pub fn new(hwnd: HWND, tip: &str) -> Self {
        let hicon = create_simple_tray_icon();
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: hicon,
            ..Default::default()
        };
        fill_tip(&mut nid.szTip, tip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }
        Self { hwnd, hicon }
    }

    pub fn update_tooltip(&self, tip: &str) {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_TIP,
            ..Default::default()
        };
        fill_tip(&mut nid.szTip, tip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_context_menu(&self, active_profile: &str, touchpad_enabled: bool) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let status_text = HSTRING::from(format!(
                "Profil: {} ({})",
                active_profile,
                if touchpad_enabled { "Açık" } else { "Kilitli" }
            ));
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &status_text);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            let toggle_text = if touchpad_enabled {
                w!("Touchpad Kilitle")
            } else {
                w!("Touchpad Aç")
            };
            let _ = AppendMenuW(menu, MF_STRING, CMD_TRAY_TOGGLE_LOCK, toggle_text);
            let _ = AppendMenuW(menu, MF_STRING, CMD_TRAY_OPEN_STUDIO, w!("Kontrol Panelini Aç"));

            let autostart_flags = if is_autostart_enabled() {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(
                menu,
                autostart_flags,
                CMD_TRAY_TOGGLE_AUTOSTART,
                w!("Windows Başlangıcında Çalıştır"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_TRAY_EXIT, w!("Çıkış"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_BOTTOMALIGN | TPM_LEFTALIGN,
                pt.x,
                pt.y,
                None,
                self.hwnd,
                None,
            );
            let _ = PostMessageW(Some(self.hwnd), WM_COMMAND, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ICON_ID,
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            if !self.hicon.is_invalid() {
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}

pub fn handle_tray_message(lparam: LPARAM, tray: &TrayIcon, profile: &str, enabled: bool) {
    let ev = (lparam.0 & 0xFFFF) as u32;
    if ev == WM_RBUTTONUP {
        tray.show_context_menu(profile, enabled);
    } else if ev == 0x0203 /* WM_LBUTTONDBLCLK */ {
        launch_studio_exe();
    }
}

pub fn launch_studio_exe() {
    let Ok(current) = std::env::current_exe() else {
        return;
    };
    let studio_path: PathBuf = current
        .parent()
        .map(|p| p.join("touchpad-studio.exe"))
        .unwrap_or_else(|| PathBuf::from("touchpad-studio.exe"));
    if studio_path.exists() {
        let _ = std::process::Command::new(studio_path).spawn();
    }
}

pub fn is_autostart_enabled() -> bool {
    let subkey = HSTRING::from(RUN_REG_SUBKEY);
    let value_name = HSTRING::from(RUN_REG_VALUE);
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &subkey, Some(0), KEY_READ, &mut hkey) }.is_err() {
        return false;
    }
    let mut size = 0u32;
    let exists =
        unsafe { RegQueryValueExW(hkey, &value_name, None, None, None, Some(&mut size)) }.is_ok();
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    exists
}

pub fn toggle_autostart() -> bool {
    let subkey = HSTRING::from(RUN_REG_SUBKEY);
    let value_name = HSTRING::from(RUN_REG_VALUE);
    let currently = is_autostart_enabled();
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &subkey, Some(0), KEY_SET_VALUE, &mut hkey) }
        .is_err()
    {
        return currently;
    }
    if currently {
        unsafe {
            let _ = RegDeleteValueW(hkey, &value_name);
            let _ = RegCloseKey(hkey);
        }
        false
    } else {
        if let Ok(exe) = std::env::current_exe() {
            let cmd = format!("\"{}\"", exe.display());
            let mut wide: Vec<u16> = cmd.encode_utf16().collect();
            wide.push(0);
            let bytes =
                unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
            unsafe {
                let _ = RegSetValueExW(hkey, &value_name, Some(0), REG_SZ, Some(bytes));
            }
        }
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        true
    }
}

pub struct IpcServer {
    pub requests_rx: mpsc::Receiver<IpcRequest>,
    active_pipe: Arc<Mutex<Option<isize>>>,
    live_preview: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
}

impl IpcServer {
    pub fn start(notify_hwnd: HWND) -> Self {
        let (tx, rx) = mpsc::channel::<IpcRequest>();
        let active_pipe = Arc::new(Mutex::new(None));
        let live_preview = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));

        let hwnd_raw = notify_hwnd.0 as isize;
        let pipe_ref = Arc::clone(&active_pipe);
        let live_ref = Arc::clone(&live_preview);
        let stop_ref = Arc::clone(&shutdown);

        std::thread::spawn(move || {
            let pipe_name = HSTRING::from(PIPE_NAME);
            let Ok(read_evt) = (unsafe { CreateEventW(None, true, false, None) }) else {
                return;
            };
            while !stop_ref.load(Ordering::Relaxed) {
                let hpipe = unsafe {
                    CreateNamedPipeW(
                        &pipe_name,
                        PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                        1,
                        65536,
                        65536,
                        0,
                        None,
                    )
                };
                if hpipe.is_invalid() {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    continue;
                }

                let mut ov = OVERLAPPED {
                    hEvent: read_evt,
                    ..Default::default()
                };
                unsafe {
                    let _ = ResetEvent(read_evt);
                }
                let connect_res = unsafe { ConnectNamedPipe(hpipe, Some(&mut ov)) };
                let connected = match connect_res {
                    Ok(()) => true,
                    Err(_) => {
                        let code = unsafe { GetLastError().0 };
                        if code == ERROR_PIPE_CONNECTED_CODE {
                            true
                        } else if code == ERROR_IO_PENDING_CODE {
                            let mut transferred = 0u32;
                            unsafe { GetOverlappedResult(hpipe, &ov, &mut transferred, true) }.is_ok()
                        } else {
                            false
                        }
                    }
                };

                if !connected {
                    unsafe {
                        let _ = CloseHandle(hpipe);
                    }
                    continue;
                }

                if let Ok(mut guard) = pipe_ref.lock() {
                    *guard = Some(hpipe.0 as isize);
                }

                let mut accum = Vec::<u8>::new();
                let mut chunk = [0u8; 4096];
                while !stop_ref.load(Ordering::Relaxed) {
                    let mut read_ov = OVERLAPPED {
                        hEvent: read_evt,
                        ..Default::default()
                    };
                    unsafe {
                        let _ = ResetEvent(read_evt);
                    }
                    let mut bytes_read = 0u32;
                    let ok = unsafe {
                        ReadFile(
                            hpipe,
                            Some(&mut chunk),
                            Some(&mut bytes_read),
                            Some(&mut read_ov),
                        )
                    };
                    let got = match ok {
                        Ok(()) => bytes_read as usize,
                        Err(_) => {
                            let code = unsafe { GetLastError().0 };
                            if code == ERROR_IO_PENDING_CODE {
                                let mut tr = 0u32;
                                if unsafe { GetOverlappedResult(hpipe, &read_ov, &mut tr, true) }
                                    .is_ok()
                                {
                                    tr as usize
                                } else {
                                    0
                                }
                            } else {
                                0
                            }
                        }
                    };
                    if got == 0 {
                        break;
                    }
                    accum.extend_from_slice(&chunk[..got]);
                    while let Some(pos) = accum.iter().position(|&b| b == b'\n') {
                        let line_bytes: Vec<u8> = accum.drain(..=pos).collect();
                        if let Ok(line) = std::str::from_utf8(&line_bytes) {
                            if let Ok(req) = IpcRequest::from_json_line(line) {
                                if let IpcRequest::SetLivePreview(on) = req {
                                    live_ref.store(on, Ordering::Relaxed);
                                }
                                let _ = tx.send(req);
                                unsafe {
                                    let _ = PostMessageW(
                                        Some(HWND(hwnd_raw as *mut c_void)),
                                        WM_APP_IPC,
                                        WPARAM(0),
                                        LPARAM(0),
                                    );
                                }
                            }
                        }
                    }
                }

                live_ref.store(false, Ordering::Relaxed);
                if let Ok(mut guard) = pipe_ref.lock() {
                    *guard = None;
                }
                unsafe {
                    let _ = DisconnectNamedPipe(hpipe);
                    let _ = CloseHandle(hpipe);
                }
            }
            unsafe {
                let _ = CloseHandle(read_evt);
            }
        });

        Self {
            requests_rx: rx,
            active_pipe,
            live_preview,
            shutdown,
        }
    }

    pub fn is_live_preview(&self) -> bool {
        self.live_preview.load(Ordering::Relaxed)
    }

    pub fn send_response(&self, resp: &IpcResponse) {
        let Ok(line) = resp.to_json_line() else {
            return;
        };
        let bytes = line.as_bytes();
        let Ok(guard) = self.active_pipe.lock() else {
            return;
        };
        let Some(raw) = *guard else {
            return;
        };
        let hpipe = HANDLE(raw as *mut c_void);
        unsafe {
            let Ok(write_evt) = CreateEventW(None, true, false, None) else {
                return;
            };
            let mut ov = OVERLAPPED {
                hEvent: write_evt,
                ..Default::default()
            };
            let mut written = 0u32;
            let res = WriteFile(hpipe, Some(bytes), Some(&mut written), Some(&mut ov));
            if res.is_err() && GetLastError().0 == ERROR_IO_PENDING_CODE {
                let mut tr = 0u32;
                let _ = GetOverlappedResult(hpipe, &ov, &mut tr, true);
            }
            let _ = CloseHandle(write_evt);
        }
        let _ = std::io::sink().write(&[]);
    }

    pub fn send_live_frame(&self, frame: &TouchFrame) {
        if self.is_live_preview() {
            self.send_response(&IpcResponse::LiveFrame(frame.clone()));
        }
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
    }
}

pub fn _ensure_hinstance_unused(_: HINSTANCE) {}
