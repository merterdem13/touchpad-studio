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
    com_initialized: bool,
    audio: Option<CoreAudioController>,
    brightness: Option<WmiBrightnessController>,
    backlight: Option<(Box<dyn KeyboardBacklightProvider>, BacklightStatus)>,
}

impl ActionDispatcher {
    pub fn new() -> Self {
        Self {
            com_initialized: false,
            audio: None,
            brightness: None,
            backlight: None,
        }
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

    pub fn execute(&mut self, action: &ActionKind) -> Option<HudFeedback> {
        match action {
            ActionKind::VolumeDelta(delta) => {
                let (pct, muted) = self.ensure_audio().step_volume(*delta)?;
                Some(HudFeedback {
                    kind: if muted { HudIcon::Mute } else { HudIcon::Volume },
                    percent: Some(pct),
                    label: if muted { "Sessiz" } else { "Ses" },
                })
            }
            ActionKind::MuteToggle => {
                let (pct, muted) = self.ensure_audio().toggle_mute()?;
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
                let pct = self.ensure_backlight().0.step(*delta)?;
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
