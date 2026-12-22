use std::collections::HashMap;
use touchpad_core::config::{VolumeFallbackMode, VolumeRoutingMode};
use windows::core::{Interface, GUID};
use windows::Win32::Foundation::{CloseHandle, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, AudioSessionStateActive, AudioSessionStateInactive, IAudioSessionControl2,
    IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

const VOLUME_STEP: f32 = 0.02;

#[derive(Debug, Clone)]
pub struct ProcessEntry {
    #[allow(dead_code)]
    pub pid: u32,
    pub parent_pid: u32,
    pub exe_name: String,
}

pub fn matches_foreground_process(
    session_pid: u32,
    fg_pid: u32,
    fg_exe: &str,
    table: &HashMap<u32, ProcessEntry>,
) -> bool {
    if session_pid == 0 {
        return false;
    }
    if fg_pid != 0 && session_pid == fg_pid {
        return true;
    }
    if !fg_exe.is_empty() {
        if let Some(entry) = table.get(&session_pid) {
            if entry.exe_name.eq_ignore_ascii_case(fg_exe) {
                return true;
            }
        }
    }
    if fg_pid != 0 {
        let mut current = session_pid;
        for _ in 0..4 {
            let Some(entry) = table.get(&current) else {
                break;
            };
            if entry.parent_pid == 0 || entry.parent_pid == current {
                break;
            }
            if entry.parent_pid == fg_pid {
                return true;
            }
            current = entry.parent_pid;
        }
    }
    false
}

fn snapshot_process_table() -> HashMap<u32, ProcessEntry> {
    let mut table = HashMap::new();
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return table;
    };
    if snapshot.is_invalid() {
        return table;
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
    while ok {
        let nul_pos = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let exe_name = String::from_utf16_lossy(&entry.szExeFile[..nul_pos]);
        table.insert(
            entry.th32ProcessID,
            ProcessEntry {
                pid: entry.th32ProcessID,
                parent_pid: entry.th32ParentProcessID,
                exe_name,
            },
        );
        ok = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
    }
    unsafe {
        let _ = CloseHandle(snapshot);
    }
    table
}

#[cfg(test)]
pub fn count_active_render_endpoints() -> Option<usize> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let collection = enumerator
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .ok()?;
        collection.GetCount().ok().map(|n| n as usize)
    }
}

fn step_endpoint_volume(ep: &IAudioEndpointVolume, delta: i8) -> Option<(u8, bool)> {
    unsafe {
        let cur = ep.GetMasterVolumeLevelScalar().ok()?;
        let m = ep.GetMute().ok()?;
        let next = (cur + delta as f32 * VOLUME_STEP).clamp(0.0, 1.0);
        let ctx = GUID::zeroed();
        ep.SetMasterVolumeLevelScalar(next, &ctx)
            .ok()
            .map(|_| ((next * 100.0).round() as u8, m.as_bool()))
    }
}

fn toggle_endpoint_mute(ep: &IAudioEndpointVolume) -> Option<(u8, bool)> {
    unsafe {
        let muted = ep.GetMute().ok()?;
        let vol = ep.GetMasterVolumeLevelScalar().ok()?;
        let next_muted = !muted.as_bool();
        let ctx = GUID::zeroed();
        ep.SetMute(next_muted, &ctx)
            .ok()
            .map(|_| ((vol * 100.0).round() as u8, next_muted))
    }
}

struct SessionScanResult {
    matched_active_ep: Option<IAudioEndpointVolume>,
    matched_inactive_ep: Option<IAudioEndpointVolume>,
    matched_active_sessions: Vec<ISimpleAudioVolume>,
    matched_inactive_sessions: Vec<ISimpleAudioVolume>,
    active_playing_eps: Vec<IAudioEndpointVolume>,
}

fn scan_render_sessions(fg_pid: u32, fg_exe: &str) -> SessionScanResult {
    let mut result = SessionScanResult {
        matched_active_ep: None,
        matched_inactive_ep: None,
        matched_active_sessions: Vec::new(),
        matched_inactive_sessions: Vec::new(),
        active_playing_eps: Vec::new(),
    };
    let table = snapshot_process_table();

    unsafe {
        let Ok(enumerator): Result<IMMDeviceEnumerator, _> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return result;
        };
        let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return result;
        };
        let count = collection.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(device) = collection.Item(i) else {
                continue;
            };
            let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                continue;
            };
            let session_count = session_enum.GetCount().unwrap_or(0);

            let mut endpoint_has_active_non_system = false;
            let mut endpoint_matched_active = false;
            let mut endpoint_matched_inactive = false;

            for j in 0..session_count {
                let Ok(ctrl) = session_enum.GetSession(j) else {
                    continue;
                };
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                if ctrl2.IsSystemSoundsSession() == S_OK {
                    continue;
                }
                let Ok(state) = ctrl2.GetState() else {
                    continue;
                };
                if state == AudioSessionStateActive {
                    endpoint_has_active_non_system = true;
                } else if state != AudioSessionStateInactive {
                    continue;
                }

                let pid = ctrl2.GetProcessId().unwrap_or(0);
                if !matches_foreground_process(pid, fg_pid, fg_exe, &table) {
                    continue;
                }

                if state == AudioSessionStateActive {
                    endpoint_matched_active = true;
                    if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                        result.matched_active_sessions.push(vol);
                    }
                } else {
                    endpoint_matched_inactive = true;
                    if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                        result.matched_inactive_sessions.push(vol);
                    }
                }
            }

            if endpoint_has_active_non_system
                || (endpoint_matched_active && result.matched_active_ep.is_none())
                || (endpoint_matched_inactive && result.matched_inactive_ep.is_none())
            {
                if let Ok(ep_vol) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    if endpoint_has_active_non_system {
                        result.active_playing_eps.push(ep_vol.clone());
                    }
                    if endpoint_matched_active && result.matched_active_ep.is_none() {
                        result.matched_active_ep = Some(ep_vol.clone());
                    }
                    if endpoint_matched_inactive && result.matched_inactive_ep.is_none() {
                        result.matched_inactive_ep = Some(ep_vol);
                    }
                }
            }
        }
    }

    result
}

pub struct CoreAudioController {
    endpoint: Option<IAudioEndpointVolume>,
}

impl CoreAudioController {
    pub fn new() -> Self {
        let mut s = Self { endpoint: None };
        let _ = s.ensure_endpoint();
        s
    }

    pub fn is_available(&self) -> bool {
        self.endpoint.is_some()
    }

    fn acquire_endpoint() -> Option<IAudioEndpointVolume> {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
        }
    }

    fn ensure_endpoint(&mut self) -> Option<&IAudioEndpointVolume> {
        if self.endpoint.is_none() {
            self.endpoint = Self::acquire_endpoint();
        }
        self.endpoint.as_ref()
    }

    pub fn step_volume(&mut self, delta: i8) -> Option<(u8, bool)> {
        for attempt in 0..2 {
            if attempt == 1 {
                self.endpoint = None;
            }
            let ep = self.ensure_endpoint()?;
            if let Some(out) = step_endpoint_volume(ep, delta) {
                return Some(out);
            }
        }
        None
    }

    pub fn toggle_mute(&mut self) -> Option<(u8, bool)> {
        for attempt in 0..2 {
            if attempt == 1 {
                self.endpoint = None;
            }
            let ep = self.ensure_endpoint()?;
            if let Some(out) = toggle_endpoint_mute(ep) {
                return Some(out);
            }
        }
        None
    }

    pub fn step_volume_routed(
        &mut self,
        delta: i8,
        routing: VolumeRoutingMode,
        fallback: VolumeFallbackMode,
        fg_pid: u32,
        fg_exe: &str,
    ) -> Option<(u8, bool)> {
        if routing == VolumeRoutingMode::DefaultEndpoint {
            return self.step_volume(delta);
        }

        let scan = scan_render_sessions(fg_pid, fg_exe);
        match routing {
            VolumeRoutingMode::ActiveAppEndpoint => {
                if let Some(ep) = scan.matched_active_ep.or(scan.matched_inactive_ep) {
                    if let Some(out) = step_endpoint_volume(&ep, delta) {
                        return Some(out);
                    }
                }
            }
            VolumeRoutingMode::ActiveAppSession => {
                let targets = if !scan.matched_active_sessions.is_empty() {
                    &scan.matched_active_sessions
                } else {
                    &scan.matched_inactive_sessions
                };
                if !targets.is_empty() {
                    let mut first_out = None;
                    let ctx = GUID::zeroed();
                    for vol in targets {
                        unsafe {
                            if let (Ok(cur), Ok(m)) = (vol.GetMasterVolume(), vol.GetMute()) {
                                let next = (cur + delta as f32 * VOLUME_STEP).clamp(0.0, 1.0);
                                if vol.SetMasterVolume(next, &ctx).is_ok() && first_out.is_none() {
                                    first_out = Some(((next * 100.0).round() as u8, m.as_bool()));
                                }
                            }
                        }
                    }
                    if first_out.is_some() {
                        return first_out;
                    }
                }
            }
            VolumeRoutingMode::DefaultEndpoint => unreachable!(),
        }

        if fallback == VolumeFallbackMode::OnlyActivePlayingEndpoint
            && scan.active_playing_eps.len() == 1
        {
            if let Some(out) = step_endpoint_volume(&scan.active_playing_eps[0], delta) {
                return Some(out);
            }
        }
        self.step_volume(delta)
    }

    pub fn toggle_mute_routed(
        &mut self,
        routing: VolumeRoutingMode,
        fallback: VolumeFallbackMode,
        fg_pid: u32,
        fg_exe: &str,
    ) -> Option<(u8, bool)> {
        if routing == VolumeRoutingMode::DefaultEndpoint {
            return self.toggle_mute();
        }

        let scan = scan_render_sessions(fg_pid, fg_exe);
        match routing {
            VolumeRoutingMode::ActiveAppEndpoint => {
                if let Some(ep) = scan.matched_active_ep.or(scan.matched_inactive_ep) {
                    if let Some(out) = toggle_endpoint_mute(&ep) {
                        return Some(out);
                    }
                }
            }
            VolumeRoutingMode::ActiveAppSession => {
                let targets = if !scan.matched_active_sessions.is_empty() {
                    &scan.matched_active_sessions
                } else {
                    &scan.matched_inactive_sessions
                };
                if !targets.is_empty() {
                    let first = &targets[0];
                    if let (Ok(muted), Ok(cur)) =
                        unsafe { (first.GetMute(), first.GetMasterVolume()) }
                    {
                        let next_muted = !muted.as_bool();
                        let ctx = GUID::zeroed();
                        let mut any_ok = false;
                        for vol in targets {
                            if unsafe { vol.SetMute(next_muted, &ctx) }.is_ok() {
                                any_ok = true;
                            }
                        }
                        if any_ok {
                            return Some(((cur * 100.0).round() as u8, next_muted));
                        }
                    }
                }
            }
            VolumeRoutingMode::DefaultEndpoint => unreachable!(),
        }

        if fallback == VolumeFallbackMode::OnlyActivePlayingEndpoint
            && scan.active_playing_eps.len() == 1
        {
            if let Some(out) = toggle_endpoint_mute(&scan.active_playing_eps[0]) {
                return Some(out);
            }
        }
        self.toggle_mute()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    #[test]
    fn test_core_audio_endpoint_acquires_cleanly() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let ctrl = CoreAudioController::new();
        assert!(ctrl.is_available(), "CoreAudio default render endpoint should be available");
    }

    #[test]
    fn test_matches_foreground_process_handles_exact_pid_child_pid_and_same_exe() {
        let mut table = HashMap::new();
        table.insert(
            100,
            ProcessEntry {
                pid: 100,
                parent_pid: 1,
                exe_name: "brave.exe".into(),
            },
        );
        table.insert(
            200,
            ProcessEntry {
                pid: 200,
                parent_pid: 100,
                exe_name: "audio_service.exe".into(),
            },
        );
        table.insert(
            300,
            ProcessEntry {
                pid: 300,
                parent_pid: 200,
                exe_name: "helper.exe".into(),
            },
        );
        table.insert(
            400,
            ProcessEntry {
                pid: 400,
                parent_pid: 1,
                exe_name: "Brave.EXE".into(),
            },
        );
        table.insert(
            500,
            ProcessEntry {
                pid: 500,
                parent_pid: 1,
                exe_name: "spotify.exe".into(),
            },
        );

        assert!(matches_foreground_process(100, 100, "brave.exe", &table));
        assert!(matches_foreground_process(200, 100, "brave.exe", &table));
        assert!(matches_foreground_process(300, 100, "brave.exe", &table));
        assert!(matches_foreground_process(400, 100, "brave.exe", &table));
        assert!(!matches_foreground_process(500, 100, "brave.exe", &table));
    }

    #[test]
    fn test_core_audio_enumerates_active_render_endpoints() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let count = count_active_render_endpoints().expect("render endpoint enumeration should succeed");
        assert!(count >= 1, "expected at least one active render endpoint");
    }
}
