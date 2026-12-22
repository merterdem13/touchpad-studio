use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Registry::{
    RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_NOTIFY, KEY_READ, REG_DWORD, REG_NOTIFY_CHANGE_LAST_SET,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_F24, VK_LCONTROL,
    VK_LWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, WH_MOUSE_LL, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsToggleAction {
    None,
    SetEnabled(bool),
}

#[derive(Debug, Serialize, Deserialize)]
struct RecoveryState {
    restore_enabled: bool,
}

pub struct LockPolicyEngine {
    os_enabled: bool,
    in_game: bool,
    previous_enabled_state: Option<bool>,
    locked_by_game: bool,
    restricted_open_in_game: bool,
    recovery_file: Option<PathBuf>,
}

impl LockPolicyEngine {
    #[cfg(test)]
    pub fn new_in_memory(os_enabled: bool) -> Self {
        Self {
            os_enabled,
            in_game: false,
            previous_enabled_state: None,
            locked_by_game: false,
            restricted_open_in_game: false,
            recovery_file: None,
        }
    }

    pub fn with_recovery_file(os_enabled: bool, path: PathBuf) -> Self {
        Self {
            os_enabled,
            in_game: false,
            previous_enabled_state: None,
            locked_by_game: false,
            restricted_open_in_game: false,
            recovery_file: Some(path),
        }
    }

    fn write_recovery(&self, restore_enabled: bool) {
        if let Some(ref path) = self.recovery_file {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = fs::create_dir_all(parent);
                }
            }
            if let Ok(json) = serde_json::to_string(&RecoveryState { restore_enabled }) {
                let _ = fs::write(path, json);
            }
        }
    }

    fn clear_recovery(&self) {
        if let Some(ref path) = self.recovery_file {
            let _ = fs::remove_file(path);
        }
    }

    pub fn recover_if_needed(&mut self) -> OsToggleAction {
        let Some(ref path) = self.recovery_file else {
            return OsToggleAction::None;
        };
        let Ok(raw) = fs::read_to_string(path) else {
            return OsToggleAction::None;
        };
        let _ = fs::remove_file(path);
        if let Ok(state) = serde_json::from_str::<RecoveryState>(&raw) {
            if state.restore_enabled && !self.os_enabled {
                self.os_enabled = true;
                return OsToggleAction::SetEnabled(true);
            }
        }
        OsToggleAction::None
    }

    pub fn on_enter_game(&mut self, auto_lock: bool) -> OsToggleAction {
        if self.in_game {
            return OsToggleAction::None;
        }
        self.in_game = true;
        self.previous_enabled_state = Some(self.os_enabled);
        if auto_lock && self.os_enabled {
            self.locked_by_game = true;
            self.restricted_open_in_game = false;
            self.os_enabled = false;
            self.write_recovery(true);
            OsToggleAction::SetEnabled(false)
        } else {
            self.locked_by_game = false;
            self.restricted_open_in_game = self.os_enabled;
            OsToggleAction::None
        }
    }

    pub fn on_exit_game(&mut self) -> OsToggleAction {
        if !self.in_game {
            return OsToggleAction::None;
        }
        self.in_game = false;
        self.locked_by_game = false;
        self.restricted_open_in_game = false;
        self.clear_recovery();

        if let Some(prev) = self.previous_enabled_state.take() {
            if prev != self.os_enabled {
                self.os_enabled = prev;
                return OsToggleAction::SetEnabled(prev);
            }
        }
        OsToggleAction::None
    }

    pub fn on_manual_toggle_in_game(&mut self) -> OsToggleAction {
        let desired = !self.os_enabled;
        self.os_enabled = desired;
        if self.in_game {
            self.restricted_open_in_game = desired;
            self.locked_by_game = !desired;
            if desired {
                self.clear_recovery();
            } else if self.previous_enabled_state == Some(true) {
                self.write_recovery(true);
            }
        }
        OsToggleAction::SetEnabled(desired)
    }

    pub fn on_os_enabled_changed(&mut self, enabled: bool) {
        self.os_enabled = enabled;
        if self.in_game {
            self.restricted_open_in_game = enabled;
            self.locked_by_game = !enabled;
        }
    }

    pub fn is_os_enabled(&self) -> bool {
        self.os_enabled
    }

    pub fn is_locked_by_game(&self) -> bool {
        self.locked_by_game
    }

    pub fn is_in_game_restricted_open(&self) -> bool {
        self.in_game && self.restricted_open_in_game
    }
}

static CURSOR_PIN_ACTIVE: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn mouse_ll_proc(ncode: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if ncode >= 0 && CURSOR_PIN_ACTIVE.load(Ordering::Acquire) {
        let msg = wparam.0 as u32;
        if matches!(
            msg,
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
        ) {
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, ncode, wparam, lparam)
}

pub struct TouchpadLockController {
    engine: LockPolicyEngine,
    mouse_hook: Option<HHOOK>,
    reg_key: Option<HKEY>,
    reg_event: Option<HANDLE>,
}

impl TouchpadLockController {
    pub fn new(recovery_file: PathBuf) -> Self {
        let initial_enabled = read_os_ptp_enabled().unwrap_or(true);
        let engine = LockPolicyEngine::with_recovery_file(initial_enabled, recovery_file);

        let mut reg_key = None;
        let mut reg_event = None;
        unsafe {
            let mut hkey = HKEY::default();
            let subkey =
                w!(r"Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad\Status");
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey, Some(0), KEY_READ | KEY_NOTIFY, &mut hkey)
                .is_ok()
            {
                if let Ok(evt) = CreateEventW(None, true, false, None) {
                    let err = RegNotifyChangeKeyValue(
                        hkey,
                        false,
                        REG_NOTIFY_CHANGE_LAST_SET,
                        Some(evt),
                        true,
                    );
                    if err.is_ok() {
                        reg_key = Some(hkey);
                        reg_event = Some(evt);
                    } else {
                        let _ = CloseHandle(evt);
                        let _ = RegCloseKey(hkey);
                    }
                } else {
                    let _ = RegCloseKey(hkey);
                }
            }
        }

        Self {
            engine,
            mouse_hook: None,
            reg_key,
            reg_event,
        }
    }

    pub fn registry_event_handle(&self) -> Option<HANDLE> {
        self.reg_event
    }

    pub fn recover_on_startup(&mut self) {
        if let OsToggleAction::SetEnabled(target) = self.engine.recover_if_needed() {
            apply_os_ptp_enabled(target);
        }
    }

    pub fn apply_profile_transition(&mut self, is_game: bool, auto_lock: bool) {
        let action = if is_game {
            self.engine.on_enter_game(auto_lock)
        } else {
            self.engine.on_exit_game()
        };
        if let OsToggleAction::SetEnabled(target) = action {
            apply_os_ptp_enabled(target);
        }
    }

    pub fn toggle_manual_in_game(&mut self) -> bool {
        if let OsToggleAction::SetEnabled(target) = self.engine.on_manual_toggle_in_game() {
            apply_os_ptp_enabled(target);
        }
        self.engine.is_os_enabled()
    }

    pub fn on_os_status_registry_changed(&mut self) -> bool {
        if let (Some(hkey), Some(evt)) = (self.reg_key, self.reg_event) {
            unsafe {
                let _ = ResetEvent(evt);
                let _ = RegNotifyChangeKeyValue(
                    hkey,
                    false,
                    REG_NOTIFY_CHANGE_LAST_SET,
                    Some(evt),
                    true,
                );
            }
        }
        let enabled = read_os_ptp_enabled().unwrap_or(self.engine.is_os_enabled());
        self.engine.on_os_enabled_changed(enabled);
        enabled
    }

    pub fn is_os_enabled(&self) -> bool {
        self.engine.is_os_enabled()
    }

    pub fn is_locked_by_game(&self) -> bool {
        self.engine.is_locked_by_game()
    }

    pub fn is_in_game_restricted_open(&self) -> bool {
        self.engine.is_in_game_restricted_open()
    }

    pub fn set_edge_cursor_pin(&mut self, active: bool) {
        if active {
            if self.mouse_hook.is_none() {
                CURSOR_PIN_ACTIVE.store(true, Ordering::Release);
                if let Ok(hook) =
                    unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_ll_proc), None, 0) }
                {
                    self.mouse_hook = Some(hook);
                } else {
                    CURSOR_PIN_ACTIVE.store(false, Ordering::Release);
                }
            }
        } else if let Some(hook) = self.mouse_hook.take() {
            CURSOR_PIN_ACTIVE.store(false, Ordering::Release);
            unsafe {
                let _ = UnhookWindowsHookEx(hook);
            }
        }
    }

    pub fn on_external_mouse_activity(&mut self) {
        self.set_edge_cursor_pin(false);
    }

    pub fn restore_on_shutdown(&mut self) {
        self.set_edge_cursor_pin(false);
        if let OsToggleAction::SetEnabled(target) = self.engine.on_exit_game() {
            apply_os_ptp_enabled(target);
        }
    }
}

impl Drop for TouchpadLockController {
    fn drop(&mut self) {
        self.set_edge_cursor_pin(false);
        if let Some(evt) = self.reg_event.take() {
            unsafe {
                let _ = CloseHandle(evt);
            }
        }
        if let Some(hkey) = self.reg_key.take() {
            unsafe {
                let _ = RegCloseKey(hkey);
            }
        }
    }
}

pub fn read_os_ptp_enabled() -> Option<bool> {
    let mut hkey = HKEY::default();
    let subkey = w!(r"Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad\Status");
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, Some(0), KEY_READ, &mut hkey) }.is_err() {
        return None;
    }
    let mut value: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let mut kind = REG_DWORD;
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            w!("Enabled"),
            None,
            Some(&mut kind),
            Some(&mut value as *mut u32 as *mut u8),
            Some(&mut size),
        )
    }
    .is_ok();
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if ok {
        Some(value != 0)
    } else {
        None
    }
}

fn apply_os_ptp_enabled(desired: bool) {
    let current = read_os_ptp_enabled().unwrap_or(!desired);
    if current == desired {
        return;
    }
    // Synthesize Windows 10/11 built-in Precision Touchpad toggle shortcut (Win+Ctrl+F24)
    let mk = |vk: u16, flags: u32| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        mk(VK_LWIN.0, 0),
        mk(VK_LCONTROL.0, 0),
        mk(VK_F24.0, 0),
        mk(VK_F24.0, KEYEVENTF_KEYUP.0),
        mk(VK_LCONTROL.0, KEYEVENTF_KEYUP.0),
        mk(VK_LWIN.0, KEYEVENTF_KEYUP.0),
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
    let _ = std::ptr::null::<c_void>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_game_exit_preserves_prior_user_disabled_touchpad() {
        let mut engine = LockPolicyEngine::new_in_memory(false);
        let cmd = engine.on_enter_game(true);
        assert_eq!(cmd, OsToggleAction::None);
        let exit_cmd = engine.on_exit_game();
        assert_eq!(exit_cmd, OsToggleAction::None);
    }

    #[test]
    fn test_recovery_restores_prior_enabled_state_after_unclean_shutdown() {
        let dir = std::env::temp_dir().join("tp_lock_recovery_test");
        let _ = fs::create_dir_all(&dir);
        let recovery_file = dir.join("lock_recovery.json");
        let _ = fs::remove_file(&recovery_file);

        {
            let mut engine = LockPolicyEngine::with_recovery_file(true, recovery_file.clone());
            assert_eq!(engine.on_enter_game(true), OsToggleAction::SetEnabled(false));
        }

        let mut restarted = LockPolicyEngine::with_recovery_file(false, recovery_file.clone());
        assert_eq!(restarted.recover_if_needed(), OsToggleAction::SetEnabled(true));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_manual_unlock_during_game_enters_restricted_unlocked_game_state_and_resets_on_exit() {
        let mut engine = LockPolicyEngine::new_in_memory(true);
        assert_eq!(engine.on_enter_game(true), OsToggleAction::SetEnabled(false));
        assert_eq!(engine.on_manual_toggle_in_game(), OsToggleAction::SetEnabled(true));
        assert!(engine.is_in_game_restricted_open());
        assert_eq!(engine.on_exit_game(), OsToggleAction::None);
    }
}
