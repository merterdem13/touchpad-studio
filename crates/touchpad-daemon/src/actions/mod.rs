pub mod audio;
pub mod backlight;
pub mod brightness;
pub mod media_bridge;
pub mod send_input;

use audio::CoreAudioController;
use backlight::{BacklightStatus, KeyboardBacklightProvider, UniwillBacklight};
use brightness::WmiBrightnessController;
use media_bridge::MediaBridgeServer;
use touchpad_core::config::{ActionKind, AppConfig};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudIcon {
    Volume,
    Mute,
    Brightness,
    Backlight,
    SeekForward,
    SeekBackward,
    Desktop,
    LockOn,
    LockOff,
    Shortcut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HudFeedback {
    pub kind: HudIcon,
    pub percent: Option<u8>,
    pub label: &'static str,
}

const SMOOTH_SCRUB_SECONDS_PER_WIDTH: f32 = 12.0;

pub fn select_backlight_chord<'a>(
    delta: i8,
    key_up: &'a [u16],
    key_down: &'a [u16],
) -> Option<(&'a [u16], &'static str)> {
    if delta > 0 && !key_up.is_empty() {
        Some((key_up, "Klavye Işığı +"))
    } else if delta < 0 && !key_down.is_empty() {
        Some((key_down, "Klavye Işığı -"))
    } else {
        None
    }
}

pub struct ActionDispatcher {
    com_initialized: bool,
    audio: Option<CoreAudioController>,
    brightness: Option<WmiBrightnessController>,
    backlight: Option<(Box<dyn KeyboardBacklightProvider>, BacklightStatus)>,
    media_bridge: Option<MediaBridgeServer>,
}

impl ActionDispatcher {
    pub fn new() -> Self {
        Self {
            com_initialized: false,
            audio: None,
            brightness: None,
            backlight: None,
            media_bridge: None,
        }
    }

    pub fn start_media_bridge(&mut self, port: u16) {
        if self.media_bridge.is_none() {
            self.media_bridge = MediaBridgeServer::start(port);
        }
    }

    pub fn try_smooth_scrub(&self, norm_delta: f32) -> bool {
        self.media_bridge
            .as_ref()
            .map(|b| b.try_send_scrub(norm_delta * SMOOTH_SCRUB_SECONDS_PER_WIDTH))
            .unwrap_or(false)
    }

    pub fn try_smooth_scrub_end(&self) -> bool {
        self.media_bridge
            .as_ref()
            .map(|b| b.try_send_scrub_end())
            .unwrap_or(false)
    }

    fn ensure_com(&mut self) {
        if !self.com_initialized {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            self.com_initialized = true;
        }
    }

    fn ensure_audio(&mut self) -> &mut CoreAudioController {
        self.ensure_com();
        self.audio.get_or_insert_with(CoreAudioController::new)
    }

    fn ensure_brightness(&mut self) -> &mut WmiBrightnessController {
        self.ensure_com();
        self.brightness
            .get_or_insert_with(WmiBrightnessController::new)
    }

    fn ensure_backlight(&mut self) -> &mut (Box<dyn KeyboardBacklightProvider>, BacklightStatus) {
        self.ensure_com();
        self.backlight.get_or_insert_with(UniwillBacklight::probe)
    }

    pub fn capabilities(&mut self) -> (bool, bool, BacklightStatus) {
        let audio = self.ensure_audio().is_available();
        let brightness = self.ensure_brightness().is_available();
        let backlight = self.ensure_backlight().1;
        (audio, brightness, backlight)
    }

    pub fn execute(
        &mut self,
        action: &ActionKind,
        config: &AppConfig,
        fg_pid: u32,
        fg_exe: &str,
    ) -> Option<HudFeedback> {
        match action {
            ActionKind::VolumeDelta(delta) => {
                let routing = config.volume_routing;
                let fallback = config.volume_fallback;
                let (pct, muted) = self
                    .ensure_audio()
                    .step_volume_routed(*delta, routing, fallback, fg_pid, fg_exe)?;
                Some(HudFeedback {
                    kind: if muted { HudIcon::Mute } else { HudIcon::Volume },
                    percent: Some(pct),
                    label: if muted { "Sessiz" } else { "Ses" },
                })
            }
            ActionKind::MuteToggle => {
                let routing = config.volume_routing;
                let fallback = config.volume_fallback;
                let (pct, muted) = self
                    .ensure_audio()
                    .toggle_mute_routed(routing, fallback, fg_pid, fg_exe)?;
                Some(HudFeedback {
                    kind: if muted { HudIcon::Mute } else { HudIcon::Volume },
                    percent: Some(pct),
                    label: if muted { "Sessiz" } else { "Ses Açık" },
                })
            }
            ActionKind::BrightnessDelta(delta) => {
                let pct = self.ensure_brightness().step_brightness(*delta)?;
                Some(HudFeedback {
                    kind: HudIcon::Brightness,
                    percent: Some(pct),
                    label: "Parlaklık",
                })
            }
            ActionKind::BacklightDelta(delta) => {
                if let Some((chord, label)) =
                    select_backlight_chord(*delta, &config.backlight_key_up, &config.backlight_key_down)
                {
                    send_input::send_key_chord(chord);
                    Some(HudFeedback {
                        kind: HudIcon::Backlight,
                        percent: None,
                        label,
                    })
                } else {
                    let pct = self.ensure_backlight().0.step(*delta)?;
                    Some(HudFeedback {
                        kind: HudIcon::Backlight,
                        percent: Some(pct),
                        label: "Klavye Işığı",
                    })
                }
            }
            ActionKind::VideoSeekDelta { delta, mode } => {
                let smooth = if config.media_bridge_enabled {
                    let delta_seconds = *delta as f32 * 0.5;
                    self.media_bridge
                        .as_ref()
                        .map(|b| b.try_send_seek(delta_seconds))
                        .unwrap_or(false)
                } else {
                    false
                };
                if smooth {
                    Some(HudFeedback {
                        kind: if *delta >= 0 {
                            HudIcon::SeekForward
                        } else {
                            HudIcon::SeekBackward
                        },
                        percent: None,
                        label: if *delta >= 0 {
                            "İleri Sar (Akıcı)"
                        } else {
                            "Geri Sar (Akıcı)"
                        },
                    })
                } else {
                    send_input::send_video_seek(*delta, *mode);
                    Some(HudFeedback {
                        kind: if *delta >= 0 {
                            HudIcon::SeekForward
                        } else {
                            HudIcon::SeekBackward
                        },
                        percent: None,
                        label: if *delta >= 0 {
                            "İleri Sar"
                        } else {
                            "Geri Sar"
                        },
                    })
                }
            }
            ActionKind::VirtualDesktopDelta(delta) => {
                send_input::send_virtual_desktop_switch(*delta);
                Some(HudFeedback {
                    kind: HudIcon::Desktop,
                    percent: None,
                    label: if *delta >= 0 {
                        "Sonraki Masaüstü"
                    } else {
                        "Önceki Masaüstü"
                    },
                })
            }
            ActionKind::KeyChord(vks) => {
                send_input::send_key_chord(vks);
                Some(HudFeedback {
                    kind: HudIcon::Shortcut,
                    percent: None,
                    label: "Kısayol",
                })
            }
            ActionKind::None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_select_backlight_chord_picks_configured_direction_or_falls_back() {
        let up = [0x11u16, 0x76];
        let down = [0x11u16, 0x75];

        assert_eq!(
            select_backlight_chord(1, &up, &down),
            Some((&up[..], "Klavye Işığı +"))
        );
        assert_eq!(
            select_backlight_chord(-1, &up, &down),
            Some((&down[..], "Klavye Işığı -"))
        );
        assert_eq!(select_backlight_chord(0, &up, &down), None);
        assert_eq!(select_backlight_chord(1, &[], &down), None);
        assert_eq!(select_backlight_chord(-1, &up, &[]), None);
    }
}
