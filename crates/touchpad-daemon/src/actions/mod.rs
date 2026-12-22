pub mod audio;
pub mod backlight;
pub mod brightness;
pub mod send_input;

use audio::CoreAudioController;
use backlight::{BacklightStatus, KeyboardBacklightProvider, UniwillBacklight};
use brightness::WmiBrightnessController;
use touchpad_core::config::ActionKind;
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

pub struct ActionDispatcher {
    audio: CoreAudioController,
    brightness: WmiBrightnessController,
    backlight: Box<dyn KeyboardBacklightProvider>,
    backlight_status: BacklightStatus,
}

impl ActionDispatcher {
    pub fn new() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let audio = CoreAudioController::new();
        let brightness = WmiBrightnessController::new();
        let (backlight, backlight_status) = UniwillBacklight::probe();
        Self {
            audio,
            brightness,
            backlight,
            backlight_status,
        }
    }

    pub fn audio_available(&self) -> bool {
        self.audio.is_available()
    }

    pub fn brightness_available(&self) -> bool {
        self.brightness.is_available()
    }

    pub fn backlight_status(&self) -> BacklightStatus {
        self.backlight_status
    }

    pub fn execute(&mut self, action: &ActionKind) -> Option<HudFeedback> {
        match action {
            ActionKind::VolumeDelta(delta) => {
                let (pct, muted) = self.audio.step_volume(*delta)?;
                Some(HudFeedback {
                    kind: if muted { HudIcon::Mute } else { HudIcon::Volume },
                    percent: Some(pct),
                    label: if muted { "Sessiz" } else { "Ses" },
                })
            }
            ActionKind::MuteToggle => {
                let (pct, muted) = self.audio.toggle_mute()?;
                Some(HudFeedback {
                    kind: if muted { HudIcon::Mute } else { HudIcon::Volume },
                    percent: Some(pct),
                    label: if muted { "Sessiz" } else { "Ses Açık" },
                })
            }
            ActionKind::BrightnessDelta(delta) => {
                let pct = self.brightness.step_brightness(*delta)?;
                Some(HudFeedback {
                    kind: HudIcon::Brightness,
                    percent: Some(pct),
                    label: "Parlaklık",
                })
            }
            ActionKind::BacklightDelta(delta) => {
                let pct = self.backlight.step(*delta)?;
                Some(HudFeedback {
                    kind: HudIcon::Backlight,
                    percent: Some(pct),
                    label: "Klavye Işığı",
                })
            }
            ActionKind::VideoSeekDelta { delta, mode } => {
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
