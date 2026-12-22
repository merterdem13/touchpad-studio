use crate::config::AppConfig;
use crate::types::TouchFrame;
use serde::{Deserialize, Serialize};

pub const PIPE_NAME: &str = r"\\.\pipe\TouchpadStudioIPC";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareCapabilities {
    pub audio_available: bool,
    pub brightness_available: bool,
    pub backlight_status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonStateSnapshot {
    pub active_profile_id: String,
    pub is_game: bool,
    pub touchpad_enabled: bool,
    pub locked_by_game: bool,
    pub restricted_open_in_game: bool,
    pub capabilities: HardwareCapabilities,
    pub config: AppConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", content = "payload", rename_all = "snake_case")]
pub enum IpcRequest {
    GetState,
    SaveConfig(AppConfig),
    ToggleTouchpadLock,
    SetLivePreview(bool),
    Ping,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "payload", rename_all = "snake_case")]
pub enum IpcResponse {
    State(DaemonStateSnapshot),
    LiveFrame(TouchFrame),
    Ack { ok: bool, message: Option<String> },
}

impl IpcRequest {
    pub fn to_json_line(&self) -> Result<String, serde_json::Error> {
        let mut s = serde_json::to_string(self)?;
        s.push('\n');
        Ok(s)
    }

    pub fn from_json_line(line: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(line.trim())
    }
}

impl IpcResponse {
    pub fn to_json_line(&self) -> Result<String, serde_json::Error> {
        let mut s = serde_json::to_string(self)?;
        s.push('\n');
        Ok(s)
    }

    pub fn from_json_line(line: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(line.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ipc_request_and_live_frame_response_roundtrip() {
        let req = IpcRequest::SetLivePreview(true);
        let line = req.to_json_line().unwrap();
        assert!(line.ends_with('\n'));
        let decoded = IpcRequest::from_json_line(&line).unwrap();
        assert_eq!(decoded, req);

        let frame = TouchFrame {
            timestamp_us: 42,
            contact_count: 1,
            contacts: vec![],
        };
        let resp = IpcResponse::LiveFrame(frame);
        let rline = resp.to_json_line().unwrap();
        assert!(rline.ends_with('\n'));
        let rdecoded = IpcResponse::from_json_line(&rline).unwrap();
        assert_eq!(rdecoded, resp);
    }
}
