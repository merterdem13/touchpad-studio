#![cfg_attr(not(test), windows_subsystem = "windows")]

mod actions;
mod context;
mod hud;
mod lock;
mod raw_input;
mod tray_ipc;

use actions::{ActionDispatcher, HudFeedback, HudIcon};
use context::{
    foreground_window_pid_and_exe, inspect_foreground_window, ContextHooks, HOTKEY_ID_TOGGLE_LOCK,
    WM_APP_CONTEXT_CHANGED,
};
use hud::LayeredHud;
use lock::TouchpadLockController;
use raw_input::{RawInputEvent, RawInputProcessor};
use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use touchpad_core::config::{ActionKind, AppConfig};
use touchpad_core::gesture::{GestureEngine, ScrubEvent};
use touchpad_core::ipc::{DaemonStateSnapshot, HardwareCapabilities, IpcRequest, IpcResponse};
use touchpad_core::profile::{evaluate_profile, MatchDecision};
use tray_ipc::{
    handle_tray_message, launch_studio_exe, toggle_autostart, IpcServer, TrayIcon,
    CMD_TRAY_EXIT, CMD_TRAY_OPEN_STUDIO, CMD_TRAY_TOGGLE_AUTOSTART, CMD_TRAY_TOGGLE_LOCK,
    WM_APP_IPC, WM_APP_TRAY,
};
use windows::core::w;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW,
    PostQuitMessage, RegisterClassW, TranslateMessage, HWND_MESSAGE, MSG, MWMO_INPUTAVAILABLE,
    PM_REMOVE, QS_ALLINPUT, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_HOTKEY, WM_INPUT, WM_QUIT,
    WNDCLASSW,
};

struct DaemonApp {
    hwnd: HWND,
    config: AppConfig,
    config_path: PathBuf,
    active_decision: MatchDecision,
    foreground_covers_monitor: bool,
    foreground_pid: u32,
    foreground_exe: String,
    gesture: GestureEngine,
    raw_input: RawInputProcessor,
    lock: TouchpadLockController,
    actions: ActionDispatcher,
    hud: LayeredHud,
    tray: TrayIcon,
    ipc: IpcServer,
    hooks: ContextHooks,
}

thread_local! {
    static APP: RefCell<Option<DaemonApp>> = const { RefCell::new(None) };
}

fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("TouchpadStudio")
}

fn load_or_create_config(path: &PathBuf) -> AppConfig {
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
            return cfg;
        }
    }
    let cfg = AppConfig::default_with_profiles();
    save_config(path, &cfg);
    cfg
}

fn save_config(path: &PathBuf, cfg: &AppConfig) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(path, json);
    }
}

impl DaemonApp {
    fn snapshot(&mut self) -> DaemonStateSnapshot {
        let (audio_available, brightness_available, backlight_status) = self.actions.capabilities();
        DaemonStateSnapshot {
            active_profile_id: self.active_decision.profile_id.clone(),
            is_game: self.active_decision.is_game,
            touchpad_enabled: self.lock.is_os_enabled(),
            locked_by_game: self.lock.is_locked_by_game(),
            restricted_open_in_game: self.lock.is_in_game_restricted_open(),
            capabilities: HardwareCapabilities {
                audio_available,
                brightness_available,
                backlight_status: format!("{backlight_status:?}"),
            },
            config: self.config.clone(),
        }
    }

    fn update_tooltip(&self) {
        let state = if self.lock.is_os_enabled() {
            "Açık"
        } else {
            "Kilitli"
        };
        let name = self
            .config
            .profile_by_id(&self.active_decision.profile_id)
            .map(|p| p.name.as_str())
            .unwrap_or(&self.active_decision.profile_id);
        self.tray
            .update_tooltip(&format!("Touchpad Studio — {name} ({state})"));
    }

    fn show_hud_if_allowed(&mut self, fb: &HudFeedback, force_in_game: bool) {
        if !self.config.hud_enabled {
            return;
        }
        if self.active_decision.is_game && self.foreground_covers_monitor && !force_in_game {
            return;
        }
        self.hud.show(fb);
    }

    fn handle_context_changed(&mut self) {
        let Some(snap) = inspect_foreground_window() else {
            return;
        };
        self.foreground_covers_monitor = snap.covers_monitor;
        let (fg_pid, fg_exe) = foreground_window_pid_and_exe();
        self.foreground_pid = fg_pid;
        self.foreground_exe = fg_exe;
        let next = evaluate_profile(&snap, &self.config);
        let changed = next.profile_id != self.active_decision.profile_id
            || next.is_game != self.active_decision.is_game;
        if !changed {
            return;
        }
        self.active_decision = next.clone();
        self.gesture.reset();
        self.lock.set_edge_cursor_pin(false);
        self.raw_input.set_external_mouse_watch(self.hwnd, false);
        self.lock
            .apply_profile_transition(next.is_game, next.auto_lock_touchpad);
        self.update_tooltip();

        if next.is_game && next.auto_lock_touchpad {
            self.show_hud_if_allowed(
                &HudFeedback {
                    kind: HudIcon::LockOn,
                    percent: None,
                    label: "Oyun: Touchpad Kilitlendi",
                },
                true,
            );
        }
    }

    fn handle_raw_input(&mut self, lparam: LPARAM) {
        let events = self.raw_input.process_wm_input(lparam);
        for ev in events {
            match ev {
                RawInputEvent::ExternalMouseActivity => {
                    self.lock.on_external_mouse_activity();
                    self.raw_input.set_external_mouse_watch(self.hwnd, false);
                }
                RawInputEvent::Touch(frame) => {
                    self.ipc.send_live_frame(&frame);
                    if !self.lock.is_os_enabled() {
                        continue;
                    }
                    let bindings = self
                        .config
                        .profile_by_id(&self.active_decision.profile_id)
                        .map(|p| p.bindings.as_slice())
                        .unwrap_or(&[]);
                    let out = self.gesture.process_frame(&frame, bindings);
                    self.lock.set_edge_cursor_pin(out.lock_cursor);
                    self.raw_input
                        .set_external_mouse_watch(self.hwnd, out.lock_cursor);
                    let mut smooth_scrub_handled = false;
                    if let Some(ev) = out.scrub_event {
                        match ev {
                            ScrubEvent::Delta(norm_delta) => {
                                if self.config.media_bridge_enabled
                                    && self.actions.try_smooth_scrub(norm_delta)
                                {
                                    smooth_scrub_handled = true;
                                }
                            }
                            ScrubEvent::End => {
                                if self.config.media_bridge_enabled {
                                    let _ = self.actions.try_smooth_scrub_end();
                                }
                            }
                        }
                    }
                    for act in out.actions {
                        if smooth_scrub_handled {
                            if let ActionKind::VideoSeekDelta { delta, .. } = act {
                                self.show_hud_if_allowed(
                                    &HudFeedback {
                                        kind: if delta >= 0 {
                                            HudIcon::SeekForward
                                        } else {
                                            HudIcon::SeekBackward
                                        },
                                        percent: None,
                                        label: if delta >= 0 {
                                            "İleri Sar (Akıcı)"
                                        } else {
                                            "Geri Sar (Akıcı)"
                                        },
                                    },
                                    false,
                                );
                                continue;
                            }
                        }
                        if let Some(fb) = self.actions.execute(
                            &act,
                            &self.config,
                            self.foreground_pid,
                            &self.foreground_exe,
                        ) {
                            self.show_hud_if_allowed(&fb, false);
                        }
                    }
                }
            }
        }
    }

    fn handle_manual_lock_toggle(&mut self) {
        let enabled = self.lock.toggle_manual_in_game();
        self.gesture.reset();
        self.lock.set_edge_cursor_pin(false);
        self.raw_input.set_external_mouse_watch(self.hwnd, false);
        self.update_tooltip();
        let fb = if enabled {
            HudFeedback {
                kind: HudIcon::LockOff,
                percent: None,
                label: if self.active_decision.is_game {
                    "Oyun: Kısıtlı Açık"
                } else {
                    "Touchpad Açık"
                },
            }
        } else {
            HudFeedback {
                kind: HudIcon::LockOn,
                percent: None,
                label: "Touchpad Kilitlendi",
            }
        };
        self.show_hud_if_allowed(&fb, true);
    }

    fn handle_ipc(&mut self) {
        while let Ok(req) = self.ipc.requests_rx.try_recv() {
            match req {
                IpcRequest::GetState => {
                    let snap = self.snapshot();
                    self.ipc.send_response(&IpcResponse::State(snap));
                }
                IpcRequest::SaveConfig(new_cfg) => {
                    self.config = new_cfg.clone();
                    save_config(&self.config_path, &self.config);
                    self.gesture.update_calibration(self.config.calibration.clone());
                    self.hooks
                        .update_hotkey(self.config.unlock_hotkey_vk, self.config.unlock_hotkey_mods);
                    if self.config.media_bridge_enabled {
                        self.actions
                            .start_media_bridge(self.config.media_bridge_port);
                    }
                    self.handle_context_changed();
                    self.update_tooltip();
                    let snap = self.snapshot();
                    self.ipc.send_response(&IpcResponse::State(snap));
                }
                IpcRequest::ToggleTouchpadLock => {
                    self.handle_manual_lock_toggle();
                    let snap = self.snapshot();
                    self.ipc.send_response(&IpcResponse::State(snap));
                }
                IpcRequest::SetLivePreview(_) => {
                    self.ipc.send_response(&IpcResponse::Ack {
                        ok: true,
                        message: None,
                    });
                }
                IpcRequest::Ping => {
                    self.ipc.send_response(&IpcResponse::Ack {
                        ok: true,
                        message: Some("pong".into()),
                    });
                }
            }
        }
    }
}

unsafe extern "system" fn daemon_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_INPUT => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.handle_raw_input(lparam);
                }
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_APP_CONTEXT_CHANGED => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.handle_context_changed();
                }
            });
            LRESULT(0)
        }
        WM_HOTKEY if wparam.0 as i32 == HOTKEY_ID_TOGGLE_LOCK => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.handle_manual_lock_toggle();
                }
            });
            LRESULT(0)
        }
        WM_APP_TRAY => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow().as_ref() {
                    let profile = app
                        .config
                        .profile_by_id(&app.active_decision.profile_id)
                        .map(|p| p.name.as_str())
                        .unwrap_or(&app.active_decision.profile_id);
                    handle_tray_message(lparam, &app.tray, profile, app.lock.is_os_enabled());
                }
            });
            LRESULT(0)
        }
        WM_APP_IPC => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.handle_ipc();
                }
            });
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            match cmd {
                CMD_TRAY_TOGGLE_LOCK => {
                    APP.with(|cell| {
                        if let Some(app) = cell.borrow_mut().as_mut() {
                            app.handle_manual_lock_toggle();
                        }
                    });
                }
                CMD_TRAY_OPEN_STUDIO => {
                    launch_studio_exe();
                }
                CMD_TRAY_TOGGLE_AUTOSTART => {
                    let _ = toggle_autostart();
                }
                CMD_TRAY_EXIT => {
                    PostQuitMessage(0);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE | WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    let _mutex = unsafe { CreateMutexW(None, true, w!("Local\\TouchpadStudioDaemonMutex")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }

    let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None) }.unwrap_or_default().into();
    let class_name = w!("TouchpadStudioDaemonWindow");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(daemon_wndproc),
        hInstance: hinstance,
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let hwnd = match unsafe {
        CreateWindowExW(
            Default::default(),
            class_name,
            w!("TouchpadStudioDaemon"),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinstance),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };

    if RawInputProcessor::register(hwnd).is_err() {
        return;
    }

    let data_dir = app_data_dir();
    let config_path = data_dir.join("config.json");
    let recovery_path = data_dir.join("lock_recovery.json");
    let config = load_or_create_config(&config_path);

    let mut lock = TouchpadLockController::new(recovery_path);
    lock.recover_on_startup();

    let Ok(hud) = LayeredHud::new(hinstance) else {
        return;
    };
    let Ok(hooks) = ContextHooks::install(hwnd, config.unlock_hotkey_vk, config.unlock_hotkey_mods)
    else {
        return;
    };
    let tray = TrayIcon::new(hwnd, "Touchpad Studio — Başlatılıyor");
    let ipc = IpcServer::start(hwnd);
    let gesture = GestureEngine::new(config.calibration.clone());
    let raw_input = RawInputProcessor::new();
    let mut actions = ActionDispatcher::new();
    if config.media_bridge_enabled {
        actions.start_media_bridge(config.media_bridge_port);
    }

    let mut app = DaemonApp {
        hwnd,
        config,
        config_path,
        active_decision: MatchDecision {
            profile_id: "desktop".into(),
            is_game: false,
            auto_lock_touchpad: false,
        },
        foreground_covers_monitor: false,
        foreground_pid: 0,
        foreground_exe: String::new(),
        gesture,
        raw_input,
        lock,
        actions,
        hud,
        tray,
        ipc,
        hooks,
    };
    app.handle_context_changed();
    app.update_tooltip();

    // Trim one-time startup working set pages once initialized.
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }

    let reg_event = app.lock.registry_event_handle();
    APP.with(|cell| {
        *cell.borrow_mut() = Some(app);
    });

    let mut msg = MSG::default();
    'main_loop: loop {
        unsafe {
            let handles = reg_event.map(|h| [h]);
            let wait = MsgWaitForMultipleObjectsEx(
                handles.as_ref().map(|a| a.as_slice()),
                u32::MAX,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            if reg_event.is_some() && wait == WAIT_OBJECT_0 {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.lock.on_os_status_registry_changed();
                        app.update_tooltip();
                    }
                });
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'main_loop;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    APP.with(|cell| {
        if let Some(mut app) = cell.borrow_mut().take() {
            app.hud.hide();
            app.lock.restore_on_shutdown();
        }
    });
}
