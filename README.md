<div align="center">
  <img src="crates/deenohs-overlay/assets/icon.png" alt="Deenoh's RL Overlay Logo" width="112" height="112" />

  <h1>Deenoh's RL Overlay</h1>

  <p>
    <strong>An EAC-safe, zero-idle-CPU external Rocket League overlay, automatic replay saver, and live session HUD — built natively in Rust.</strong>
  </p>

  <p>
    <img src="https://img.shields.io/badge/Rust-2024%20Edition-orange?logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11-0078D6?logo=windows&logoColor=white" alt="Windows 10/11" />
    <img src="https://img.shields.io/badge/Anti--Cheat-100%25%20EAC--Safe-34D399" alt="EAC-Safe" />
    <img src="https://img.shields.io/badge/UI-eframe%200.37%20%2F%20egui-38BDF8" alt="eframe / egui" />
    <img src="https://img.shields.io/badge/Idle%20CPU-0%25%20Event--Driven-0F172A" alt="0% Idle CPU" />
  </p>

  <p>
    <a href="https://deenohs-rl-overlay.vercel.app"><strong>Live Showcase & Download</strong></a> •
    <a href="#key-features">Features</a> •
    <a href="#how-it-works">How It Works</a> •
    <a href="#backend--systems-engineering">Backend Architecture</a> •
    <a href="#getting-started">Getting Started</a> •
    <a href="#security--eac-safety">Security & EAC Safety</a>
  </p>

  <br />
  <img src="docs/demo.webp" alt="Deenoh's RL Overlay in-game demo" width="100%" />
</div>

---

## Why I Built This

Most Rocket League utility tools rely on DLL injection or memory hooking, which can conflict with Easy Anti-Cheat (EAC) or competitive tournament environments — and heavy Electron/Chromium overlays eat frame pacing on mid-range hardware.

**Deenoh's RL Overlay** replaces automatic replay saving and live session tracking with a **strictly external native Windows binary**:
- **Zero DLL injection, zero DirectX hooks, zero `OpenProcess` / memory reads, zero synthetic input.**
- **0% idle CPU/GPU** — completely event-driven via Win32 OS hooks and localhost TCP streams instead of polling loops.
- **Saves replays in every scenario** — normal match finish, forfeit, early leave, abandon, or `Alt+F4` — including **Private Matches / esports scrims**.

---

## Key Features

| Category | Capabilities |
| :--- | :--- |
| **Auto-Replay Saver** | Automatically fetches server replays from PsyNet for **Competitive, Casual, Tournaments, Private Matches, and LTMs** — even if you forfeit, leave early, or close the game mid-match. |
| **Zero-Interference Sync** | Defaults to **Quiet on Exit** so Rocket League never gets hit with PsyNet's single-session *"Duplicate Login Detected"* popup, with automatic GUID deduplication and pending-match retry. |
| **Esports / Scrim Mode** | Saves extra human-readable `.replay` copies for Private Matches & Custom Tournaments into organized folders: `TAGame\Scrims\<YYYY-MM-DD>[_<tag>]\<HH-MM>_<Arena>_<Score>.replay`. |
| **Live Session W–L & MMR HUD** | Real-time Win–Loss counter (including forfeits & abandons) with a **multi-mode filter** (`Ranked`, `Casual`, `Tournaments`, `Private / Scrims`, `Other Online`) and cumulative PsyNet MMR delta. |
| **Customizable In-Game HUD** | Midnight Slate & Sky Blue theme, team-relative score display (`My Team – Opponent`), 4-corner anchoring, opacity slider, **70%–150% HUD scale slider**, and dynamic zero-overlap pill stacking. |
| **Seamless Desktop & In-Game UX** | Press `F2` (rebindable) in-game without muting Rocket League audio (`WS_EX_NOACTIVATE`), or open the standalone **multi-monitor draggable** controls window from the Windows system tray. |

---

## How It Works

### High-Level External Architecture

Everything runs out-of-process using only documented Windows APIs, Rocket League's built-in `TAStatsAPI` telemetry socket, `Launch.log`, and official Epic EOS + PsyNet endpoints:

```mermaid
flowchart LR
    subgraph RL["Rocket League (Untouched Process)"]
        STATS["TAStatsAPI TCP<br/>127.0.0.1:49123"]
        LOG["TAGame/Logs/Launch*.log<br/>Build & PrimaryId"]
        HWND["Game Window HWND"]
    end

    subgraph APP["Deenoh's RL Overlay (External Native Rust Binary)"]
        WIN32["rl-win32<br/>SetWinEventHook + RegisterHotKey<br/>Tray Icon + Click-Through"]
        PARSER["rl-stats<br/>JsonStreamSplitter<br/>Team & Match Lifecycle"]
        CORE["rl-core<br/>Shared State, Filters<br/>SessionTracker & Settings"]
        PSYNET["rl-psynet<br/>Epic EOS Auth + PsyNet RPC/WSS<br/>Atomic Replay Writer"]
        UI["deenohs-overlay<br/>eframe 0.37 / egui HUD<br/>Event-Driven Repaint"]
    end

    subgraph REMOTE["External Services & Disk"]
        EPIC["Epic EOS OAuth<br/>Device Code Login"]
        PSY["PsyNet RPC + WSS<br/>api.rlpp.psynet.gg"]
        DISK["DemosEpic / Demos<br/>& Scrims Folders"]
    end

    HWND -->|"Out-of-context WinEvents"| WIN32
    STATS -->|"JSON event stream"| PARSER
    LOG -.->|"Read-only metadata"| PSYNET
    LOG -.->|"Read-only PrimaryId"| PARSER

    WIN32 --> UI
    PARSER --> UI
    UI <--> CORE
    UI <--> PSYNET

    PSYNET <-->|"HTTPS Device Auth"| EPIC
    PSYNET <-->|"HMAC-SHA256 + WSS"| PSY
    PSYNET -->|"Atomic .part -> .replay"| DISK
```

### Match Lifecycle & Auto-Replay Pipeline

```mermaid
sequenceDiagram
    participant RL as Rocket League
    participant Stats as rl-stats (TCP)
    participant App as deenohs-overlay (HUD & State)
    participant Worker as rl-psynet (Worker)
    participant PsyNet as PsyNet (HTTPS + WSS)
    participant Disk as DemosEpic / Scrims

    RL->>Stats: MatchCreated + UpdateState (1 Hz)
    Stats->>App: Live playlist, arena, my_team, score
    App->>App: Repaint HUD pill (My Score - Opp Score)

    alt Normal Match End
        RL->>Stats: MatchEnded (WinnerTeamNum)
        Stats->>App: Record live W/L + queue match GUID
    else Forfeit / Abandon / Alt+F4
        RL->>Stats: MatchDestroyed or TCP Disconnect
        Stats->>App: Record live Loss + queue match GUID
    end

    Note over RL,Worker: Rocket League closes (Quiet on Exit default)
    App->>Worker: NotifyGameExited
    Worker->>PsyNet: AuthPlayer/v2 (HMAC-SHA256 + PsyBuildSecret)
    PsyNet-->>Worker: PerConURLv2 (wss://*.psynet.gg) + PsyToken
    Worker->>PsyNet: Matches/GetMatchHistory v1
    PsyNet-->>Worker: Recent matches, MMR skills, HTTPS replay URLs
    Worker->>Disk: Stream download (<=16 MB) + atomic .part -> .replay
    Worker->>App: Update Session MMR, Recent Replays & clear queue
```

---

## Backend & Systems Engineering

### Workspace Crate Map

The project is organized as a modular 5-crate Rust workspace with strict dependency boundaries:

| Crate | Responsibility | Dependencies |
| :--- | :--- | :--- |
| [`crates/rl-core`](crates/rl-core/src/lib.rs) | Shared domain types, playlist classifier, `SessionTracker`, `AutoSaveFilter`, `SessionFilter`, and atomic `settings.json` persistence. | Zero Win32, UI, or network deps |
| [`crates/rl-win32`](crates/rl-win32/src/lib.rs) | Out-of-context `SetWinEventHook` window tracking, global hotkey registration with rollback, native tray icon, `WS_EX_LAYERED` click-through, single-instance mutex, and `ShellExecuteW` launchers. | `windows 0.62`, `rl-core` |
| [`crates/rl-stats`](crates/rl-stats/src/lib.rs) | Localhost TCP client for Rocket League's `TAStatsAPI`, streaming JSON frame splitter, local player team detection, and `TAStatsAPI.ini` auto-configurator. | `tokio`, `serde_json`, `rl-core` |
| [`crates/rl-psynet`](crates/rl-psynet/src/lib.rs) | Epic EOS device-code authentication, self-healing PsyNet HTTPS/WebSocket RPC client, `Launch*.log` build discovery, replay downloader, and atomic `.replay` + Scrim writer. | `reqwest` (rustls), `tokio-tungstenite`, `hmac`, `sha2`, `rlru` |
| [`crates/deenohs-overlay`](crates/deenohs-overlay/src/main.rs) | Native `eframe 0.37` / `egui` overlay shell, modular `OverlayWidget` trait, Midnight Slate theme, standalone tray window mode, and Tokio async bridge. | `eframe`, `egui`, `tokio`, internal crates |

### Key Technical Details

1. **Win32 Transparency Without White Flashes or Audio Cutoff**
   - Toggling click-through via `winit`'s built-in `MousePassthrough` or `WindowLevel` rebuilds `GWL_EXSTYLE` from cached flags (stripping `WS_EX_LAYERED` or re-enabling `WS_EX_TRANSPARENT`). Instead, `rl-win32` directly manipulates `WS_EX_TRANSPARENT` and `WS_EX_NOACTIVATE` while keeping `WS_EX_LAYERED` intact and calling `SetWindowPos(..., SWP_FRAMECHANGED)`.
   - Keeping `WS_EX_NOACTIVATE` active when opening the in-game `F2` menu lets you click, toggle, and drag the menu over Rocket League without stealing foreground focus — preventing Rocket League from muting game audio. Focus is only temporarily promoted while typing in a text box and immediately restored to Rocket League afterward.
   - Subtracting `1px` from the overlay height prevents Windows DWM from promoting the transparent viewport into exclusive fullscreen mode.

2. **0% Idle CPU Event-Driven Architecture**
   - No continuous render loops and no tight `GetWindowRect` polling.
   - Window movement, focus changes, and destruction are driven by `SetWinEventHook(WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)`.
   - `egui::Context::request_repaint()` is called strictly when a Win32, Stats API, or PsyNet event arrives — or on a single timed wake-up when a 5-second toast expires.

3. **Patch-Resilient PsyNet Client**
   - Rocket League patches rotate `GPsyonixBuildID`, `FeatureSet`, and `PsyBuildSecret`. The client scans `TAGame\Logs\Launch*.log` (handling UTF-8, UTF-16LE/BE with or without BOM, and Windows `FOLDERID_Documents` / OneDrive redirection) and computes Rocket League's exact UTF-16LE CRC-32 `BuildID`.
   - Authenticates via `Auth/AuthPlayer/v2` signed with HMAC-SHA256 (`PsySig`), establishes an authenticated `wss://*.psynet.gg` PerCon WebSocket session, and runs `Matches/GetMatchHistory v1`.
   - Includes a local `build_cache.json`, automatic fallback pin validation on `BuildNotFound`, retry backoff when PsyNet hasn't yet published a freshly ended match, and a 10-minute cooldown guard on `LoginBanned`.

4. **Crash-Safe Storage & Stream Framing**
   - Rocket League's `TAStatsAPI` streams concatenated JSON objects (sometimes with double-encoded stringified `"Data"` payloads) over `127.0.0.1:49123`. `JsonStreamSplitter` tracks brace depth and string escaping across arbitrary TCP chunk boundaries with a 2 MB buffer cap.
   - Every `.replay`, `saved_replays.json`, and `settings.json` write uses an atomic `.part` → rename pattern so Rocket League never reads a half-written file.

---

## Security & EAC Safety

- **EAC-Safe by Construction:** Strictly external. Never injects DLLs, hooks graphics APIs, opens handles to `RocketLeague.exe`, reads process memory, or sends synthetic input (`SendInput`).
- **Zero Shell Spawning (`cmd.exe` Free):** Browser login and folder exploration use Win32 `ShellExecuteW` directly — URLs are strictly allowlisted to `https://` on `epicgames.com` / `*.epicgames.com`, rejecting shell/control characters and `@` userinfo spoofing.
- **Transport & Download Validation:** Enforces `wss://*.psynet.gg` before transmitting PsyNet session tokens, enforces `https://` (blocking loopback/userinfo URLs) with a 16 MB streaming cap on replay downloads, and validates remote build-pin fields strictly before caching.
- **Filesystem Safety:** Sanitizes match GUIDs and scrim tags against path traversal and Windows reserved device names (`CON`, `NUL`, `COM1`, etc.), rejects UNC (`\\...`) paths in custom scrim folders, and enforces a per-session Windows single-instance mutex (`Local\DeenohRLOverlaySingleInstance`).

---

## Demo & Visuals

- **Full-Resolution 1080p Looping Video & Interactive Browser Sandbox:** [deenohs-rl-overlay.vercel.app](https://deenohs-rl-overlay.vercel.app) — watch the full-HD looping clip or press `F2` right in the browser to test HUD corner anchoring, opacity/scale sliders, Session W–L mode filtering, and match simulations.
- **Local Dev Simulator:** To preview the native Rust overlay locally without launching Rocket League:
  ```powershell
  cargo run -p deenohs-overlay -- --mock
  ```

---

## Getting Started

### Option 1: Download Pre-Built Release (Windows 10/11)
Download the latest **`Deenohs_Overlay.exe`** from the [Releases](https://github.com/DanielGiagio/rl-overlay/releases) page (or from [deenohs-rl-overlay.vercel.app](https://deenohs-rl-overlay.vercel.app)) and run it — no installer or runtime required.

### Option 2: Build from Source

**Prerequisites:** Windows 10/11, [Rust toolchain](https://rustup.rs/) (MSVC), and Visual Studio C++ Build Tools.

```powershell
git clone https://github.com/DanielGiagio/rl-overlay.git
cd rl-overlay

# Run the full verification suite
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Build optimized standalone executable (no console window)
cargo build --release -p deenohs-overlay
```

The standalone executable is output at `target\release\deenohs-overlay.exe`.

### First-Time Setup (2 Steps)
1. Launch `Deenohs_Overlay.exe` (it lives quietly in your Windows system tray) and click the tray icon — or press **`F2`** inside Rocket League — to open the Controls menu.
2. Follow the **Quick Setup** card on the Dashboard:
   - **Step 1:** Click **Sign in with Epic** (one-time browser device code login; stays signed in across restarts).
   - **Step 2:** Click **Enable Auto-Setup** to write `TAStatsAPI.ini` automatically, then restart Rocket League once.

> **Borderless vs. Fullscreen Note:** External overlays render visually over Rocket League when the game is set to **Borderless Windowed** mode (standard Windows DWM behavior). If you prefer Exclusive Fullscreen, background match detection and automatic PsyNet replay syncing still run 100% normally.

---

## Verification & Quality

All workspace crates are verified against:
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace` (unit tests covering settings persistence, playlist/session filtering, JSON stream framing & team detection, UTF-16LE `Launch.log` parsing, CRC-32 `BuildID`, URL/WebSocket/build-pin validators, atomic replay & scrim writers, and tied-forfeit MMR inference)

---

<div align="center">
  Built with Rust by <a href="https://github.com/DanielGiagio">Daniel Giagio (Deenoh)</a>
</div>
