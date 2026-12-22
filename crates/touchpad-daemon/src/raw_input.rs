use std::collections::HashMap;
use std::ffi::c_void;
use touchpad_core::hid_parser::PtpReportDecoder;
use touchpad_core::types::TouchFrame;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWHID, RAWINPUT,
    RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK, RIDEV_REMOVE, RIDI_PREPARSEDDATA, RID_INPUT,
    RIM_TYPEHID, RIM_TYPEMOUSE,
};

const USAGE_PAGE_GENERIC_DESKTOP: u16 = 0x01;
const USAGE_MOUSE: u16 = 0x02;
const USAGE_PAGE_DIGITIZER: u16 = 0x0D;
const USAGE_TOUCHPAD: u16 = 0x05;

pub enum RawInputEvent {
    Touch(TouchFrame),
    ExternalMouseActivity,
}

struct CachedPtp {
    preparsed: Vec<u8>,
    decoder: PtpReportDecoder,
}

pub struct RawInputProcessor {
    qpc_freq: i64,
    qpc_start: i64,
    devices: HashMap<isize, Option<CachedPtp>>,
    buf: Vec<u8>,
    mouse_watch_active: bool,
}

impl RawInputProcessor {
    pub fn new() -> Self {
        let mut qpc_freq = 0i64;
        let mut qpc_start = 0i64;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut qpc_freq);
            let _ = QueryPerformanceCounter(&mut qpc_start);
        }
        Self {
            qpc_freq,
            qpc_start,
            devices: HashMap::new(),
            buf: Vec::with_capacity(256),
            mouse_watch_active: false,
        }
    }

    pub fn register(hwnd: HWND) -> Result<(), String> {
        let rids = [RAWINPUTDEVICE {
            usUsagePage: USAGE_PAGE_DIGITIZER,
            usUsage: USAGE_TOUCHPAD,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        }];
        unsafe { RegisterRawInputDevices(&rids, std::mem::size_of::<RAWINPUTDEVICE>() as u32) }
            .map_err(|e| format!("RegisterRawInputDevices failed: {e}"))
    }

    pub fn set_external_mouse_watch(&mut self, hwnd: HWND, enabled: bool) {
        if self.mouse_watch_active == enabled {
            return;
        }
        let rid = if enabled {
            RAWINPUTDEVICE {
                usUsagePage: USAGE_PAGE_GENERIC_DESKTOP,
                usUsage: USAGE_MOUSE,
                dwFlags: RIDEV_INPUTSINK,
                hwndTarget: hwnd,
            }
        } else {
            RAWINPUTDEVICE {
                usUsagePage: USAGE_PAGE_GENERIC_DESKTOP,
                usUsage: USAGE_MOUSE,
                dwFlags: RIDEV_REMOVE,
                hwndTarget: HWND::default(),
            }
        };
        if unsafe { RegisterRawInputDevices(&[rid], std::mem::size_of::<RAWINPUTDEVICE>() as u32) }
            .is_ok()
        {
            self.mouse_watch_active = enabled;
        }
    }

    fn qpc_now_us(&self) -> u64 {
        if self.qpc_freq <= 0 {
            return 0;
        }
        let mut now = 0i64;
        unsafe {
            let _ = QueryPerformanceCounter(&mut now);
        }
        let delta = now.saturating_sub(self.qpc_start).max(0) as u128;
        ((delta * 1_000_000u128) / self.qpc_freq as u128) as u64
    }

    fn load_ptp(hdevice: HANDLE) -> Option<CachedPtp> {
        let mut prep_len: u32 = 0;
        let res = unsafe {
            GetRawInputDeviceInfoW(Some(hdevice), RIDI_PREPARSEDDATA, None, &mut prep_len)
        };
        if res == u32::MAX || prep_len == 0 {
            return None;
        }
        let mut preparsed = vec![0u8; prep_len as usize];
        let copied = unsafe {
            GetRawInputDeviceInfoW(
                Some(hdevice),
                RIDI_PREPARSEDDATA,
                Some(preparsed.as_mut_ptr() as *mut c_void),
                &mut prep_len,
            )
        };
        if copied == u32::MAX {
            return None;
        }
        let decoder = PtpReportDecoder::from_preparsed_data(&preparsed).ok()?;
        Some(CachedPtp { preparsed, decoder })
    }

    pub fn process_wm_input(&mut self, lparam: LPARAM) -> Vec<RawInputEvent> {
        let hraw = HRAWINPUT(lparam.0 as *mut c_void);
        let header_size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        let mut size: u32 = 0;
        let status = unsafe { GetRawInputData(hraw, RID_INPUT, None, &mut size, header_size) };
        if status == u32::MAX || size < header_size {
            return Vec::new();
        }

        if self.buf.len() < size as usize {
            self.buf.resize(size as usize, 0);
        }
        let read = unsafe {
            GetRawInputData(
                hraw,
                RID_INPUT,
                Some(self.buf.as_mut_ptr() as *mut c_void),
                &mut size,
                header_size,
            )
        };
        if read == u32::MAX || (read as usize) < std::mem::size_of::<RAWINPUT>() {
            return Vec::new();
        }

        let raw = unsafe { &*(self.buf.as_ptr() as *const RAWINPUT) };
        if raw.header.dwType == RIM_TYPEMOUSE.0 {
            if !raw.header.hDevice.0.is_null() {
                return vec![RawInputEvent::ExternalMouseActivity];
            }
            return Vec::new();
        }

        if raw.header.dwType != RIM_TYPEHID.0 {
            return Vec::new();
        }

        let hid = unsafe { &raw.data.hid };
        let dw_size_hid = hid.dwSizeHid as usize;
        let dw_count = hid.dwCount as usize;
        if dw_size_hid == 0 || dw_count == 0 {
            return Vec::new();
        }

        let data_offset =
            std::mem::offset_of!(RAWINPUT, data) + std::mem::offset_of!(RAWHID, bRawData);
        let Some(total_bytes) = dw_size_hid.checked_mul(dw_count) else {
            return Vec::new();
        };
        if data_offset + total_bytes > read as usize {
            return Vec::new();
        }

        let dev_key = raw.header.hDevice.0 as isize;
        if !self.devices.contains_key(&dev_key) {
            let cached = Self::load_ptp(raw.header.hDevice);
            self.devices.insert(dev_key, cached);
        }
        let Some(cached) = self.devices.get(&dev_key).and_then(|v| v.as_ref()) else {
            return Vec::new();
        };

        let ts = self.qpc_now_us();
        let mut events = Vec::with_capacity(dw_count);
        for i in 0..dw_count {
            let start = data_offset + i * dw_size_hid;
            let report = &self.buf[start..start + dw_size_hid];
            if let Ok(frame) = cached.decoder.decode_report(&cached.preparsed, report, ts) {
                events.push(RawInputEvent::Touch(frame));
            }
        }
        events
    }
}
