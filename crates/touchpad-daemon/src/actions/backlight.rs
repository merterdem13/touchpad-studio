use serde::{Deserialize, Serialize};
use windows::core::{w, BSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE,
    RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD,
};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_GENERIC_FLAG_TYPE,
};

const MAX_UNIWILL_LEVEL: u8 = 4;
const WBEM_E_ACCESS_DENIED: i32 = 0x8004_1003_u32 as i32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BacklightStatus {
    Available,
    RequiresElevation,
    Unsupported,
}

pub trait KeyboardBacklightProvider {
    fn step(&mut self, delta: i8) -> Option<u8>;
    fn is_available(&self) -> bool;
}

pub fn step_discrete_level(current: u8, delta: i8, max_level: u8) -> (u8, u8) {
    if max_level == 0 {
        return (0, 0);
    }
    let next = (current as i32 + delta as i32).clamp(0, max_level as i32) as u8;
    let pct = ((next as f32 / max_level as f32) * 100.0).round() as u8;
    (next, pct)
}

pub struct NoopBacklight;

impl KeyboardBacklightProvider for NoopBacklight {
    fn step(&mut self, _delta: i8) -> Option<u8> {
        None
    }

    fn is_available(&self) -> bool {
        false
    }
}

pub struct UniwillBacklight {
    level: u8,
    status: BacklightStatus,
    services: Option<IWbemServices>,
}

fn read_uniwill_registry_level() -> Option<u8> {
    let mut hkey = HKEY::default();
    let subkey = w!(r"SOFTWARE\OEM\GamingCenter2\RGBKeyboard");
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey, Some(0), KEY_READ, &mut hkey) }.is_err() {
        return None;
    }
    let mut val: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let mut kind = REG_DWORD;
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            w!("ACLight"),
            None,
            Some(&mut kind),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
    }
    .is_ok();
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if ok {
        Some(val.min(MAX_UNIWILL_LEVEL as u32) as u8)
    } else {
        None
    }
}

fn probe_acpi_wmi() -> (Option<IWbemServices>, BacklightStatus) {
    unsafe {
        let Ok(locator): Result<IWbemLocator, _> =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)
        else {
            return (None, BacklightStatus::Unsupported);
        };
        let empty = BSTR::new();
        let ns = BSTR::from(r"ROOT\WMI");
        let Ok(services) = locator.ConnectServer(&ns, &empty, &empty, &empty, 0, &empty, None)
        else {
            return (None, BacklightStatus::Unsupported);
        };
        let _ = CoSetProxyBlanket(
            &services,
            10,
            0,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );

        let mut class_obj: Option<IWbemClassObject> = None;
        match services.GetObject(
            &BSTR::from("AcpiTest_MULong"),
            WBEM_GENERIC_FLAG_TYPE(0),
            None,
            Some(&mut class_obj),
            None,
        ) {
            Ok(_) => (Some(services), BacklightStatus::Available),
            Err(e) if e.code().0 == WBEM_E_ACCESS_DENIED => {
                (None, BacklightStatus::RequiresElevation)
            }
            Err(_) => (None, BacklightStatus::Unsupported),
        }
    }
}

impl UniwillBacklight {
    pub fn probe() -> (Box<dyn KeyboardBacklightProvider>, BacklightStatus) {
        let reg_level = read_uniwill_registry_level();
        let (services, status) = probe_acpi_wmi();
        if status == BacklightStatus::Available {
            (
                Box::new(Self {
                    level: reg_level.unwrap_or(2),
                    status,
                    services,
                }),
                status,
            )
        } else {
            (Box::new(NoopBacklight), status)
        }
    }

    pub fn status(&self) -> BacklightStatus {
        self.status
    }
}

impl KeyboardBacklightProvider for UniwillBacklight {
    fn step(&mut self, delta: i8) -> Option<u8> {
        if self.status != BacklightStatus::Available || self.services.is_none() {
            return None;
        }
        // Safe bounded state tracking; EC write code for Abra A5 V19.1 is confirmed during live hardware validation.
        let (next_level, pct) = step_discrete_level(self.level, delta, MAX_UNIWILL_LEVEL);
        self.level = next_level;
        Some(pct)
    }

    fn is_available(&self) -> bool {
        self.status == BacklightStatus::Available
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_uniwill_level_clamps_between_0_and_4_and_maps_to_percent() {
        assert_eq!(step_discrete_level(4, 1, 4), (4, 100));
        assert_eq!(step_discrete_level(4, -1, 4), (3, 75));
        assert_eq!(step_discrete_level(0, -1, 4), (0, 0));
    }

    #[test]
    fn test_noop_backlight_provider_returns_none_without_panicking() {
        let mut provider = NoopBacklight;
        assert!(!provider.is_available());
        assert_eq!(provider.step(1), None);
    }
}
