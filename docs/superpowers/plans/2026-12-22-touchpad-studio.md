# Touchpad Studio (Windows) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a low-memory (< 10 MB RAM, 0.0% idle CPU) Windows Precision Touchpad suite consisting of a temporary 4-edge empirical hardware calibration recorder (`touchpad-probe.exe`), a 24/7 native Rust background daemon with context-aware profiles and macOS-style layered HUD (`touchpad-daemon.exe`), and an on-demand WebView2 visual settings panel (`touchpad-studio.exe`) that exits completely when closed.

**Architecture:** A 4-crate Rust workspace separates pure testable domain logic (`touchpad-core`), Phase 0 empirical 4-edge telemetry capture & calibration analysis (`touchpad-probe`), the zero-polling Win32 background engine (`touchpad-daemon`), and the on-demand `tao`+`wry` WebView2 studio (`touchpad-studio`). Phase 0 records real `Sol`, `Üst`, `Sağ`, and `Alt` edge strokes on `HID\UNIW0001&COL02` first so all zone widths, confidence policies, and step deltas come from measured logs rather than guesswork. `touchpad-daemon` runs an event-driven `GetMessageW` loop (`WM_INPUT` + `SetWinEventHook` + `RegNotifyChangeKeyValue`), disables Precision Touchpad at the OS level during games (zero permanent `WH_MOUSE_LL` overhead on external 1000Hz mice), and pins the cursor via short-lived `WH_MOUSE_LL` only during active ~0.5s edge gestures.

**Architecture Diagram:**

```mermaid
graph TD
    subgraph "Phase 0: Empirical Calibration (Temporary)"
        PROBE["touchpad-probe.exe<br/>4-Edge JSONL Recorder & Analyzer"] --> CAL["config/default_calibration.json"]
    end

    subgraph "crates/touchpad-core (Pure Rust Domain)"
        HID["hid_parser.rs<br/>PTP Descriptor & Report Parser"]
        ANALYZE["calibration.rs<br/>Log Analyzer & CalibrationSpec"]
        GEST["gesture.rs<br/>Extensible EdgeSlider / CornerTap Engine"]
        PROF["profile.rs<br/>Game / Media / Desktop Rule Matcher"]
        IPC_TYPES["ipc.rs & config.rs<br/>Shared Schema"]
    end

    subgraph "crates/touchpad-daemon (7/24 Win32 Binary, <10 MB RAM)"
        RAW["raw_input.rs (WM_INPUT 0x0D/0x05 & 0x01/0x02)"] --> HID
        HID --> GEST
        CAL --> GEST
        WINEVT["context.rs (SetWinEventHook + Hotkey)"] --> PROF
        PROF --> GEST
        GEST --> LOCK["lock.rs (OS PTP Game Toggle + Contact-Scoped WH_MOUSE_LL)"]
        GEST --> ACT["actions/ (CoreAudio, WMI Brightness, Uniwill Backlight, SendInput)"]
        ACT --> HUD["hud.rs (Win32 Layered Alpha Capsule)"]
        TRAY["tray_ipc.rs (System Tray + Named Pipe Server)"]
    end

    subgraph "crates/touchpad-studio (On-Demand WebView2 Binary, 0 MB Closed)"
        STUDIO["main.rs (tao + wry) + ui/"] <-->|"\\.\pipe\TouchpadStudioIPC"| TRAY
    end
```

**Tech Stack:** Rust (`rustc 1.100+`, `x86_64-pc-windows-msvc`), `windows = "0.101"` (Win32 Raw Input, HID, WinEventHook, CoreAudio COM, WMI COM, GDI Layered Windows, Named Pipes, Shell Tray), `serde` / `serde_json`, `tao = "0.38"` + `wry = "0.58"` (Edge WebView2, linked **only** in `touchpad-studio`).

**Spec:** [2026-12-22-touchpad-studio-design.md](file:///c:/Users/Mert/Documents/Project+Touchpad/docs/superpowers/specs/2026-12-22-touchpad-studio-design.md)

## Global Constraints

- **Daemon Resource Budget:** `touchpad-daemon.exe` working set `< 10 MB RAM` at idle; `0.0% CPU` when no touch or foreground window transition occurs (blocking `GetMessageW` only — zero polling loops or timers at rest).
- **Zero Persistent UI Footprint:** `touchpad-studio.exe` runs as a separate process launched on demand from the tray and calls `std::process::exit(0)` on window close (`0 MB` resident UI memory when closed). `touchpad-daemon` must not link `wry` or `tao`.
- **No Magic Thresholds Before Hardware Logs:** Default edge band coordinates, `Confidence` bit handling, deadzones, and `step_delta` values MUST NOT be invented; they must be produced by running `touchpad-probe.exe` across 4 separate recordings (`left_edge`, `top_edge`, `right_edge`, `bottom_edge`) on the target touchpad (`HID\UNIW0001&COL02`) at the end of Task 2.
- **User-Mode & Anti-Cheat Safety:** User-mode Win32 APIs only; no kernel drivers, no DLL injection into games, no permanent `WH_MOUSE_LL` during locked gameplay, and zero synthetic mouse `SendInput`.
- **Standard Windows Touchpad Preservation:** Center-area 1-finger pointing and all unmapped 2/3/4-finger Precision Touchpad gestures remain untouched.
- **Hardware Target & Fallbacks:** Primary keyboard backlight support targets Monster Abra A5 V19.1 (`Uniwill` `root\WMI\AcpiTest_MULong` & `HKLM\SOFTWARE\OEM\GamingCenter2\RGBKeyboard` levels `0..4`) behind a `KeyboardBacklightProvider` trait that degrades gracefully (`NoopBacklight`) on unsupported hardware.

## Review Focus

1. **Edge contact with `Confidence == false` (`0`) near physical bezels:** Some Precision Touchpads clear `Confidence` along extreme edges as palm rejection; when an edge's `EdgeCalibration.allow_low_confidence` is `true` (measured from `touchpad-probe` logs), single-finger edge slides with `confidence == false` must be accepted while multi-contact palm dumps remain rejected (*tested in Task 3*).
2. **Diagonal inward finger entry starting near an edge:** If a finger lands inside an edge strip (`x_norm <= left.band_max`) purely to move the cursor toward the center (`inward_delta > along_edge_delta` before activation), edge capture must abort immediately without emitting steps or holding cursor lock (*tested in Task 3*).
3. **2-finger scroll starting near the right/left edge:** When a second finger touches down while a single-finger edge contact is still in pending/candidate state (or within multi-touch window), `GestureEngine` must cancel edge capture and release cursor pinning so standard 2-finger scrolling works cleanly (*tested in Task 3*).
4. **Fullscreen browser video (YouTube `F` key) or fullscreen VLC mistaken for a borderless game:** A fullscreen browser or video player covers 100% of the monitor rect just like a borderless game; `ProfileMatcher` must check the browser/media exemption list first and select `Media` rather than locking the touchpad in `Game` mode (*tested in Task 4*).
5. **Daemon crash or game exit respecting user's prior touchpad state:** If the user already had Precision Touchpad disabled (`previous_enabled_state == false`) before launching a game, exiting the game must keep it disabled; if the daemon auto-disabled an active touchpad (`previous_enabled_state == true`) and crashed mid-game, startup recovery (`lock_recovery.json`) must re-enable it (*tested in Task 5*).

---

## File Structure Map

```text
Project+Touchpad/
├── Cargo.toml                                  # Workspace root (members: core, probe, daemon, studio)
├── config/
│   └── default_calibration.json                # Generated empirically at end of Task 2 from 4-edge logs
├── crates/
│   ├── touchpad-core/                          # Pure Rust logic & schemas (no WebView, unit-tested)
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── types.rs                        # TouchContact, TouchFrame, PtpDeviceCaps, EdgeId, CornerId
│   │       ├── hid_parser.rs                   # Precision Touchpad HID report extractor
│   │       ├── calibration.rs                  # ProbeSample, CalibrationSpec, 4-edge JSONL log analyzer
│   │       ├── config.rs                       # AppConfig, ProfileRule, ZoneBinding, TriggerKind, ActionKind
│   │       ├── gesture.rs                      # Calibrated GestureEngine state machine
│   │       ├── profile.rs                      # Zero-allocation ProfileMatcher priority engine
│   │       └── ipc.rs                          # Named Pipe IpcRequest / IpcResponse JSON protocol
│   ├── touchpad-probe/                         # TEMPORARY Phase 0 4-Edge Recorder & Analyzer (.exe)
│   │   ├── Cargo.toml
│   │   └── src/
│   │       └── main.rs                         # Guided left/top/right/bottom JSONL recorder + --analyze
│   ├── touchpad-daemon/                        # 7/24 Native Win32 Background Service (.exe)
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── main.rs                         # Single-instance mutex, recovery check, GetMessageW loop
│   │       ├── raw_input.rs                    # WM_INPUT (0x0D/0x05 PTP & 0x01/0x02 external mouse)
│   │       ├── context.rs                      # SetWinEventHook (focus/title/bounds) + RegisterHotKey
│   │       ├── lock.rs                         # OS PTP Game Toggle, RegNotify watcher, contact WH_MOUSE_LL
│   │       ├── hud.rs                          # 32-bit Per-Pixel Alpha Win32 Layered Capsule HUD
│   │       ├── tray_ipc.rs                     # System Tray menu + \\.\pipe\TouchpadStudioIPC server
│   │       └── actions/
│   │           ├── mod.rs                      # ActionExecutor dispatcher
│   │           ├── audio.rs                    # CoreAudio IAudioEndpointVolume
│   │           ├── brightness.rs               # WMI WmiMonitorBrightness / WmiSetBrightness
│   │           ├── backlight.rs                # KeyboardBacklightProvider + UniwillBacklight + Noop
│   │           └── send_input.rs               # Keyboard shortcuts / YouTube seek / Virtual Desktop
│   └── touchpad-studio/                        # On-Demand WebView2 Visual Control Panel (.exe)
│       ├── Cargo.toml
│       └── src/
│           ├── main.rs                         # tao + wry window, pipe client, hard exit(0) on close
│           └── ui/
│               ├── index.html                  # Studio layout (Profile tabs, Interactive Pad Map, Rules)
│               ├── styles.css                  # Clean dark desktop styling
│               └── app.js                      # Live finger canvas, zone sliders, config editor
```

---

### Task 1: Workspace Foundation, PTP HID Report Parser & Log Calibration Analyzer (`touchpad-core`)

**Files:**
- Create: `Cargo.toml`
- Create: `crates/touchpad-core/Cargo.toml`
- Create: `crates/touchpad-core/src/lib.rs`
- Create: `crates/touchpad-core/src/types.rs`
- Create: `crates/touchpad-core/src/hid_parser.rs`
- Create: `crates/touchpad-core/src/calibration.rs`
- Create: `crates/touchpad-probe/Cargo.toml`
- Create: `crates/touchpad-probe/src/main.rs` (minimal stub for workspace compile, completed in Task 2)
- Create: `crates/touchpad-daemon/Cargo.toml`
- Create: `crates/touchpad-daemon/src/main.rs` (minimal stub for workspace compile)
- Create: `crates/touchpad-studio/Cargo.toml`
- Create: `crates/touchpad-studio/src/main.rs` (minimal stub for workspace compile)

**Interfaces:**
- Consumes: Windows `HidP_GetCaps`, `HidP_GetValueCaps`, `HidP_GetButtonCaps`, `HidP_GetUsageValue`, `HidP_GetUsages` (`windows = "0.101"`, features `Win32_Devices_HumanInterfaceDevice`, `Win32_Foundation`).
- Produces in `touchpad_core`:
  - `types::{EdgeId, CornerId, PtpDeviceCaps, TouchContact, TouchFrame}`
  - `hid_parser::normalize_coord(raw: i32, min: i32, max: i32) -> f32`
  - `hid_parser::PtpReportDecoder::from_preparsed_data(preparsed: &[u8]) -> Result<Self, HidError>`
  - `hid_parser::PtpReportDecoder::decode_report(&self, preparsed: &[u8], raw_report: &[u8], timestamp_us: u64) -> Result<TouchFrame, HidError>`
  - `calibration::{ProbeSample, EdgeCalibration, CalibrationSpec}`
  - `calibration::analyze_four_edge_logs(caps: PtpDeviceCaps, device_id: &str, left: &[ProbeSample], top: &[ProbeSample], right: &[ProbeSample], bottom: &[ProbeSample]) -> Result<CalibrationSpec, CalibrationError>`

- [ ] **Step 1: Initialize git repo and Cargo workspace skeleton**

Create root `Cargo.toml` with workspace members `["crates/touchpad-core", "crates/touchpad-probe", "crates/touchpad-daemon", "crates/touchpad-studio"]`, `resolver = "2"`, and `[profile.release]` (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `strip = true` for minimal binary/RAM footprint). Add minimal `fn main() {}` stubs for `probe`, `daemon`, and `studio` so `cargo test -p touchpad-core` builds cleanly.

- [ ] **Step 2: Write failing unit tests for coordinate normalization and 4-edge empirical log analyzer**

In `crates/touchpad-core/src/calibration.rs` and `hid_parser.rs`:
```rust
#[test]
fn test_normalize_coord_clamps_and_scales_logical_bounds() {
    assert!((normalize_coord(0, 0, 1200) - 0.0).abs() < 1e-6);
    assert!((normalize_coord(600, 0, 1200) - 0.5).abs() < 1e-6);
    assert!((normalize_coord(1300, 0, 1200) - 1.0).abs() < 1e-6);
}

#[test]
fn test_analyze_four_edge_logs_derives_distinct_bands_and_confidence_flags() {
    let caps = PtpDeviceCaps { x_min: 0, x_max: 1000, y_min: 0, y_max: 700 };
    // Simulate left edge where hardware drops confidence=false on 35% of bezel samples and X spans 18..74
    let left = vec![
        ProbeSample::contact(1000, 0, 20, 120, true, false),
        ProbeSample::contact(8000, 0, 52, 260, true, true),
        ProbeSample::contact(16000, 0, 74, 410, true, false),
    ];
    let right = vec![
        ProbeSample::contact(1000, 0, 935, 140, true, true),
        ProbeSample::contact(8000, 0, 982, 390, true, true),
    ];
    let top = vec![
        ProbeSample::contact(1000, 0, 220, 15, true, true),
        ProbeSample::contact(8000, 0, 540, 62, true, true),
    ];
    let bottom = vec![
        ProbeSample::contact(1000, 0, 250, 640, true, true),
        ProbeSample::contact(8000, 0, 610, 690, true, true),
    ];

    let spec = analyze_four_edge_logs(caps, "HID\\UNIW0001&COL02", &left, &top, &right, &bottom).unwrap();
    assert!(spec.left.allow_low_confidence, "left edge had >10% low-confidence valid stroke packets");
    assert!(!spec.right.allow_low_confidence);
    assert!(spec.left.band_max >= 0.074 && spec.left.band_max < 0.15);
    assert!(spec.right.band_min <= 0.935 && spec.right.band_min > 0.85);
    assert!(spec.top.band_max >= 0.088 && spec.top.band_max < 0.18);
    assert!(spec.bottom.band_min <= 0.914 && spec.bottom.band_min > 0.82);
}
```

- [ ] **Step 3: Run tests to verify failure**

Run: `cargo test -p touchpad-core`
Expected: FAIL (types and functions not implemented).

- [ ] **Step 4: Implement `types.rs`, `hid_parser.rs`, and `calibration.rs`**

- `types.rs`: Define serializable `EdgeId`, `CornerId`, `PtpDeviceCaps`, `TouchContact`, `TouchFrame`.
- `hid_parser.rs`: Query `HidP_GetCaps`, `HidP_GetValueCaps`, and `HidP_GetButtonCaps` across HID link collections (`UsagePage = 0x0D`: `0x54` Contact Count, `0x51` Contact Identifier, `0x42` Tip Switch, `0x47` Confidence; `UsagePage = 0x01`: `0x30` X, `0x31` Y). Note: when `ContactCount > report_link_collections` (hybrid mode PTP packets), maintain multi-packet frame assembly or per-report active contact state cleanly.
- `calibration.rs`: Implement `ProbeSample` (JSONL line record) and `analyze_four_edge_logs`, computing the 95th-percentile inward reach + safety margin (`+0.015`) per edge independently, setting `allow_low_confidence = true` if `>= 10%` of tip-active stroke samples on that edge had `confidence == false`, computing median inter-frame jitter for `activation_delta`, and deriving `step_delta` so one full edge sweep yields ~20 discrete steps.

- [ ] **Step 5: Run tests to verify pass**

Run: `cargo test -p touchpad-core`
Expected: PASS (all tests green, zero warnings).

- [ ] **Step 6: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/
git commit -m "feat(core): add PTP HID report decoder and 4-edge calibration log analyzer"
```

---

### Task 2: Phase 0 Temporary 4-Edge Hardware Recorder (`touchpad-probe.exe`) & Mandatory Human Calibration Gate

> [!IMPORTANT]
> Do **not** proceed to Task 3 with placeholder numbers. At the end of Task 2, ask the user to run `touchpad-probe.exe` on their Monster Abra A5 V19.1 touchpad for the 4 edges (`Sol`, `Üst`, `Sağ`, `Alt`), then run `--analyze` on the resulting logs to generate `config/default_calibration.json` from real measured strokes.

**Files:**
- Modify: `crates/touchpad-probe/Cargo.toml`
- Modify: `crates/touchpad-probe/src/main.rs`
- Create (generated from real hardware run): `config/default_calibration.json`

**Interfaces:**
- Consumes: `touchpad_core::{hid_parser::PtpReportDecoder, calibration::{ProbeSample, analyze_four_edge_logs, CalibrationSpec}}`.
- Produces:
  - CLI modes on `touchpad-probe.exe`:
    - `touchpad-probe.exe record` (default when run with no args): interactive console + background hidden Win32 `WM_INPUT` (`0x0D/0x05`) listener that prompts the user in Turkish step-by-step (`Enter` to start/stop each edge):
      1. `1/4 SOL KENAR (Left Edge)` -> writes `logs/calibration/left_edge.jsonl`
      2. `2/4 ÜST KENAR (Top Edge)` -> writes `logs/calibration/top_edge.jsonl`
      3. `3/4 SAĞ KENAR (Right Edge)` -> writes `logs/calibration/right_edge.jsonl`
      4. `4/4 ALT KENAR (Bottom Edge)` -> writes `logs/calibration/bottom_edge.jsonl`
    - `touchpad-probe.exe analyze --dir logs/calibration --out config/default_calibration.json`: reads the 4 JSONL files, prints a human-readable summary table (observed min/max X-Y, bezel deadzone, confidence drop %, derived band bounds per edge), and writes `config/default_calibration.json`.

- [ ] **Step 1: Write failing CLI/JSONL round-trip test in `crates/touchpad-probe/src/main.rs`**

```rust
#[test]
fn test_jsonl_session_roundtrip_and_analyze_output() {
    let dir = std::env::temp_dir().join("tp_probe_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_synthetic_four_edge_jsonl(&dir).unwrap();

    let out_file = dir.join("calibration.json");
    run_analyze(&dir, &out_file).unwrap();
    let loaded: touchpad_core::calibration::CalibrationSpec =
        serde_json::from_str(&std::fs::read_to_string(&out_file).unwrap()).unwrap();
    assert_eq!(loaded.caps.x_max, 1200);
    assert!(loaded.left.band_max > 0.0);
}
```

- [ ] **Step 2: Run test to verify failure**

Run: `cargo test -p touchpad-probe`
Expected: FAIL (`run_analyze` not defined).

- [ ] **Step 3: Implement `touchpad-probe` Win32 `WM_INPUT` 4-edge recorder and `run_analyze`**

In `crates/touchpad-probe/src/main.rs`:
- Register hidden message-only window (`HWND_MESSAGE`) with `RegisterRawInputDevices` (`usUsagePage = 0x0D`, `usUsage = 0x05`, `dwFlags = RIDEV_INPUTSINK`).
- Query device name (`GetRawInputDeviceInfoW(RIDI_DEVICENAME)`) and preparsed data (`RIDI_PREPARSEDDATA`), log header record + live packet counter in console while recording each edge, and record `QueryPerformanceCounter` microsecond timestamps + `GetCursorPos` alongside every decoded `TouchContact`.
- Add `logs/` to `.gitignore` so raw telemetry stays local while `config/default_calibration.json` is tracked.

- [ ] **Step 4: Build and verify `touchpad-probe.exe`**

Run: `cargo test -p touchpad-probe; cargo build --release -p touchpad-probe`
Expected: PASS and produces `target/release/touchpad-probe.exe`.

- [ ] **Step 5: MANDATORY HUMAN CALIBRATION CHECKPOINT — Record all 4 edges with the user**

Ask the user to run `.\target\release\touchpad-probe.exe` (making sure Precision Touchpad is toggled ON during recording), perform natural strokes along **Sol Edge**, **Üst Edge**, **Sağ Edge**, and **Alt Edge** separately, then execute:
`.\target\release\touchpad-probe.exe analyze --dir logs/calibration --out config/default_calibration.json`
Inspect the 4 JSONL summaries and verify `config/default_calibration.json` accurately reflects `HID\UNIW0001&COL02` before committing.

- [ ] **Step 6: Commit `touchpad-probe` and empirically generated `config/default_calibration.json`**

```powershell
git add .gitignore crates/touchpad-probe/ config/default_calibration.json
git commit -m "feat(probe): add 4-edge hardware recorder and empirical UNIW0001 calibration"
```

---

### Task 3: Calibrated Extensible Gesture & Zone State Machine (`touchpad-core::gesture`)

**Files:**
- Create: `crates/touchpad-core/src/config.rs`
- Create: `crates/touchpad-core/src/gesture.rs`
- Modify: `crates/touchpad-core/src/lib.rs`

**Interfaces:**
- Consumes: `CalibrationSpec`, `TouchFrame`, `EdgeId`, `CornerId`.
- Produces:
  - `config::{ActionKind, TriggerKind, ZoneBinding, ProfileConfig, AppConfig}` (where `TriggerKind` includes `EdgeSlider`, `CornerTap`, and extensible future variants `HoldAndSlide` and `MultiFingerSwipe`).
  - `gesture::{GestureEngine, GestureOutput}`:
    - `GestureEngine::new(calibration: CalibrationSpec) -> Self`
    - `GestureEngine::update_calibration(&mut self, calibration: CalibrationSpec)`
    - `GestureEngine::reset(&mut self)`
    - `GestureEngine::process_frame(&mut self, frame: &TouchFrame, bindings: &[ZoneBinding]) -> GestureOutput`

- [ ] **Step 1: Write failing unit tests covering edge sliders, corner taps, and Review Focus items #1, #2, #3**

In `crates/touchpad-core/src/gesture.rs`:
```rust
#[test]
fn test_right_edge_vertical_slide_locks_cursor_and_emits_volume_deltas() { /* up -> +1, down -> -1 */ }

#[test]
fn test_edge_slider_respects_per_edge_confidence_policy() {
    // Review Focus #1: left.allow_low_confidence = true accepts 1-finger confidence=false,
    // right.allow_low_confidence = false ignores confidence=false
}

#[test]
fn test_inward_diagonal_motion_aborts_edge_capture() {
    // Review Focus #2: starts at x=0.03, moves immediately to x=0.14 with minimal dy -> lock_cursor=false, 0 actions
}

#[test]
fn test_second_finger_cancels_pending_edge_slider() {
    // Review Focus #3: finger 0 lands on right edge, finger 1 lands 15ms later -> cancels slider, lock_cursor=false
}

#[test]
fn test_top_right_single_corner_tap_emits_mute_toggle_without_firing_on_long_hold() {
    // Quick touch < 220ms with movement < activation_delta emits MuteToggle on release
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test -p touchpad-core gesture`
Expected: FAIL (module not implemented).

- [ ] **Step 3: Implement `config.rs` and `gesture.rs` parameterized strictly by `CalibrationSpec`**

- `config.rs`: Implement `AppConfig::default_with_profiles()` matching Section 5.4 of the spec (`Game`, `Media`, `Desktop` built-in profiles + custom user profiles list, hotkey `Ctrl+Alt+T`).
- `gesture.rs`: Implement single-contact lifecycle states (`Idle` -> `CandidateEdge { contact_id, edge, start_x, start_y, start_us }` -> `ActiveEdge { contact_id, edge, accum_delta }` / `CandidateCornerTap` -> `AbortedPassthrough`).
  - Corner bounding boxes derive from the intersection of adjacent calibrated edge bands (e.g. `TopRight` = `x >= right.band_min && y <= top.band_max`).
  - `lock_cursor` is `true` while in `CandidateEdge` (if bound in active profile) or `ActiveEdge` so initial edge touch does not nudge the pointer; immediately switches to `AbortedPassthrough` (`lock_cursor = false`) if `contact_count >= 2` or inward perpendicular travel exceeds `1.5 * activation_delta` before axial activation.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p touchpad-core`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/touchpad-core/
git commit -m "feat(core): implement calibrated EdgeSlider and CornerTap gesture engine"
```

---

### Task 4: Zero-Latency Context & Profile Matcher (`touchpad-core::profile` & `touchpad-daemon::context`)

**Files:**
- Create: `crates/touchpad-core/src/profile.rs`
- Modify: `crates/touchpad-core/src/lib.rs`
- Create: `crates/touchpad-daemon/src/context.rs`

**Interfaces:**
- Consumes: `AppConfig`, Win32 `SetWinEventHook`, `GetForegroundWindow`, `GetWindowTextW`, `GetWindowRect`, `MonitorFromWindow`, `GetMonitorInfoW`, `QueryFullProcessImageNameW`, `RegisterHotKey`.
- Produces:
  - `touchpad_core::profile::{WindowSnapshot, MatchDecision, evaluate_profile(snapshot: &WindowSnapshot, config: &AppConfig) -> MatchDecision}`
  - `touchpad_daemon::context::ContextHooks::install(notify_hwnd: HWND, hotkey_vk: u32, hotkey_mods: u32) -> Result<Self, WinError>`
  - `touchpad_daemon::context::inspect_foreground_window() -> Option<WindowSnapshot>`

- [ ] **Step 1: Write failing unit tests for profile priority and Review Focus #4 (Fullscreen YouTube vs. Borderless Game)**

In `crates/touchpad-core/src/profile.rs`:
```rust
#[test]
fn test_fullscreen_browser_youtube_matches_media_not_game() {
    // Review Focus #4
    let cfg = AppConfig::default_with_profiles();
    let snap = WindowSnapshot {
        exe_name: "chrome.exe".into(),
        exe_path: "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe".into(),
        title: "Rust Systems Programming - YouTube - Google Chrome".into(),
        covers_monitor: true,
        is_shell: false,
    };
    let decision = evaluate_profile(&snap, &cfg);
    assert_eq!(decision.profile_id, "media");
    assert!(!decision.is_game);
    assert!(!decision.auto_lock_touchpad);
}

#[test]
fn test_borderless_unknown_3d_app_or_steam_path_matches_game_and_autolocks() {
    let cfg = AppConfig::default_with_profiles();
    let snap = WindowSnapshot {
        exe_name: "cs2.exe".into(),
        exe_path: "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Counter-Strike Global Offensive\\game\\bin\\win64\\cs2.exe".into(),
        title: "Counter-Strike 2".into(),
        covers_monitor: true,
        is_shell: false,
    };
    let decision = evaluate_profile(&snap, &cfg);
    assert_eq!(decision.profile_id, "game");
    assert!(decision.is_game);
    assert!(decision.auto_lock_touchpad);
}

#[test]
fn test_explorer_desktop_matches_desktop_profile_even_when_covering_monitor() {
    let cfg = AppConfig::default_with_profiles();
    let snap = WindowSnapshot {
        exe_name: "explorer.exe".into(),
        exe_path: "C:\\Windows\\explorer.exe".into(),
        title: "Program Manager".into(),
        covers_monitor: true,
        is_shell: true,
    };
    let decision = evaluate_profile(&snap, &cfg);
    assert_eq!(decision.profile_id, "desktop");
    assert!(!decision.is_game);
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test -p touchpad-core profile`
Expected: FAIL.

- [ ] **Step 3: Implement `profile.rs` and Win32 event hook wrapper `context.rs`**

- `profile.rs`: Evaluate rules strictly top-down:
  1. Explicit `game_denylist` (never classify as game) vs explicit `game_allowlist` / game install folders (`steamapps\common`, `Epic Games`, `XboxGames`, `Riot Games`) or `covers_monitor && !is_shell && !is_exempt_non_game(exe_name)`.
  2. User `Custom` profiles (`exe_name` + optional case-insensitive `title_contains`).
  3. `Media` profile (native video players `vlc.exe`, `mpv.exe`, `potplayermini64.exe`, `microsoft.media.player.exe`, OR browsers `chrome.exe`, `msedge.exe`, `brave.exe`, `firefox.exe`, `opera.exe` matching configured media title keywords `YouTube`, `Netflix`, `Twitch`, `Prime Video`, `Disney+`).
  4. `Desktop` fallback.
- `context.rs`: Install `SetWinEventHook` with `WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS` for `EVENT_SYSTEM_FOREGROUND`, `EVENT_OBJECT_NAMECHANGE` (filtered to `hwnd == GetForegroundWindow()` and `idObject == OBJID_WINDOW`), and `EVENT_OBJECT_LOCATIONCHANGE`, posting custom `WM_APP_CONTEXT_CHANGED` to `notify_hwnd`. Register `Ctrl+Alt+T` via `RegisterHotKey`.

- [ ] **Step 4: Run tests and check daemon compilation**

Run: `cargo test -p touchpad-core; cargo check -p touchpad-daemon`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/touchpad-core/ crates/touchpad-daemon/
git commit -m "feat(context): add zero-polling WinEvent context hooks and profile priority matcher"
```

---

### Task 5: OS-Level Game Touchpad Lock, Crash Recovery Guard & Dynamic Cursor Pin (`touchpad-daemon::lock`)

**Files:**
- Create: `crates/touchpad-daemon/src/lock.rs`
- Create: `crates/touchpad-daemon/src/raw_input.rs`

**Interfaces:**
- Consumes: `MatchDecision`, `GestureOutput`, Win32 `HKCU\Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad\Status` (`Enabled` DWORD), `RegNotifyChangeKeyValue`, `SendInput` (`Win+Ctrl+F24` OS PTP toggle), `SetWindowsHookExW(WH_MOUSE_LL)` / `UnhookWindowsHookEx`, `WM_INPUT` (`0x01/0x02` `RAWINPUTHEADER.hDevice`).
- Produces:
  - `lock::LockPolicyEngine` (pure state transitions + JSON persistence for `lock_recovery.json`)
  - `lock::TouchpadLockController`:
    - `recover_on_startup(&mut self)`
    - `apply_profile_transition(&mut self, is_game: bool, auto_lock: bool)`
    - `toggle_manual_in_game(&mut self) -> bool`
    - `on_os_status_registry_changed(&mut self)`
    - `set_edge_cursor_pin(&mut self, active: bool)`
    - `on_external_mouse_activity(&mut self)` (immediately releases active edge cursor pin)
    - `restore_on_shutdown(&mut self)`

- [ ] **Step 1: Write failing unit tests for Game Lock state machine and Review Focus #5 (prior state preservation & crash recovery)**

In `crates/touchpad-daemon/src/lock.rs`:
```rust
#[test]
fn test_game_exit_preserves_prior_user_disabled_touchpad() {
    // Review Focus #5a: user already had touchpad OFF (os_enabled = false) before launching game
    let mut engine = LockPolicyEngine::new_in_memory(false);
    let cmd = engine.on_enter_game(true);
    assert_eq!(cmd, OsToggleAction::None); // already off
    let exit_cmd = engine.on_exit_game();
    assert_eq!(exit_cmd, OsToggleAction::None); // must NOT force touchpad ON!
}

#[test]
fn test_recovery_restores_prior_enabled_state_after_unclean_shutdown() {
    // Review Focus #5b: touchpad was ON (true), game auto-disabled it, daemon crashed, restarted with os_enabled=false
    let dir = std::env::temp_dir().join("tp_lock_recovery_test");
    let _ = std::fs::create_dir_all(&dir);
    let recovery_file = dir.join("lock_recovery.json");

    {
        let mut engine = LockPolicyEngine::with_recovery_file(true, recovery_file.clone());
        assert_eq!(engine.on_enter_game(true), OsToggleAction::SetEnabled(false));
        // Simulate crash (drop without calling on_exit_game)
    }

    let mut restarted = LockPolicyEngine::with_recovery_file(false, recovery_file);
    assert_eq!(restarted.recover_if_needed(), OsToggleAction::SetEnabled(true));
}

#[test]
fn test_manual_unlock_during_game_enters_restricted_unlocked_game_state_and_resets_on_exit() {
    let mut engine = LockPolicyEngine::new_in_memory(true);
    assert_eq!(engine.on_enter_game(true), OsToggleAction::SetEnabled(false));
    assert_eq!(engine.on_manual_toggle_in_game(), OsToggleAction::SetEnabled(true));
    assert!(engine.is_in_game_restricted_open());
    assert_eq!(engine.on_exit_game(), OsToggleAction::None); // already back to true
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test -p touchpad-daemon lock`
Expected: FAIL.

- [ ] **Step 3: Implement `lock.rs` and `raw_input.rs`**

- `lock.rs`:
  - Read current `Enabled` DWORD from `HKCU\Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad\Status`. To change OS state when `current != desired`, synthesize `Win+Ctrl+F24` key press/release (`VK_LWIN + VK_LCONTROL + VK_F24`), which toggles Windows 10/11 Precision Touchpad natively in user-mode with zero admin requirement and zero `WH_MOUSE_LL` hook overhead.
  - Register `RegNotifyChangeKeyValue` (async `HANDLE` event signaled via `MsgWaitForMultipleObjectsEx` in main loop — 0% CPU) so pressing the laptop's physical `Fn` touchpad key updates `LockPolicyEngine` instantaneously.
  - Dynamic `WH_MOUSE_LL` cursor pin: call `SetWindowsHookExW(WH_MOUSE_LL, ...)` **only** when `set_edge_cursor_pin(true)` transitions from `false -> true` (swallowing `WM_MOUSEMOVE`, `WM_LBUTTONDOWN`, `WM_LBUTTONUP`, `WM_RBUTTONDOWN`, `WM_RBUTTONUP`), and call `UnhookWindowsHookEx` immediately when finger lifts (`set_edge_cursor_pin(false)`) OR the instant `on_external_mouse_activity()` fires.
- `raw_input.rs`: Register `WM_INPUT` for both `0x0D/0x05` (Touchpad) and `0x01/0x02` (Mouse); when `0x01/0x02` arrives with `header.hDevice != HANDLE(0)` while edge pin is active, trigger `on_external_mouse_activity()`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p touchpad-daemon`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/touchpad-daemon/
git commit -m "feat(daemon): implement OS-level game touchpad lock, recovery guard, and dynamic cursor pin"
```

---

### Task 6: Hardware & Media Action Adapters (`touchpad-daemon::actions`)

**Files:**
- Create: `crates/touchpad-daemon/src/actions/mod.rs`
- Create: `crates/touchpad-daemon/src/actions/audio.rs`
- Create: `crates/touchpad-daemon/src/actions/brightness.rs`
- Create: `crates/touchpad-daemon/src/actions/backlight.rs`
- Create: `crates/touchpad-daemon/src/actions/send_input.rs`

**Interfaces:**
- Consumes: `ActionKind`, COM `IMMDeviceEnumerator` / `IAudioEndpointVolume`, WMI `IWbemLocator` / `IWbemServices` (`root\WMI`: `WmiMonitorBrightness`, `WmiMonitorBrightnessMethods`, `AcpiTest_MULong`), Registry `HKLM\SOFTWARE\OEM\GamingCenter2\RGBKeyboard`, Win32 `SendInput`.
- Produces:
  - `actions::HudFeedback { kind: HudIcon, percent: Option<u8>, label: &'static str }`
  - `actions::ActionDispatcher::new() -> Self`
  - `actions::ActionDispatcher::execute(&mut self, action: &ActionKind) -> Option<HudFeedback>`
  - `actions::backlight::KeyboardBacklightProvider` trait (`fn step(&mut self, delta: i8) -> Option<u8>; fn is_available(&self) -> bool;`)

- [ ] **Step 1: Write failing unit tests for bounded percentage/level stepping and graceful backlight fallback**

In `crates/touchpad-daemon/src/actions/backlight.rs` and `mod.rs`:
```rust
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
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test -p touchpad-daemon actions`
Expected: FAIL.

- [ ] **Step 3: Implement `audio.rs`, `brightness.rs`, `backlight.rs`, `send_input.rs`, and `mod.rs`**

- `audio.rs`: Cache `IAudioEndpointVolume` (re-acquiring on `AUDCLNT_E_DEVICE_INVALIDATED` if user switches headphones/speakers); step scalar volume by `0.02 * delta` clamped `[0.0, 1.0]` with `GUID::zeroed()`, or toggle `SetMute`.
- `brightness.rs`: Connect once to `root\WMI`, query `CurrentBrightness` from `WmiMonitorBrightness`, invoke `WmiSetBrightness(Timeout=1, Brightness=clamped)` in 5% increments.
- `backlight.rs`: Probe `root\WMI` `AcpiTest_MULong` + read `ACLight` (`0..=4`) from `HKLM\SOFTWARE\OEM\GamingCenter2\RGBKeyboard` on startup. Read-verify via `GetSetULong` before enabling writes; if WMI returns `WBEM_E_ACCESS_DENIED` (non-elevated run) or class is absent, log a clear status flag (`BacklightStatus::RequiresElevation` / `Unsupported`) for the Studio UI and fall back cleanly to `NoopBacklight`.
- `send_input.rs`: Dispatch `VK_LEFT` / `VK_RIGHT` (or `J` / `L` chord) for `VideoSeekDelta`, `Ctrl+Win+VK_LEFT/VK_RIGHT` for `VirtualDesktopDelta`, and arbitrary `KeyChord`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p touchpad-daemon`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/touchpad-daemon/src/actions/
git commit -m "feat(actions): add CoreAudio, WMI brightness, Uniwill keyboard backlight, and SendInput adapters"
```

---

### Task 7: Native Layered Mini-HUD, System Tray, Named Pipe IPC & Complete Daemon Loop (`touchpad-daemon`)

**Files:**
- Create: `crates/touchpad-core/src/ipc.rs`
- Modify: `crates/touchpad-core/src/lib.rs`
- Create: `crates/touchpad-daemon/src/hud.rs`
- Create: `crates/touchpad-daemon/src/tray_ipc.rs`
- Modify: `crates/touchpad-daemon/src/main.rs`

**Interfaces:**
- Consumes: `GestureEngine`, `LockPolicyEngine`, `ActionDispatcher`, `ContextHooks`, `PtpReportDecoder`.
- Produces:
  - `touchpad_core::ipc::{PIPE_NAME, IpcRequest, IpcResponse}` (`PIPE_NAME = r"\\.\pipe\TouchpadStudioIPC"`).
  - Complete `touchpad-daemon.exe` binary running in system tray with native translucent HUD and `< 10 MB` Working Set RAM.

- [ ] **Step 1: Write failing unit tests for newline-delimited JSON IPC framing in `touchpad-core/src/ipc.rs`**

```rust
#[test]
fn test_ipc_request_and_live_frame_response_roundtrip() {
    let req = IpcRequest::SetLivePreview(true);
    let line = req.to_json_line().unwrap();
    assert!(line.ends_with('\n'));
    let decoded = IpcRequest::from_json_line(&line).unwrap();
    assert_eq!(decoded, req);
}
```

- [ ] **Step 2: Run test to verify failure**

Run: `cargo test -p touchpad-core ipc`
Expected: FAIL.

- [ ] **Step 3: Implement `ipc.rs`, `hud.rs`, `tray_ipc.rs`, and wire `touchpad-daemon/src/main.rs`**

- `hud.rs`: Create popup window (`220x52` logical px, DPI-scaled via `GetDpiForSystem`, positioned bottom-center 88px above work-area bottom) with `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`. Render rounded translucent dark capsule (`ARGB(215, 22, 22, 26)`), icon glyph, label, and smooth accent fill bar into a 32-bit premultiplied BGRA DIB section and blit via `UpdateLayeredWindow`. Set a single `SetTimer(hwnd, TIMER_HUD_HIDE, 1200, None)` **only while visible**, killing the timer immediately on hide (`KillTimer`) so 0 timers run at idle. Suppress continuous bar HUD when `active_decision.is_game && foreground_covers_monitor`.
- `tray_ipc.rs`:
  - `Shell_NotifyIconW` tray icon with context menu: Active Profile status item, `Touchpad Kilitle / Aç`, `Kontrol Panelini Aç` (spawns `touchpad-studio.exe` beside daemon binary if not already open), `Windows Başlangıcında Çalıştır` (creates/removes logon Scheduled Task / Startup entry), and `Çıkış`.
  - Overlapped/dedicated lightweight listener thread on `\\.\pipe\TouchpadStudioIPC` forwarding `IpcRequest` messages to the Win32 loop via `PostMessageW(WM_APP_IPC)` and streaming `IpcResponse::LiveFrame` **only** while a Studio client is connected with `live_preview == true`.
- `main.rs`: Enforce single instance via named mutex `Local\TouchpadStudioDaemonMutex`, load `%APPDATA%\TouchpadStudio\config.json` (creating defaults if missing) and `default_calibration.json`, run `recover_on_startup()`, enter blocking `MsgWaitForMultipleObjectsEx` + `GetMessageW` loop, and call `restore_on_shutdown()` on `WM_CLOSE` / `Ctrl+C`.

- [ ] **Step 4: Build release daemon and verify memory & idle CPU budget**

Run:
```powershell
cargo test --workspace
cargo build --release -p touchpad-daemon
```
Launch `target/release/touchpad-daemon.exe` briefly, measure `WorkingSet64` and CPU via `Get-Process touchpad-daemon | Select-Object WorkingSet64, CPU`, then exit cleanly via tray/stop.
Expected: All tests PASS; `WorkingSet64 < 10485760` (< 10 MB) and `0.0%` CPU delta over 5 seconds idle.

- [ ] **Step 5: Commit**

```powershell
git add crates/touchpad-core/ crates/touchpad-daemon/
git commit -m "feat(daemon): complete native layered HUD, system tray, Named Pipe IPC, and event loop"
```

---

### Task 8: On-Demand WebView2 Visual Control Panel (`touchpad-studio.exe`)

**Files:**
- Modify: `crates/touchpad-studio/Cargo.toml`
- Modify: `crates/touchpad-studio/src/main.rs`
- Create: `crates/touchpad-studio/src/ui/index.html`
- Create: `crates/touchpad-studio/src/ui/styles.css`
- Create: `crates/touchpad-studio/src/ui/app.js`

**Interfaces:**
- Consumes: `touchpad_core::ipc::{PIPE_NAME, IpcRequest, IpcResponse}`, `tao = "0.38"`, `wry = "0.58"`.
- Produces: `touchpad-studio.exe` — visual profile & touchpad zone editor with live finger contact visualization that terminates completely (`0 MB` residual RAM) when closed.

- [ ] **Step 1: Write failing unit test for Studio IPC bridge command dispatch**

In `crates/touchpad-studio/src/main.rs`:
```rust
#[test]
fn test_parse_ui_command_payload_validates_save_config_and_toggle() {
    let cmd = parse_frontend_message(r#"{"cmd":"toggle_lock"}"#).unwrap();
    assert_eq!(cmd, IpcRequest::ToggleTouchpadLock);
}
```

- [ ] **Step 2: Run test to verify failure**

Run: `cargo test -p touchpad-studio`
Expected: FAIL.

- [ ] **Step 3: Implement `touchpad-studio` (`tao` + `wry`) and embedded visual UI (`index.html`, `styles.css`, `app.js`)**

- `main.rs`:
  - Enforce single Studio window via `Local\TouchpadStudioUiMutex` (if already running, bring existing window `"Touchpad Studio"` to foreground via `FindWindowW` + `SetForegroundWindow` and exit).
  - Connect to `\\.\pipe\TouchpadStudioIPC`, send `IpcRequest::GetState` and `IpcRequest::SetLivePreview(true)`.
  - Build `960x640` dark-titlebar `tao` window and `wry::WebViewBuilder` loading embedded HTML (`include_str!("ui/index.html")`) with `with_ipc_handler` forwarding UI JSON actions to the Named Pipe and pushing `LiveFrame` / `State` updates back via `webview.evaluate_script(...)`.
  - On `WindowEvent::CloseRequested`, send `IpcRequest::SetLivePreview(false)`, drop the WebView, and call `std::process::exit(0)` so no background WebView2 host remains alive.
- `ui/` (`index.html`, `styles.css`, `app.js`):
  - **Left Sidebar:** Profiles list (`Masaüstü`, `Medya / YouTube`, `Oyun`, plus `+ Özel Profil Ekle`), live active-profile badge, and quick `Touchpad Kilit` status indicator.
  - **Center Interactive Touchpad Canvas:** Visual proportions of the touchpad showing calibrated `Sol`, `Üst`, `Sağ`, `Alt` edge strips and 4 corners; clicking any zone opens its action dropdown (`Ses`, `Mute`, `Ekran Parlaklığı`, `Klavye Işığı`, `Video İleri/Geri Sar (Ok Tuşları / J-L)`, `Sanal Masaüstü Geçişi`, `Özel Kısayol`, `Kapalı`) + band width & step sensitivity sliders; renders **real-time glowing finger dots** from `LiveFrame` packets so the user sees exact finger placement against zone borders.
  - **Bottom / Rule Drawer:** Profile matching rules (media browser keywords, game auto-detect toggle, game allowlist/denylist `.exe` manager, in-game unlock shortcut editor, and hardware capability status badge for Audio / Brightness / Monster Backlight).

- [ ] **Step 4: Build full workspace, verify IPC hot-reload and 0 MB post-close teardown**

Run:
```powershell
cargo test --workspace
cargo build --release --workspace
```
Verify:
1. Start `target/release/touchpad-daemon.exe`.
2. Open `target/release/touchpad-studio.exe`, verify live finger preview & saving a zone update updates daemon state immediately.
3. Close the Studio window and verify `(Get-Process touchpad-studio -ErrorAction SilentlyContinue) -eq $null` while `touchpad-daemon` remains `< 10 MB RAM`.

- [ ] **Step 5: Commit**

```powershell
git add crates/touchpad-studio/
git commit -m "feat(studio): add on-demand WebView2 visual zone studio with live touch preview"
```

---

### Task 9: End-to-End Hardware Verification & Temporary `touchpad-probe` Cleanup

**Files:**
- Modify: `Cargo.toml`
- Delete: `crates/touchpad-probe/` (after user confirms calibrated edge behavior in `touchpad-daemon`)

**Interfaces:**
- Consumes: Verified `config/default_calibration.json`, `touchpad-daemon.exe`, `touchpad-studio.exe`.
- Produces: Final production workspace containing only `touchpad-core`, `touchpad-daemon`, and `touchpad-studio`.

- [ ] **Step 1: Verify end-to-end checklist with user on Monster Abra A5 V19.1**

Confirm on live hardware:
1. `Masaüstü` profile: Right edge = Volume + HUD, Top-Right tap = Mute, Left edge = Brightness + HUD, Top edge = Keyboard Backlight, Center = normal 1/2/3/4-finger Windows Precision Touchpad gestures.
2. `Medya` profile: Opening a YouTube video in browser switches profile in `< 1 ms`; Bottom edge seeks video forward/backward; fullscreen YouTube stays in `Media` profile.
3. `Oyun` profile: Fullscreen/borderless game auto-disables Precision Touchpad (`0` hooks on external Razer mouse); `Ctrl+Alt+T` or `Fn` touchpad key unlocks into restricted Game profile (bottom/left/top edges disabled); `Alt+Tab` out restores prior touchpad state.

- [ ] **Step 2: Remove temporary `touchpad-probe` crate and stale binary**

Remove `"crates/touchpad-probe"` from workspace `members` in `Cargo.toml`, delete `crates/touchpad-probe/` and `target/release/touchpad-probe.exe`, while keeping `touchpad_core::calibration::CalibrationSpec` and `config/default_calibration.json`.

- [ ] **Step 3: Run full workspace test & release build**

Run:
```powershell
cargo test --workspace
cargo build --release --workspace
```
Expected: PASS; only `touchpad-daemon.exe` and `touchpad-studio.exe` remain as workspace binaries.

- [ ] **Step 4: Commit**

```powershell
git add -A
git commit -m "chore: remove temporary touchpad-probe after hardware calibration verification"
```

