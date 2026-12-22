use windows::core::GUID;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

const VOLUME_STEP: f32 = 0.02;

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
            let res = unsafe {
                let current = ep.GetMasterVolumeLevelScalar();
                let muted = ep.GetMute();
                match (current, muted) {
                    (Ok(cur), Ok(m)) => {
                        let next = (cur + delta as f32 * VOLUME_STEP).clamp(0.0, 1.0);
                        let ctx = GUID::zeroed();
                        ep.SetMasterVolumeLevelScalar(next, &ctx)
                            .map(|_| ((next * 100.0).round() as u8, m.as_bool()))
                    }
                    (Err(e), _) | (_, Err(e)) => Err(e),
                }
            };
            if let Ok(out) = res {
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
            let res = unsafe {
                match (ep.GetMute(), ep.GetMasterVolumeLevelScalar()) {
                    (Ok(muted), Ok(vol)) => {
                        let next_muted = !muted.as_bool();
                        let ctx = GUID::zeroed();
                        ep.SetMute(next_muted, &ctx)
                            .map(|_| ((vol * 100.0).round() as u8, next_muted))
                    }
                    (Err(e), _) | (_, Err(e)) => Err(e),
                }
            };
            if let Ok(out) = res {
                return Some(out);
            }
        }
        None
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
}
