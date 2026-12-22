use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use touchpad_core::profile::WindowSnapshot;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, PostMessageW,
    EVENT_OBJECT_NAMECHANGE, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MOVESIZEEND, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP,
};

pub const WM_APP_CONTEXT_CHANGED: u32 = WM_APP + 10;
pub const HOTKEY_ID_TOGGLE_LOCK: i32 = 1001;

static NOTIFY_HWND: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn win_event_callback(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _event_time: u32,
) {
    if hwnd.0.is_null() {
        return;
    }
    if event != EVENT_SYSTEM_FOREGROUND {
        if id_object != OBJID_WINDOW.0 {
            return;
        }
        let fg = GetForegroundWindow();
        if fg != hwnd {
            return;
        }
    }
    let target = NOTIFY_HWND.load(Ordering::Relaxed);
    if target != 0 {
        let _ = PostMessageW(
            Some(HWND(target as *mut c_void)),
            WM_APP_CONTEXT_CHANGED,
            WPARAM(event as usize),
            LPARAM(hwnd.0 as isize),
        );
    }
}

pub struct ContextHooks {
    notify_hwnd: HWND,
    hooks: Vec<HWINEVENTHOOK>,
    hotkey_registered: bool,
}

impl ContextHooks {
    pub fn install(notify_hwnd: HWND, hotkey_vk: u32, hotkey_mods: u32) -> Result<Self, String> {
        NOTIFY_HWND.store(notify_hwnd.0 as isize, Ordering::SeqCst);
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let events = [
            EVENT_SYSTEM_FOREGROUND,
            EVENT_OBJECT_NAMECHANGE,
            EVENT_SYSTEM_MOVESIZEEND,
            EVENT_SYSTEM_MINIMIZEEND,
        ];
        let mut hooks = Vec::with_capacity(events.len());
        for ev in events {
            let h = unsafe { SetWinEventHook(ev, ev, None, Some(win_event_callback), 0, 0, flags) };
            if !h.is_invalid() {
                hooks.push(h);
            }
        }
        if hooks.is_empty() {
            return Err("failed to install any WinEvent hooks".into());
        }

        let hotkey_registered = unsafe {
            RegisterHotKey(
                Some(notify_hwnd),
                HOTKEY_ID_TOGGLE_LOCK,
                HOT_KEY_MODIFIERS(hotkey_mods),
                hotkey_vk,
            )
        }
        .is_ok();

        Ok(Self {
            notify_hwnd,
            hooks,
            hotkey_registered,
        })
    }

    pub fn update_hotkey(&mut self, hotkey_vk: u32, hotkey_mods: u32) {
        if self.hotkey_registered {
            unsafe {
                let _ = UnregisterHotKey(Some(self.notify_hwnd), HOTKEY_ID_TOGGLE_LOCK);
            }
            self.hotkey_registered = false;
        }
        self.hotkey_registered = unsafe {
            RegisterHotKey(
                Some(self.notify_hwnd),
                HOTKEY_ID_TOGGLE_LOCK,
                HOT_KEY_MODIFIERS(hotkey_mods),
                hotkey_vk,
            )
        }
        .is_ok();
    }
}

impl Drop for ContextHooks {
    fn drop(&mut self) {
        if self.hotkey_registered {
            unsafe {
                let _ = UnregisterHotKey(Some(self.notify_hwnd), HOTKEY_ID_TOGGLE_LOCK);
            }
        }
        for h in self.hooks.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
        NOTIFY_HWND.store(0, Ordering::SeqCst);
    }
}

pub fn inspect_foreground_window() -> Option<WindowSnapshot> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }

    let mut title_buf = [0u16; 512];
    let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
    let title = if title_len > 0 {
        String::from_utf16_lossy(&title_buf[..title_len as usize])
    } else {
        String::new()
    };

    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    let exe_path = query_process_path(pid).unwrap_or_default();
    let exe_name = std::path::Path::new(&exe_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut win_rect = RECT::default();
    let covers_monitor = if unsafe { GetWindowRect(hwnd, &mut win_rect) }.is_ok() {
        let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
            let mr = mi.rcMonitor;
            win_rect.left <= mr.left + 2
                && win_rect.top <= mr.top + 2
                && win_rect.right >= mr.right - 2
                && win_rect.bottom >= mr.bottom - 2
        } else {
            false
        }
    } else {
        false
    };

    let exe_lower = exe_name.to_ascii_lowercase();
    let is_shell = matches!(
        exe_lower.as_str(),
        "explorer.exe" | "shellexperiencehost.exe" | "startmenuexperiencehost.exe" | "searchhost.exe"
    ) || matches!(title.as_str(), "Program Manager" | "Windows Shell Experience Host");

    Some(WindowSnapshot {
        exe_name,
        exe_path,
        title,
        covers_monitor,
        is_shell,
    })
}

pub fn foreground_window_pid_and_exe() -> (u32, String) {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return (0, String::new());
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    let exe_path = query_process_path(pid).unwrap_or_default();
    let exe_name = std::path::Path::new(&exe_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    (pid, exe_name)
}

fn query_process_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    if ok && len > 0 {
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    } else {
        None
    }
}
