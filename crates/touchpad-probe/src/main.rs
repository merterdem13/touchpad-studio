use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use touchpad_core::calibration::{
    analyze_four_edge_logs, CalibrationSpec, EdgeCalibration, ProbeSample,
};
use touchpad_core::hid_parser::PtpReportDecoder;
use touchpad_core::types::{PtpDescriptorMeta, PtpDeviceCaps};
use windows::core::w;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWHID, RAWINPUT,
    RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK, RIDI_DEVICENAME, RIDI_PREPARSEDDATA,
    RID_INPUT, RIM_TYPEHID,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage, HWND_MESSAGE, MSG, WM_CLOSE,
    WM_DESTROY, WM_INPUT, WNDCLASSW,
};

const USAGE_PAGE_DIGITIZER: u16 = 0x0D;
const USAGE_TOUCHPAD: u16 = 0x05;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum JsonlRecord {
    Header {
        meta: PtpDescriptorMeta,
    },
    Sample {
        #[serde(flatten)]
        sample: ProbeSample,
    },
}

struct EdgeSessionSpec {
    step_label: &'static str,
    file_name: &'static str,
    instruction: &'static str,
}

const EDGE_SESSIONS: [EdgeSessionSpec; 4] = [
    EdgeSessionSpec {
        step_label: "1/4 SOL KENAR (Left Edge)",
        file_name: "left_edge.jsonl",
        instruction: "Parmağınızı sol fiziksel kenar boyunca 5-8 kez yukarı/aşağı kaydırın.",
    },
    EdgeSessionSpec {
        step_label: "2/4 ÜST KENAR (Top Edge)",
        file_name: "top_edge.jsonl",
        instruction: "Parmağınızı üst fiziksel kenar boyunca 5-8 kez sağa/sola kaydırın.",
    },
    EdgeSessionSpec {
        step_label: "3/4 SAĞ KENAR (Right Edge)",
        file_name: "right_edge.jsonl",
        instruction: "Parmağınızı sağ fiziksel kenar boyunca 5-8 kez yukarı/aşağı kaydırın.",
    },
    EdgeSessionSpec {
        step_label: "4/4 ALT KENAR (Bottom Edge)",
        file_name: "bottom_edge.jsonl",
        instruction: "Parmağınızı alt fiziksel kenar boyunca 5-8 kez sağa/sola kaydırın.",
    },
];

struct ActiveSession {
    writer: BufWriter<File>,
    header_written: bool,
    packet_count: u64,
    active_samples: u64,
    low_conf_samples: u64,
    x_min: i32,
    x_max: i32,
    y_min: i32,
    y_max: i32,
    last_device: Option<String>,
}

impl ActiveSession {
    fn new(path: &Path) -> Result<Self, String> {
        let file = File::create(path)
            .map_err(|e| format!("failed to create {}: {e}", path.display()))?;
        Ok(Self {
            writer: BufWriter::new(file),
            header_written: false,
            packet_count: 0,
            active_samples: 0,
            low_conf_samples: 0,
            x_min: i32::MAX,
            x_max: i32::MIN,
            y_min: i32::MAX,
            y_max: i32::MIN,
            last_device: None,
        })
    }

    fn write_header_once(&mut self, meta: &PtpDescriptorMeta) {
        if self.header_written {
            return;
        }
        let rec = JsonlRecord::Header { meta: meta.clone() };
        if let Ok(line) = serde_json::to_string(&rec) {
            let _ = writeln!(self.writer, "{line}");
            self.header_written = true;
            self.last_device = Some(meta.device_id.clone());
        }
    }

    fn write_sample(&mut self, sample: ProbeSample) {
        if sample.tip_switch {
            self.active_samples += 1;
            if !sample.confidence {
                self.low_conf_samples += 1;
            }
            self.x_min = self.x_min.min(sample.x_raw);
            self.x_max = self.x_max.max(sample.x_raw);
            self.y_min = self.y_min.min(sample.y_raw);
            self.y_max = self.y_max.max(sample.y_raw);
        }
        let rec = JsonlRecord::Sample { sample };
        if let Ok(line) = serde_json::to_string(&rec) {
            let _ = writeln!(self.writer, "{line}");
        }
    }

    fn finish(mut self) -> SessionSummary {
        let _ = self.writer.flush();
        SessionSummary {
            packet_count: self.packet_count,
            active_samples: self.active_samples,
            low_conf_samples: self.low_conf_samples,
            x_min: self.x_min,
            x_max: self.x_max,
            y_min: self.y_min,
            y_max: self.y_max,
            device_id: self.last_device,
        }
    }
}

struct SessionSummary {
    packet_count: u64,
    active_samples: u64,
    low_conf_samples: u64,
    x_min: i32,
    x_max: i32,
    y_min: i32,
    y_max: i32,
    device_id: Option<String>,
}

struct CachedDevice {
    device_id: String,
    preparsed: Vec<u8>,
    decoder: PtpReportDecoder,
}

struct ListenerState {
    session: Arc<Mutex<Option<ActiveSession>>>,
    total_packets: Arc<AtomicU64>,
    detected_device: Arc<Mutex<Option<String>>>,
    qpc_freq: i64,
    qpc_start: i64,
    devices: HashMap<isize, Option<CachedDevice>>,
}

static LISTENER_STATE: Mutex<Option<ListenerState>> = Mutex::new(None);

fn qpc_now_us(start: i64, freq: i64) -> u64 {
    if freq <= 0 {
        return 0;
    }
    let mut now = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
    }
    let delta = now.saturating_sub(start).max(0) as u128;
    ((delta * 1_000_000u128) / freq as u128) as u64
}

fn load_device_cache(hdevice: HANDLE) -> Option<CachedDevice> {
    let mut name_len: u32 = 0;
    let res = unsafe {
        GetRawInputDeviceInfoW(Some(hdevice), RIDI_DEVICENAME, None, &mut name_len)
    };
    if res == u32::MAX || name_len == 0 {
        return None;
    }
    let mut name_buf = vec![0u16; name_len as usize];
    let copied = unsafe {
        GetRawInputDeviceInfoW(
            Some(hdevice),
            RIDI_DEVICENAME,
            Some(name_buf.as_mut_ptr() as *mut c_void),
            &mut name_len,
        )
    };
    if copied == u32::MAX {
        return None;
    }
    let end = name_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(name_buf.len());
    let device_id = String::from_utf16_lossy(&name_buf[..end]);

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
    Some(CachedDevice {
        device_id,
        preparsed,
        decoder,
    })
}

fn handle_wm_input(lparam: LPARAM) {
    let hraw = HRAWINPUT(lparam.0 as *mut c_void);
    let header_size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
    let mut size: u32 = 0;
    let status = unsafe { GetRawInputData(hraw, RID_INPUT, None, &mut size, header_size) };
    if status == u32::MAX || size < header_size {
        return;
    }

    let mut buf = vec![0u8; size as usize];
    let read = unsafe {
        GetRawInputData(
            hraw,
            RID_INPUT,
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut size,
            header_size,
        )
    };
    if read == u32::MAX || (read as usize) < std::mem::size_of::<RAWINPUT>() {
        return;
    }

    let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
    if raw.header.dwType != RIM_TYPEHID.0 {
        return;
    }
    let hid = unsafe { &raw.data.hid };
    let dw_size_hid = hid.dwSizeHid as usize;
    let dw_count = hid.dwCount as usize;
    if dw_size_hid == 0 || dw_count == 0 {
        return;
    }

    let data_offset =
        std::mem::offset_of!(RAWINPUT, data) + std::mem::offset_of!(RAWHID, bRawData);
    let total_bytes = match dw_size_hid.checked_mul(dw_count) {
        Some(n) => n,
        None => return,
    };
    if data_offset + total_bytes > read as usize {
        return;
    }

    let mut cursor = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut cursor);
    }

    let mut guard = match LISTENER_STATE.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    let state = match guard.as_mut() {
        Some(s) => s,
        None => return,
    };

    let dev_key = raw.header.hDevice.0 as isize;
    if !state.devices.contains_key(&dev_key) {
        let cached = load_device_cache(raw.header.hDevice);
        if let Some(ref c) = cached {
            if let Ok(mut d) = state.detected_device.lock() {
                if d.is_none() {
                    *d = Some(c.device_id.clone());
                }
            }
        }
        state.devices.insert(dev_key, cached);
    }
    let cached = match state.devices.get(&dev_key).and_then(|v| v.as_ref()) {
        Some(c) => c,
        None => return,
    };

    let timestamp_us = qpc_now_us(state.qpc_start, state.qpc_freq);
    state.total_packets.fetch_add(1, Ordering::Relaxed);

    let mut session_guard = match state.session.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    let active = match session_guard.as_mut() {
        Some(s) => s,
        None => return,
    };

    let meta = cached.decoder.descriptor_meta(&cached.device_id);
    active.write_header_once(&meta);
    active.packet_count += 1;

    for i in 0..dw_count {
        let start = data_offset + i * dw_size_hid;
        let report = &buf[start..start + dw_size_hid];
        if let Ok(frame) = cached
            .decoder
            .decode_report(&cached.preparsed, report, timestamp_us)
        {
            for contact in frame.contacts {
                active.write_sample(ProbeSample {
                    timestamp_us: frame.timestamp_us,
                    contact_count: frame.contact_count,
                    contact_id: contact.contact_id,
                    x_raw: contact.x_raw,
                    y_raw: contact.y_raw,
                    tip_switch: contact.tip_switch,
                    confidence: contact.confidence,
                    cursor_x: cursor.x,
                    cursor_y: cursor.y,
                });
            }
        }
    }
}

unsafe extern "system" fn probe_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_INPUT => {
            handle_wm_input(lparam);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn spawn_raw_input_thread(
    session: Arc<Mutex<Option<ActiveSession>>>,
    total_packets: Arc<AtomicU64>,
    detected_device: Arc<Mutex<Option<String>>>,
) -> Result<(isize, std::thread::JoinHandle<()>), String> {
    let (tx, rx) = mpsc::channel::<Result<isize, String>>();
    let handle = std::thread::spawn(move || {
        let mut qpc_freq = 0i64;
        let mut qpc_start = 0i64;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut qpc_freq);
            let _ = QueryPerformanceCounter(&mut qpc_start);
        }

        if let Ok(mut guard) = LISTENER_STATE.lock() {
            *guard = Some(ListenerState {
                session,
                total_packets,
                detected_device,
                qpc_freq,
                qpc_start,
                devices: HashMap::new(),
            });
        }

        let hinstance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let class_name = w!("TouchpadProbeRawInput");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(probe_wndproc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }

        let hwnd = match unsafe {
            CreateWindowExW(
                Default::default(),
                class_name,
                w!("TouchpadProbe"),
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(hinstance.into()),
                None,
            )
        } {
            Ok(h) => h,
            Err(e) => {
                let _ = tx.send(Err(format!("CreateWindowExW failed: {e}")));
                return;
            }
        };

        let rid = [RAWINPUTDEVICE {
            usUsagePage: USAGE_PAGE_DIGITIZER,
            usUsage: USAGE_TOUCHPAD,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        }];
        if let Err(e) =
            unsafe { RegisterRawInputDevices(&rid, std::mem::size_of::<RAWINPUTDEVICE>() as u32) }
        {
            let _ = tx.send(Err(format!("RegisterRawInputDevices failed: {e}")));
            return;
        }

        let _ = tx.send(Ok(hwnd.0 as isize));

        let mut msg = MSG::default();
        unsafe {
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        if let Ok(mut guard) = LISTENER_STATE.lock() {
            *guard = None;
        }
    });

    let hwnd_raw = rx
        .recv()
        .map_err(|_| "Raw input thread exited before initialization".to_string())??;
    Ok((hwnd_raw, handle))
}

fn read_line_trimmed() -> String {
    let mut input = String::new();
    let _ = io::stdin().read_line(&mut input);
    input.trim().to_string()
}

fn run_record(out_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create {}: {e}", out_dir.display()))?;

    let session_slot: Arc<Mutex<Option<ActiveSession>>> = Arc::new(Mutex::new(None));
    let total_packets = Arc::new(AtomicU64::new(0));
    let detected_device: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    let (hwnd_raw, thread) = spawn_raw_input_thread(
        Arc::clone(&session_slot),
        Arc::clone(&total_packets),
        Arc::clone(&detected_device),
    )?;

    println!("=== Touchpad Studio — Aşama 0 Kenar Kalibrasyon Kaydedici ===");
    println!("Çıktı klasörü: {}", out_dir.display());
    println!("Önemli: Windows Precision Touchpad'in AÇIK olduğundan emin olun.");
    println!("4 kenarı sırayla kaydedeceğiz (Sol -> Üst -> Sağ -> Alt).\n");

    let stop_flag = Arc::new(AtomicBool::new(false));
    for spec in &EDGE_SESSIONS {
        loop {
            let file_path = out_dir.join(spec.file_name);
            println!("------------------------------------------------------------");
            println!("{} -> {}", spec.step_label, file_path.display());
            println!("{}", spec.instruction);
            print!("Kaydı başlatmak için ENTER'a basın...");
            let _ = io::stdout().flush();
            let _ = read_line_trimmed();

            let active = ActiveSession::new(&file_path)?;
            {
                let mut guard = session_slot
                    .lock()
                    .map_err(|_| "session mutex poisoned".to_string())?;
                *guard = Some(active);
            }

            let start_packets = total_packets.load(Ordering::Relaxed);
            stop_flag.store(false, Ordering::Relaxed);
            let counter_stop = Arc::clone(&stop_flag);
            let counter_ref = Arc::clone(&session_slot);
            let progress_thread = std::thread::spawn(move || {
                while !counter_stop.load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    if let Ok(guard) = counter_ref.lock() {
                        if let Some(s) = guard.as_ref() {
                            print!(
                                "\r  Kayıt sürüyor... paket: {:>5} | aktif temas: {:>5}   ",
                                s.packet_count, s.active_samples
                            );
                            let _ = io::stdout().flush();
                        }
                    }
                }
            });

            println!("Kayıt başladı. Bitirmek için ENTER'a basın.");
            let _ = read_line_trimmed();
            stop_flag.store(true, Ordering::Relaxed);
            let _ = progress_thread.join();

            let finished = {
                let mut guard = session_slot
                    .lock()
                    .map_err(|_| "session mutex poisoned".to_string())?;
                guard.take().map(|s| s.finish())
            };

            println!();
            if let Some(sum) = finished {
                if sum.active_samples == 0 {
                    let seen_total = total_packets.load(Ordering::Relaxed) - start_packets;
                    println!(
                        "UYARI: Bu kenarda 0 aktif temas kaydedildi (ham paket: {seen_total})."
                    );
                    println!("Touchpad'in açık olduğundan ve parmağınızın yüzeye değdiğinden emin olun.");
                    print!("Bu kenarı tekrar kaydetmek için ENTER'a basın (atlamak için 's'): ");
                    let _ = io::stdout().flush();
                    if read_line_trimmed().eq_ignore_ascii_case("s") {
                        break;
                    }
                    continue;
                }
                let low_pct = (sum.low_conf_samples as f32 / sum.active_samples as f32) * 100.0;
                println!(
                    "  Tamamlandı: {} paket, {} aktif temas | X: {}..{} | Y: {}..{} | low-confidence: {:.1}%{}",
                    sum.packet_count,
                    sum.active_samples,
                    sum.x_min,
                    sum.x_max,
                    sum.y_min,
                    sum.y_max,
                    low_pct,
                    sum.device_id
                        .map(|d| format!(" | cihaz: {d}"))
                        .unwrap_or_default()
                );
                break;
            }
        }
    }

    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    let _ = thread.join();

    println!("\nTüm 4 kenar kaydı tamamlandı! Analiz için:");
    println!(
        "  .\\target\\release\\touchpad-probe.exe analyze --dir {} --out config/default_calibration.json",
        out_dir.display()
    );
    Ok(())
}

fn read_edge_jsonl(path: &Path) -> Result<(Option<PtpDescriptorMeta>, Vec<ProbeSample>), String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let reader = BufReader::new(file);
    let mut meta: Option<PtpDescriptorMeta> = None;
    let mut samples = Vec::new();

    for (idx, line) in reader.lines().enumerate() {
        let line = line.map_err(|e| format!("read error {}:{}: {e}", path.display(), idx + 1))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let rec: JsonlRecord = serde_json::from_str(trimmed)
            .map_err(|e| format!("parse error {}:{}: {e}", path.display(), idx + 1))?;
        match rec {
            JsonlRecord::Header { meta: m } => {
                if meta.is_none() {
                    meta = Some(m);
                }
            }
            JsonlRecord::Sample { sample } => samples.push(sample),
        }
    }

    Ok((meta, samples))
}

fn print_edge_row(name: &str, edge: &EdgeCalibration) {
    println!(
        "  {:<8} | band: [{:.3}, {:.3}] | bezel: [{:.3}, {:.3}] | low_conf: {:>5.1}% (allow={:<5}) | act={:.3} | step={:.3} | n={}",
        name,
        edge.band_min,
        edge.band_max,
        edge.bezel_min,
        edge.bezel_max,
        edge.low_confidence_ratio * 100.0,
        edge.allow_low_confidence,
        edge.activation_delta,
        edge.step_delta,
        edge.sample_count
    );
}

pub fn run_analyze(dir: &Path, out_file: &Path) -> Result<(), String> {
    let (meta_l, left) = read_edge_jsonl(&dir.join("left_edge.jsonl"))?;
    let (meta_t, top) = read_edge_jsonl(&dir.join("top_edge.jsonl"))?;
    let (meta_r, right) = read_edge_jsonl(&dir.join("right_edge.jsonl"))?;
    let (meta_b, bottom) = read_edge_jsonl(&dir.join("bottom_edge.jsonl"))?;

    let meta = meta_l
        .or(meta_t)
        .or(meta_r)
        .or(meta_b)
        .ok_or_else(|| "no header metadata found in calibration JSONL files".to_string())?;

    let caps: PtpDeviceCaps = meta.caps;
    let spec: CalibrationSpec =
        analyze_four_edge_logs(caps, &meta.device_id, &left, &top, &right, &bottom)
            .map_err(|e| format!("calibration analysis failed: {e}"))?;

    if let Some(parent) = out_file.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
    }
    let json = serde_json::to_string_pretty(&spec)
        .map_err(|e| format!("failed to serialize calibration: {e}"))?;
    fs::write(out_file, json)
        .map_err(|e| format!("failed to write {}: {e}", out_file.display()))?;

    println!("=== Kalibrasyon Özeti ({}) ===", spec.device_id);
    println!(
        "Logical bounds: X [{}..{}], Y [{}..{}]",
        spec.caps.x_min, spec.caps.x_max, spec.caps.y_min, spec.caps.y_max
    );
    print_edge_row("left", &spec.left);
    print_edge_row("top", &spec.top);
    print_edge_row("right", &spec.right);
    print_edge_row("bottom", &spec.bottom);
    println!("Kaydedildi: {}", out_file.display());

    Ok(())
}

fn parse_flag_value(args: &[String], flag: &str) -> Option<PathBuf> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| PathBuf::from(&w[1]))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("record");

    let result = match cmd {
        "record" => {
            let dir = parse_flag_value(&args[1..], "--out-dir")
                .unwrap_or_else(|| PathBuf::from("logs/calibration"));
            run_record(&dir)
        }
        "analyze" => {
            let dir = parse_flag_value(&args[1..], "--dir")
                .unwrap_or_else(|| PathBuf::from("logs/calibration"));
            let out = parse_flag_value(&args[1..], "--out")
                .unwrap_or_else(|| PathBuf::from("config/default_calibration.json"));
            run_analyze(&dir, &out)
        }
        "--help" | "-h" | "help" => {
            println!("Kullanım:");
            println!("  touchpad-probe record [--out-dir logs/calibration]");
            println!("  touchpad-probe analyze --dir logs/calibration --out config/default_calibration.json");
            Ok(())
        }
        other => Err(format!("unknown command: {other}")),
    };

    if let Err(err) = result {
        eprintln!("Hata: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_edge_file(path: &Path, meta: &PtpDescriptorMeta, samples: &[ProbeSample]) {
        let mut f = File::create(path).unwrap();
        let header = serde_json::json!({
            "type": "header",
            "meta": meta,
        });
        writeln!(f, "{header}").unwrap();
        for s in samples {
            let mut val = serde_json::to_value(s).unwrap();
            val.as_object_mut()
                .unwrap()
                .insert("type".into(), serde_json::Value::String("sample".into()));
            writeln!(f, "{val}").unwrap();
        }
    }

    fn write_synthetic_four_edge_jsonl(dir: &Path) -> Result<(), String> {
        let meta = PtpDescriptorMeta {
            device_id: "HID\\UNIW0001&COL02".into(),
            caps: PtpDeviceCaps {
                x_min: 0,
                x_max: 1200,
                y_min: 0,
                y_max: 800,
            },
            physical_x_min: 0,
            physical_x_max: 1200,
            physical_y_min: 0,
            physical_y_max: 800,
            input_report_byte_length: 30,
            link_collection_count: 6,
            contact_slot_count: 5,
            supports_confidence: true,
            supports_contact_count: true,
        };
        let left = vec![
            ProbeSample::contact(1000, 0, 25, 120, true, false),
            ProbeSample::contact(8000, 0, 60, 420, true, true),
        ];
        let top = vec![
            ProbeSample::contact(1000, 0, 200, 18, true, true),
            ProbeSample::contact(8000, 0, 800, 65, true, true),
        ];
        let right = vec![
            ProbeSample::contact(1000, 0, 1135, 150, true, true),
            ProbeSample::contact(8000, 0, 1180, 500, true, true),
        ];
        let bottom = vec![
            ProbeSample::contact(1000, 0, 220, 740, true, true),
            ProbeSample::contact(8000, 0, 900, 785, true, true),
        ];
        write_edge_file(&dir.join("left_edge.jsonl"), &meta, &left);
        write_edge_file(&dir.join("top_edge.jsonl"), &meta, &top);
        write_edge_file(&dir.join("right_edge.jsonl"), &meta, &right);
        write_edge_file(&dir.join("bottom_edge.jsonl"), &meta, &bottom);
        Ok(())
    }

    #[test]
    fn test_jsonl_session_roundtrip_and_analyze_output() {
        let dir = std::env::temp_dir().join("tp_probe_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        write_synthetic_four_edge_jsonl(&dir).unwrap();

        let out_file = dir.join("calibration.json");
        run_analyze(&dir, &out_file).unwrap();
        let loaded: CalibrationSpec =
            serde_json::from_str(&fs::read_to_string(&out_file).unwrap()).unwrap();
        assert_eq!(loaded.caps.x_max, 1200);
        assert!(loaded.left.band_max > 0.0);
        assert!(loaded.left.allow_low_confidence);
        let _ = fs::remove_dir_all(&dir);
    }
}
