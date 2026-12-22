use crate::calibration::CalibrationSpec;
use crate::types::{CornerId, EdgeId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoSeekMode {
    Arrows,
    JL,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ActionKind {
    VolumeDelta(i8),
    MuteToggle,
    BrightnessDelta(i8),
    BacklightDelta(i8),
    VideoSeekDelta { delta: i8, mode: VideoSeekMode },
    VirtualDesktopDelta(i8),
    KeyChord(Vec<u16>),
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TriggerKind {
    EdgeSlider { edge: EdgeId, inverted: bool },
    CornerTap { corner: CornerId, tap_count: u8 },
    // Extensible future triggers (Spec §5.3)
    HoldAndSlide { edge: EdgeId },
    MultiFingerSwipe { fingers: u8, direction: EdgeId },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneBinding {
    pub trigger: TriggerKind,
    pub action: ActionKind,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileConfig {
    pub id: String,
    pub name: String,
    pub exe_names: Vec<String>,
    pub title_keywords: Vec<String>,
    pub bindings: Vec<ZoneBinding>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    pub profiles: Vec<ProfileConfig>,
    pub game_auto_detect: bool,
    pub game_allowlist: Vec<String>,
    pub game_denylist: Vec<String>,
    pub game_folder_patterns: Vec<String>,
    pub media_native_players: Vec<String>,
    pub media_browsers: Vec<String>,
    pub media_title_keywords: Vec<String>,
    pub unlock_hotkey_mods: u32,
    pub unlock_hotkey_vk: u32,
    pub hud_enabled: bool,
    pub calibration: CalibrationSpec,
}

pub const MOD_ALT_VAL: u32 = 0x0001;
pub const MOD_CONTROL_VAL: u32 = 0x0002;
pub const VK_T_VAL: u32 = 0x54;

impl AppConfig {
    pub fn default_with_profiles() -> Self {
        Self::default_with_calibration(CalibrationSpec::embedded_default())
    }

    pub fn default_with_calibration(calibration: CalibrationSpec) -> Self {
        let desktop_bindings = vec![
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Right,
                    inverted: false,
                },
                action: ActionKind::VolumeDelta(1),
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::CornerTap {
                    corner: CornerId::TopRight,
                    tap_count: 1,
                },
                action: ActionKind::MuteToggle,
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Left,
                    inverted: false,
                },
                action: ActionKind::BrightnessDelta(1),
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Top,
                    inverted: false,
                },
                action: ActionKind::BacklightDelta(1),
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Bottom,
                    inverted: false,
                },
                action: ActionKind::VirtualDesktopDelta(1),
                enabled: true,
            },
        ];

        let media_bindings = vec![
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Right,
                    inverted: false,
                },
                action: ActionKind::VolumeDelta(1),
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::CornerTap {
                    corner: CornerId::TopRight,
                    tap_count: 1,
                },
                action: ActionKind::MuteToggle,
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Left,
                    inverted: false,
                },
                action: ActionKind::BrightnessDelta(1),
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Top,
                    inverted: false,
                },
                action: ActionKind::BacklightDelta(1),
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Bottom,
                    inverted: false,
                },
                action: ActionKind::VideoSeekDelta {
                    delta: 1,
                    mode: VideoSeekMode::Arrows,
                },
                enabled: true,
            },
        ];

        let game_bindings = vec![
            ZoneBinding {
                trigger: TriggerKind::CornerTap {
                    corner: CornerId::TopRight,
                    tap_count: 1,
                },
                action: ActionKind::MuteToggle,
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Right,
                    inverted: false,
                },
                action: ActionKind::VolumeDelta(1),
                enabled: false,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Left,
                    inverted: false,
                },
                action: ActionKind::None,
                enabled: false,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Top,
                    inverted: false,
                },
                action: ActionKind::None,
                enabled: false,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Bottom,
                    inverted: false,
                },
                action: ActionKind::None,
                enabled: false,
            },
        ];

        Self {
            profiles: vec![
                ProfileConfig {
                    id: "desktop".into(),
                    name: "Masaüstü / Genel".into(),
                    exe_names: vec![],
                    title_keywords: vec![],
                    bindings: desktop_bindings,
                },
                ProfileConfig {
                    id: "media".into(),
                    name: "Medya / Video".into(),
                    exe_names: vec![],
                    title_keywords: vec![],
                    bindings: media_bindings,
                },
                ProfileConfig {
                    id: "game".into(),
                    name: "Oyun".into(),
                    exe_names: vec![],
                    title_keywords: vec![],
                    bindings: game_bindings,
                },
            ],
            game_auto_detect: true,
            game_allowlist: vec![],
            game_denylist: vec![],
            game_folder_patterns: vec![
                "steamapps\\common".into(),
                "epic games".into(),
                "xboxgames".into(),
                "riot games".into(),
            ],
            media_native_players: vec![
                "vlc.exe".into(),
                "mpv.exe".into(),
                "potplayermini64.exe".into(),
                "microsoft.media.player.exe".into(),
            ],
            media_browsers: vec![
                "chrome.exe".into(),
                "msedge.exe".into(),
                "brave.exe".into(),
                "firefox.exe".into(),
                "opera.exe".into(),
            ],
            media_title_keywords: vec![
                "youtube".into(),
                "netflix".into(),
                "twitch".into(),
                "prime video".into(),
                "disney+".into(),
            ],
            unlock_hotkey_mods: MOD_CONTROL_VAL | MOD_ALT_VAL,
            unlock_hotkey_vk: VK_T_VAL,
            hud_enabled: true,
            calibration,
        }
    }

    pub fn profile_by_id(&self, id: &str) -> Option<&ProfileConfig> {
        self.profiles.iter().find(|p| p.id == id)
    }
}
