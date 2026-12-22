# Touchpad Studio — Gemini Instructions

## Session Start (MANDATORY)
- **Before any exploration, planning, or response in a new session, ALWAYS read `docs/CURRENT_STATUS.md` FIRST.**
- Treat `docs/CURRENT_STATUS.md` as the authoritative summary of the current working state, verified features, environment constraints, and next steps.

## Project Conventions & Operational Rules
- **Shell:** Windows PowerShell 5.1 — do not use `&&` or `||`; use `;` and check `$LASTEXITCODE`.
- **Verification:** Run `cargo test --workspace` after Rust changes, and `node --check` on modified files under `extensions/touchpad-studio-media-bridge/` after JS changes.
- **Release Builds on Windows:** Running `target\release\touchpad-daemon.exe` or `target\release\touchpad-studio.exe` locks the executable file. Stop the locked process before running `cargo build --release --workspace` (or build only the unlocked crate), then relaunch the daemon if needed.
- **Browser Extension Reload:** After editing `extensions/touchpad-studio-media-bridge/*`, remind the user to click **Reload** in `brave://extensions` (or `chrome://extensions`) and refresh (`F5`) any already-open video tab.
- **Config Compatibility:** Existing `%APPDATA%\TouchpadStudio\config.json` files must keep deserializing cleanly via `#[serde(default)]` when adding new config/calibration fields.
- **Docs Language:** Keep status/spec docs in Turkish to match existing docs unless requested otherwise.
