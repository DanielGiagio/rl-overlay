# rl-overlay — Agent Rules

## Workspace Architecture
- `crates/rl-core`: Shared types, playlist classification, events. Zero Win32, UI, or network deps.
- `crates/rl-win32`: Win32 HWND tracking (`SetWinEventHook`), `F2` `RegisterHotKey`, click-through toggling.
- `crates/rl-stats`: Localhost TCP client for Rocket League Stats API + `TAStatsAPI.ini` configurator.
- `crates/rl-psynet`: Epic Device Auth (`rlru::auth`), self-healing PsyNet client (`Launch.log` build discovery), atomic `.replay` writer.
- `crates/deenohs-overlay`: `eframe 0.37` / `egui` overlay shell, `OverlayWidget` trait, Tokio runtime bridge.

## Non-Negotiable Invariants
1. **EAC Safety:** NEVER inject DLLs, hook DirectX, call `OpenProcess` on `RocketLeague.exe`, read game memory, or use synthetic input (`SendInput`).
2. **Win32 Transparency:** NEVER toggle click-through via `egui::ViewportCommand::MousePassthrough` (strips `WS_EX_LAYERED` and turns the window white). Always use `rl_win32::set_click_through`. Keep the 1px height subtraction to prevent DWM fullscreen promotion.
3. **0% Idle CPU:** Never run continuous repaint loops or tight `GetWindowRect` polling. Only call `ctx.request_repaint()` when an event arrives or a timed toast expires.
4. **Patch Resilience:** Do not hardcode Rocket League versions without reading `Launch.log` first (`GameBuildInfo::discover`).
5. **eframe 0.37 API:** Use `fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame)`, not the legacy `fn update`.
6. **Keep It Minimal:** Satisfy requirements cleanly without over-engineered abstractions or unnecessary crates.

## Verification Commands
Run these after every code change before reporting completion:
- `cargo check --workspace`
- `cargo test --workspace`
- `cargo clippy --workspace -- -D warnings`