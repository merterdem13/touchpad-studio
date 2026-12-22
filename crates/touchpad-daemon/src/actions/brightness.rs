use windows::core::{w, BSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE,
    RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Variant::{VARIANT, VT_BSTR, VT_I4, VT_UI1, VT_UI4};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE,
};

const BRIGHTNESS_STEP: i32 = 5;

pub struct WmiBrightnessController {
    services: Option<IWbemServices>,
}

fn connect_root_wmi() -> Option<IWbemServices> {
    unsafe {
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let empty = BSTR::new();
        let ns = BSTR::from(r"ROOT\WMI");
        let services = locator
            .ConnectServer(&ns, &empty, &empty, &empty, 0, &empty, None)
            .ok()?;
        let _ = CoSetProxyBlanket(
            &services,
            10, // RPC_C_AUTHN_WINNT
            0,  // RPC_C_AUTHZ_NONE
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );
        Some(services)
    }
}

fn variant_u8(v: &VARIANT) -> Option<u8> {
    unsafe {
        let inner = &v.Anonymous.Anonymous;
        match inner.vt {
            VT_UI1 => Some(inner.Anonymous.bVal),
            VT_UI4 => Some(inner.Anonymous.ulVal.clamp(0, 255) as u8),
            _ => Some(inner.Anonymous.lVal.clamp(0, 255) as u8),
        }
    }
}

fn make_variant_u8(val: u8) -> VARIANT {
    let mut v = VARIANT::default();
    unsafe {
        let inner = &mut v.Anonymous.Anonymous;
        inner.vt = VT_UI1;
        inner.Anonymous.bVal = val;
    }
    v
}

fn make_variant_i32(val: i32) -> VARIANT {
    let mut v = VARIANT::default();
    unsafe {
        let inner = &mut v.Anonymous.Anonymous;
        inner.vt = VT_I4;
        inner.Anonymous.lVal = val;
    }
    v
}

impl WmiBrightnessController {
    pub fn new() -> Self {
        Self {
            services: connect_root_wmi(),
        }
    }

    pub fn is_available(&self) -> bool {
        self.services.is_some()
    }

    fn query_current(&self) -> Option<(u8, String)> {
        let svc = self.services.as_ref()?;
        unsafe {
            let enumerator = svc
                .ExecQuery(
                    &BSTR::from("WQL"),
                    &BSTR::from("SELECT CurrentBrightness, InstanceName FROM WmiMonitorBrightness"),
                    WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                    None,
                )
                .ok()?;
            let mut objs: [Option<IWbemClassObject>; 1] = [None];
            let mut returned = 0u32;
            let hr = enumerator.Next(-1, &mut objs, &mut returned);
            if hr.is_err() || returned == 0 {
                return None;
            }
            let obj = objs[0].as_ref()?;

            let mut cur_var = VARIANT::default();
            obj.Get(w!("CurrentBrightness"), 0, &mut cur_var, None, None)
                .ok()?;
            let current = variant_u8(&cur_var)?;

            let mut path_var = VARIANT::default();
            obj.Get(w!("__RELPATH"), 0, &mut path_var, None, None)
                .ok()?;
            let inner = &path_var.Anonymous.Anonymous;
            let rel_path = if inner.vt == VT_BSTR {
                inner.Anonymous.bstrVal.display().to_string()
            } else {
                return None;
            };
            let methods_path = rel_path.replacen("WmiMonitorBrightness", "WmiMonitorBrightnessMethods", 1);
            Some((current, methods_path))
        }
    }

    pub fn step_brightness(&mut self, delta: i8) -> Option<u8> {
        if self.services.is_none() {
            self.services = connect_root_wmi();
        }
        let (current, methods_path) = self.query_current()?;
        let next = (current as i32 + delta as i32 * BRIGHTNESS_STEP).clamp(0, 100) as u8;
        let svc = self.services.as_ref()?;

        unsafe {
            let mut class_obj: Option<IWbemClassObject> = None;
            svc.GetObject(
                &BSTR::from("WmiMonitorBrightnessMethods"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                Some(&mut class_obj),
                None,
            )
            .ok()?;
            let class_obj = class_obj?;

            let mut in_sig: Option<IWbemClassObject> = None;
            class_obj
                .GetMethod(w!("WmiSetBrightness"), 0, &mut in_sig, std::ptr::null_mut())
                .ok()?;
            let in_params = in_sig?.SpawnInstance(0).ok()?;

            let timeout_var = make_variant_i32(1);
            let bright_var = make_variant_u8(next);
            in_params.Put(w!("Timeout"), 0, &timeout_var, 0).ok()?;
            in_params.Put(w!("Brightness"), 0, &bright_var, 0).ok()?;

            svc.ExecMethod(
                &BSTR::from(methods_path),
                &BSTR::from("WmiSetBrightness"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                &in_params,
                None,
                None,
            )
            .ok()?;
        }
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    #[test]
    fn test_wmi_brightness_query_and_param_setup() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let ctrl = WmiBrightnessController::new();
        assert!(ctrl.is_available(), "WMI root\\WMI connection should succeed");
        let cur = ctrl.query_current();
        assert!(cur.is_some(), "WmiMonitorBrightness query should return current brightness");
        let (pct, path) = cur.unwrap();
        assert!(pct <= 100);
        assert!(path.contains("WmiMonitorBrightnessMethods"));
    }
}
