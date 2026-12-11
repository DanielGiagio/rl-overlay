#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod theme;
mod widgets;

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rl_core::{
    AppEvent, AppSettings, AuthStatus, AutoSaveFilter, HudCorner, MatchSnapshot, PendingReplay,
    PlaylistCategory, PsynetCommand, PsynetEvent, ReplayDestinations, SaveTriggerReason,
    ScrimSettings, SessionFilter, SessionMatchResult, SessionTracker, StatsEvent, SyncMode,
    SyncedReplayRecord, TargetSpec, TargetState, ToggleHotkey, Win32Event, classify_playlist,
    playlist_label,
};
use rl_psynet::storage::{ReplayFolders, normalize_guid, resolve_scrim_base_dir};
use rl_stats::config::{self, StatsApiConfigStatus};
use rl_win32::TrackerHandle;
use tokio::sync::mpsc::UnboundedSender;
use widgets::{
    BadgeState, OverlayWidget, SessionHudData, SessionHudWidget, StatusBadgeWidget, ToastMessage,
    ToastWidget, WidgetContext,
};

const APP_TITLE: &str = "Deenoh's RL Overlay";
const APP_ICON_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");
const APP_ICON_SIZE: u32 = 64;
const TRAY_MENU_W: f32 = 720.0;
const TRAY_MENU_H: f32 = 510.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuTab {
    Dashboard,
    AutoSave,
    Hud,
    Settings,
    Dev,
}

impl MenuTab {
    fn label(self) -> &'static str {
        match self {
            Self::Dashboard => "Dashboard",
            Self::AutoSave => "Auto-Save",
            Self::Hud => "HUD",
            Self::Settings => "Settings",
            Self::Dev => "Dev Mock",
        }
    }
}

fn main() -> eframe::Result {
    let target = parse_target_arg();
    let is_mock = target == TargetSpec::Mock;
    let _single_instance = if is_mock {
        None
    } else {
        match rl_win32::acquire_single_instance() {
            Some(guard) => Some(guard),
            None => return Ok(()),
        }
    };
    let known_documents = rl_win32::documents_dir();
    let local_utc_offset_secs = rl_win32::local_utc_offset_secs();
    let settings_path = AppSettings::default_path();
    let initial_settings = AppSettings::load_or_default(&settings_path);
    let stats_config = config::inspect_config_with_documents(known_documents.as_deref());
    let stats_port = stats_config
        .as_ref()
        .map(|c| c.port)
        .unwrap_or(config::DEFAULT_PORT);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("failed to build tokio runtime");

    let (init_pos, init_size) = if is_mock {
        ([100.0, 100.0], [1280.0, 720.0])
    } else if let Some((w, h)) = rl_win32::primary_logical_screen_size() {
        ([0.0, 0.0], [w, h])
    } else {
        ([100.0, 100.0], [1280.0, 720.0])
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(init_size)
            .with_position(init_pos)
            .with_icon(egui::IconData {
                rgba: APP_ICON_RGBA.to_vec(),
                width: APP_ICON_SIZE,
                height: APP_ICON_SIZE,
            })
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_mouse_passthrough(true)
            .with_taskbar(false),
        ..Default::default()
    };

    eframe::run_native(
        APP_TITLE,
        options,
        Box::new(move |cc| {
            theme::apply_theme(&cc.egui_ctx);
            let logo_texture = cc.egui_ctx.load_texture(
                "deenoh_app_logo",
                egui::ColorImage::from_rgba_unmultiplied(
                    [APP_ICON_SIZE as usize, APP_ICON_SIZE as usize],
                    APP_ICON_RGBA,
                ),
                egui::TextureOptions::LINEAR,
            );
            let overlay_hwnd = cc
                .window_handle()
                .ok()
                .and_then(|h| match h.as_raw() {
                    RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
                    _ => None,
                })
                .unwrap_or(0);
            rl_win32::init_overlay_window(overlay_hwnd);

            let (tx, rx) = mpsc::channel::<AppEvent>();

            let win32_tx = tx.clone();
            let win32_ctx = cc.egui_ctx.clone();
            let tracker = rl_win32::spawn_tracker(
                target.clone(),
                initial_settings.toggle_hotkey,
                move |event| {
                    let _ = win32_tx.send(AppEvent::Win32(event));
                    win32_ctx.request_repaint();
                },
            );

            if !is_mock {
                let stats_tx = tx.clone();
                let stats_ctx = cc.egui_ctx.clone();
                let stats_docs = known_documents.clone();
                runtime.spawn(rl_stats::run_stats_listener(
                    stats_port,
                    move || rl_psynet::client::discover_primary_player_id(stats_docs.as_deref()),
                    move |event| {
                        let _ = stats_tx.send(AppEvent::Stats(event));
                        stats_ctx.request_repaint();
                    },
                ));
            }

            let (psynet_tx, psynet_rx) = tokio::sync::mpsc::unbounded_channel::<PsynetCommand>();
            let psynet_event_tx = tx.clone();
            let psynet_ctx = cc.egui_ctx.clone();
            runtime.spawn(rl_psynet::worker::run_psynet_worker(
                known_documents.clone(),
                initial_settings.clone(),
                local_utc_offset_secs,
                psynet_rx,
                move |event| {
                    let _ = psynet_event_tx.send(AppEvent::Psynet(event));
                    psynet_ctx.request_repaint();
                },
            ));

            Ok(Box::new(OverlayApp::new(
                target,
                is_mock,
                known_documents,
                settings_path,
                initial_settings,
                logo_texture,
                overlay_hwnd,
                rx,
                tracker,
                psynet_tx,
                stats_config,
                runtime,
            )))
        }),
    )
}

fn parse_target_arg() -> TargetSpec {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mock") {
        TargetSpec::Mock
    } else if args.iter().any(|a| a == "--notepad") {
        TargetSpec::WindowClass("Notepad".into())
    } else {
        TargetSpec::RocketLeague
    }
}

fn open_https_url(url: &str) {
    let _ = rl_win32::open_epic_https_url(url);
}

fn is_safe_local_dir(dir: &Path) -> bool {
    if !dir.is_absolute() {
        return false;
    }
    let raw = dir.to_string_lossy();
    // Reject UNC / device paths (`\\server\share`, `\\?\...`) so opening or creating
    // a custom scrim folder cannot trigger outbound SMB auth or device access.
    !raw.starts_with(r"\\") && !raw.starts_with("//")
}

fn open_folder_in_explorer(dir: &Path) {
    if is_safe_local_dir(dir) {
        let _ = rl_win32::open_directory(dir);
    }
}

fn format_map_name(raw: &str) -> String {
    let stripped = raw
        .strip_suffix("_P")
        .or_else(|| raw.strip_suffix("_p"))
        .unwrap_or(raw);
    if stripped.is_empty() {
        "Unknown Arena".to_string()
    } else {
        stripped.replace('_', " ")
    }
}

#[derive(Debug, Clone)]
struct ActiveMatch {
    guid: String,
    playlist_id: Option<i32>,
    arena: Option<String>,
    /// Raw `(blue, orange)` scores from Rocket League.
    score: (i32, i32),
    /// Local player's team (`Some(0)` = Blue, `Some(1)` = Orange).
    my_team: Option<i32>,
    saw_update_state: bool,
    saw_live_gameplay: bool,
}

impl ActiveMatch {
    fn new(guid: String) -> Self {
        Self {
            guid,
            playlist_id: None,
            arena: None,
            score: (0, 0),
            my_team: None,
            saw_update_state: false,
            saw_live_gameplay: false,
        }
    }

    fn is_replay_playback(&self) -> bool {
        self.saw_update_state && !self.saw_live_gameplay
    }

    /// Returns `(my_team_score, opponent_score)` when the player's team is known.
    fn display_score(&self) -> (i32, i32) {
        if self.my_team == Some(1) {
            (self.score.1, self.score.0)
        } else {
            self.score
        }
    }
}

struct OverlayApp {
    target_spec: TargetSpec,
    is_mock: bool,
    known_documents: Option<PathBuf>,
    settings_path: PathBuf,
    logo_texture: egui::TextureHandle,
    overlay_hwnd: isize,
    rx: Receiver<AppEvent>,
    tracker: TrackerHandle,
    psynet_tx: UnboundedSender<PsynetCommand>,
    _runtime: tokio::runtime::Runtime,

    target_state: Option<TargetState>,
    last_applied_rect: Option<rl_core::TargetRect>,
    interactive: bool,
    opened_from_tray: bool,
    in_tray_window_mode: bool,
    keyboard_focus_active: bool,
    active_tab: MenuTab,
    toggle_hotkey: ToggleHotkey,
    hud_corner: HudCorner,
    hud_opacity_pct: u8,
    hud_scale_pct: u8,
    start_with_windows: bool,
    startup_notice: Option<String>,

    stats_config: Option<StatsApiConfigStatus>,
    config_notice: Option<String>,
    stats_connected: bool,
    save_filter: AutoSaveFilter,
    session_filter: SessionFilter,
    active_match: Option<ActiveMatch>,
    ended_match_guids: HashSet<String>,
    locally_saved_guids: HashSet<String>,
    pending_replays: Vec<PendingReplay>,
    recent_replays: Vec<SyncedReplayRecord>,
    active_toast: Option<ToastMessage>,
    mock_match_counter: u32,

    auth_status: AuthStatus,
    sync_mode: SyncMode,
    destinations: ReplayDestinations,
    scrim: ScrimSettings,
    show_session_hud_at_zero: bool,
    session_tracker: SessionTracker,
    mock_mmr: f64,
    folders: ReplayFolders,
    is_syncing: bool,
    last_sync_status: Option<String>,

    widgets: Vec<Box<dyn OverlayWidget>>,
}

impl OverlayApp {
    #[allow(clippy::too_many_arguments)]
    fn new(
        target_spec: TargetSpec,
        is_mock: bool,
        known_documents: Option<PathBuf>,
        settings_path: PathBuf,
        initial_settings: AppSettings,
        logo_texture: egui::TextureHandle,
        overlay_hwnd: isize,
        rx: Receiver<AppEvent>,
        tracker: TrackerHandle,
        psynet_tx: UnboundedSender<PsynetCommand>,
        stats_config: Option<StatsApiConfigStatus>,
        runtime: tokio::runtime::Runtime,
    ) -> Self {
        let folders = ReplayFolders::discover_with_documents(known_documents.as_deref());
        Self {
            target_spec,
            is_mock,
            known_documents,
            settings_path,
            logo_texture,
            overlay_hwnd,
            rx,
            tracker,
            psynet_tx,
            _runtime: runtime,
            target_state: None,
            last_applied_rect: None,
            interactive: false,
            opened_from_tray: false,
            in_tray_window_mode: false,
            keyboard_focus_active: false,
            active_tab: MenuTab::Dashboard,
            toggle_hotkey: initial_settings.toggle_hotkey,
            hud_corner: initial_settings.hud_corner,
            hud_opacity_pct: initial_settings.hud_opacity_pct.clamp(50, 100),
            hud_scale_pct: initial_settings.hud_scale_pct.clamp(70, 150),
            start_with_windows: rl_win32::is_start_with_windows_enabled(),
            startup_notice: None,
            stats_config,
            config_notice: None,
            stats_connected: is_mock,
            save_filter: initial_settings.save_filter,
            session_filter: initial_settings.session_filter,
            active_match: None,
            ended_match_guids: HashSet::new(),
            locally_saved_guids: HashSet::new(),
            pending_replays: Vec::new(),
            recent_replays: Vec::new(),
            active_toast: None,
            mock_match_counter: 1,
            auth_status: AuthStatus::SignedOut,
            sync_mode: initial_settings.sync_mode,
            destinations: initial_settings.destinations,
            scrim: initial_settings.scrim,
            show_session_hud_at_zero: initial_settings.show_session_hud_at_zero,
            session_tracker: SessionTracker::new(),
            mock_mmr: 1450.0,
            folders,
            is_syncing: false,
            last_sync_status: None,
            widgets: vec![
                Box::new(StatusBadgeWidget {
                    enabled: initial_settings.show_status_badge,
                }),
                Box::new(ToastWidget {
                    enabled: initial_settings.show_toasts,
                }),
                Box::new(SessionHudWidget {
                    enabled: initial_settings.show_session_hud,
                }),
            ],
        }
    }

    fn persist_settings(&self) {
        let show_status_badge = self.widgets.first().map(|w| w.enabled()).unwrap_or(true);
        let show_toasts = self.widgets.get(1).map(|w| w.enabled()).unwrap_or(true);
        let show_session_hud = self.widgets.get(2).map(|w| w.enabled()).unwrap_or(true);
        let snapshot = AppSettings {
            save_filter: self.save_filter.clone(),
            session_filter: self.session_filter.clone(),
            sync_mode: self.sync_mode,
            destinations: self.destinations.clone(),
            toggle_hotkey: self.toggle_hotkey,
            scrim: self.scrim.clone(),
            hud_corner: self.hud_corner,
            hud_opacity_pct: self.hud_opacity_pct,
            hud_scale_pct: self.hud_scale_pct,
            show_status_badge,
            show_toasts,
            show_session_hud,
            show_session_hud_at_zero: self.show_session_hud_at_zero,
        };
        if let Err(err) = snapshot.save(&self.settings_path) {
            eprintln!("[deenohs-overlay] failed to save settings: {err}");
        }
    }

    fn open_scrims_folder(&self) {
        if let Some(dir) = resolve_scrim_base_dir(&self.folders, &self.scrim)
            && is_safe_local_dir(&dir)
        {
            let _ = std::fs::create_dir_all(&dir);
            open_folder_in_explorer(&dir);
        }
    }

    fn open_replays_folder(&self) {
        let target = self
            .folders
            .active_targets(&self.destinations)
            .into_iter()
            .find(|p| p.exists())
            .or_else(|| self.folders.epic_demos.clone())
            .or_else(|| self.folders.steam_demos.clone())
            .or_else(|| self.folders.tagame_dir.clone());

        if let Some(dir) = target {
            open_folder_in_explorer(&dir);
        }
    }

    fn enable_stats_api_now(&mut self) {
        match config::enable_stats_api_with_documents(self.known_documents.as_deref()) {
            Ok(updated) => {
                self.stats_config = Some(updated);
                self.config_notice =
                    Some("Saved TAStatsAPI.ini! Restart Rocket League to activate.".into());
            }
            Err(err) => {
                self.config_notice = Some(format!("Setup failed: {err}"));
            }
        }
    }

    fn set_interactive(&mut self, ctx: &egui::Context, enabled: bool) {
        if self.interactive == enabled {
            return;
        }
        self.interactive = enabled;
        self.keyboard_focus_active = false;

        if !enabled {
            let was_tray_mode = self.in_tray_window_mode;
            self.opened_from_tray = false;
            self.in_tray_window_mode = false;
            rl_win32::set_click_through_ex(self.overlay_hwnd, true, true);
            if was_tray_mode {
                rl_win32::set_always_on_top(self.overlay_hwnd, true);
                self.last_applied_rect = None;
                if let Some(state) = self.target_state {
                    self.apply_target_rect(ctx, state.rect);
                }
            }
            if !self.is_mock && !was_tray_mode {
                self.tracker.focus_target();
            }
            return;
        }

        if self.in_tray_window_mode {
            // Standalone compact window opened from tray: allow normal OS activation & multi-monitor dragging.
            rl_win32::set_click_through_ex(self.overlay_hwnd, false, false);
            rl_win32::focus_window(self.overlay_hwnd);
        } else {
            // In-game F2 menu: keep WS_EX_NOACTIVATE so Rocket League retains foreground focus
            // and never cuts off game audio!
            rl_win32::set_click_through_ex(self.overlay_hwnd, false, true);
        }
    }

    fn apply_target_rect(&mut self, ctx: &egui::Context, rect: rl_core::TargetRect) {
        if self.last_applied_rect == Some(rect) {
            return;
        }
        self.last_applied_rect = Some(rect);
        let scale = rect.dpi_scale.max(1.0);
        let x = rect.x as f32 / scale;
        let y = rect.y as f32 / scale;
        let w = rect.width as f32 / scale;
        let h = (rect.height as f32 / scale - 1.0).max(1.0);

        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(x, y)));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
    }

    fn enter_tray_window_mode(&mut self, ctx: &egui::Context) {
        if self.in_tray_window_mode && self.interactive {
            rl_win32::focus_window(self.overlay_hwnd);
            return;
        }
        self.opened_from_tray = true;
        self.in_tray_window_mode = true;
        self.last_applied_rect = None;

        let (x, y) = if let Some((sw, sh)) = rl_win32::primary_logical_screen_size() {
            (
                ((sw - TRAY_MENU_W) * 0.5).max(20.0),
                ((sh - TRAY_MENU_H) * 0.5).max(20.0),
            )
        } else {
            (180.0, 120.0)
        };
        rl_win32::set_always_on_top(self.overlay_hwnd, false);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
            TRAY_MENU_W,
            TRAY_MENU_H,
        )));
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(x, y)));
        self.set_interactive(ctx, true);
    }

    fn show_toast(
        &mut self,
        title: impl Into<String>,
        detail: impl Into<String>,
        accent: egui::Color32,
    ) {
        self.active_toast = Some(ToastMessage {
            title: title.into(),
            detail: detail.into(),
            accent,
            expires_at: Instant::now() + Duration::from_secs(5),
        });
    }

    fn try_queue_match(&mut self, m: ActiveMatch, reason: SaveTriggerReason) {
        if m.guid.is_empty() || m.is_replay_playback() {
            return;
        }

        if let Some(pid) = m.playlist_id {
            let category = classify_playlist(pid);
            if category == PlaylistCategory::Offline || !self.save_filter.allows(category) {
                return;
            }
        }

        if self.locally_saved_guids.contains(&m.guid)
            || self.pending_replays.iter().any(|r| r.match_guid == m.guid)
        {
            return;
        }

        let mode = m
            .playlist_id
            .map(playlist_label)
            .unwrap_or_else(|| "Online Match".into());
        let arena_part = m
            .arena
            .as_deref()
            .map(|a| format!(" • {a}"))
            .unwrap_or_default();

        let display_score = m.display_score();
        self.show_toast(
            "REPLAY QUEUED FOR SAVE",
            format!(
                "{mode}{arena_part} ({}-{}) — {}",
                display_score.0,
                display_score.1,
                reason.label()
            ),
            theme::SKY,
        );

        let guid_for_worker = m.guid.clone();
        self.pending_replays.push(PendingReplay {
            match_guid: m.guid,
            playlist_id: m.playlist_id,
            arena: m.arena,
            score: display_score,
            reason,
        });
        let _ = self
            .psynet_tx
            .send(PsynetCommand::NotifyMatchQueued(guid_for_worker));
    }

    fn compute_badge_state(&self) -> BadgeState {
        if let Some(m) = &self.active_match {
            if m.is_replay_playback() {
                return BadgeState::IgnoredSession {
                    reason: "Watching saved replay".into(),
                };
            }
            if let Some(pid) = m.playlist_id {
                let category = classify_playlist(pid);
                if category == PlaylistCategory::Offline {
                    return BadgeState::IgnoredSession {
                        reason: format!("{} (local only)", playlist_label(pid)),
                    };
                }
                if !self.save_filter.allows(category) {
                    return BadgeState::IgnoredSession {
                        reason: format!("{} (filtered off)", playlist_label(pid)),
                    };
                }
                return BadgeState::Recording {
                    mode_label: playlist_label(pid),
                    score: m.display_score(),
                };
            }
            return BadgeState::Recording {
                mode_label: "Match".into(),
                score: m.display_score(),
            };
        }

        if self.stats_connected {
            BadgeState::Armed {
                queued_count: self.pending_replays.len(),
            }
        } else {
            BadgeState::Offline
        }
    }

    fn record_local_session_result(&mut self, active: &ActiveMatch, won: bool) {
        if active.is_replay_playback() || active.guid.is_empty() {
            return;
        }
        let Some(pid) = active.playlist_id else {
            return;
        };
        if classify_playlist(pid) == PlaylistCategory::Offline {
            return;
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.session_tracker.record(SessionMatchResult {
            match_guid: active.guid.clone(),
            playlist_id: pid,
            timestamp: ts,
            won,
            mmr: None,
            prev_mmr: None,
        });
    }

    fn handle_stats_event(&mut self, event: StatsEvent) {
        match event {
            StatsEvent::Connected => {
                self.stats_connected = true;
            }
            StatsEvent::Disconnected => {
                self.stats_connected = false;
                if let Some(active) = self.active_match.take() {
                    let already_ended = !active.guid.is_empty()
                        && self
                            .ended_match_guids
                            .contains(&normalize_guid(&active.guid));
                    if active.saw_live_gameplay && !already_ended {
                        self.record_local_session_result(&active, false);
                    }
                    self.try_queue_match(active, SaveTriggerReason::GameClosedMidMatch);
                }
                let _ = self.psynet_tx.send(PsynetCommand::NotifyGameExited);
            }
            StatsEvent::MatchCreated { match_guid } => {
                self.stats_connected = true;
                if !match_guid.is_empty()
                    && self
                        .ended_match_guids
                        .contains(&normalize_guid(&match_guid))
                {
                    return;
                }
                self.active_match = Some(ActiveMatch::new(match_guid));
            }
            StatsEvent::MatchStateUpdated(snap) => {
                self.stats_connected = true;
                // Ignore trailing 1 Hz post-match UpdateState packets from the celebration/scoreboard
                // screen so an already-ended match is never resurrected and later marked as a loss
                // when MatchDestroyed fires on returning to the main menu.
                if !snap.match_guid.is_empty()
                    && self
                        .ended_match_guids
                        .contains(&normalize_guid(&snap.match_guid))
                {
                    return;
                }
                if self.active_match.is_none() && !snap.match_guid.is_empty() {
                    self.active_match = Some(ActiveMatch::new(snap.match_guid.clone()));
                }
                if let Some(active) = self.active_match.as_mut() {
                    if !snap.match_guid.is_empty() {
                        active.guid = snap.match_guid;
                    }
                    if snap.playlist_id.is_some() {
                        active.playlist_id = snap.playlist_id;
                    }
                    if snap.arena.is_some() {
                        active.arena = snap.arena;
                    }
                    active.score = snap.score;
                    if snap.my_team.is_some() {
                        active.my_team = snap.my_team;
                    }
                    active.saw_update_state = true;
                    if !snap.is_replay {
                        active.saw_live_gameplay = true;
                    }
                }
            }
            StatsEvent::ReplaySavedLocally {
                match_guid,
                file_name,
            } => {
                if !match_guid.is_empty() {
                    let _ = self
                        .psynet_tx
                        .send(PsynetCommand::MarkSavedLocally(match_guid.clone()));
                    self.locally_saved_guids.insert(match_guid);
                }
                let detail = if file_name.is_empty() {
                    "Already saved via Rocket League".to_string()
                } else {
                    format!("Saved locally: {file_name}")
                };
                self.show_toast("REPLAY SAVED IN-GAME", detail, theme::EMERALD);
            }
            StatsEvent::MatchEnded {
                match_guid,
                winner_team,
            } => {
                if !match_guid.is_empty() {
                    self.ended_match_guids.insert(normalize_guid(&match_guid));
                }
                let Some(mut active) = self.active_match.take() else {
                    return;
                };
                if !match_guid.is_empty() {
                    active.guid = match_guid;
                }
                if !active.guid.is_empty() {
                    self.ended_match_guids.insert(normalize_guid(&active.guid));
                }
                if winner_team == -1 && active.score == (0, 0) && self.save_filter.skip_no_contest {
                    self.show_toast(
                        "NO-CONTEST SKIPPED",
                        "Cancelled match was not queued.",
                        theme::TEXT_MUTED,
                    );
                    return;
                }
                // Update Session W/L live from the local Stats API (zero PsyNet login needed,
                // so Quiet On Exit mode still gets real-time W/L updates across all online modes!).
                let local_won = if (winner_team == 0 || winner_team == 1)
                    && let Some(my_team) = active.my_team
                {
                    Some(winner_team == my_team)
                } else if winner_team == -1
                    && active.my_team.is_some()
                    && active.score.0 != active.score.1
                {
                    let (mine, opp) = active.display_score();
                    Some(mine > opp)
                } else {
                    None
                };
                if let Some(won) = local_won {
                    self.record_local_session_result(&active, won);
                }
                self.try_queue_match(active, SaveTriggerReason::MatchEnded);
            }
            StatsEvent::MatchDestroyed { match_guid } => {
                if let Some(mut active) = self.active_match.take() {
                    if !match_guid.is_empty() {
                        active.guid = match_guid;
                    }
                    let already_ended = !active.guid.is_empty()
                        && self
                            .ended_match_guids
                            .contains(&normalize_guid(&active.guid));
                    // Forfeit + immediate leave or abandon fires MatchDestroyed without MatchEnded.
                    // Only record an early-leave loss if MatchEnded was never seen for this match.
                    if active.saw_live_gameplay && !already_ended {
                        self.record_local_session_result(&active, false);
                    }
                    self.try_queue_match(active, SaveTriggerReason::LeftEarly);
                }
            }
        }
    }

    fn handle_psynet_event(&mut self, event: PsynetEvent) {
        match event {
            PsynetEvent::AuthChanged(status) => {
                if let AuthStatus::SignedIn { ref account_label } = status {
                    self.show_toast(
                        "EPIC ACCOUNT LINKED",
                        format!("Signed in as {account_label}"),
                        theme::EMERALD,
                    );
                }
                self.auth_status = status;
            }
            PsynetEvent::SyncStarted => {
                self.is_syncing = true;
                self.last_sync_status = Some("Syncing recent matches from PsyNet…".into());
            }
            PsynetEvent::SyncFinished {
                downloaded,
                skipped,
                saved_guids,
                errors,
            } => {
                self.is_syncing = false;
                if !saved_guids.is_empty() {
                    let saved_set: HashSet<String> = saved_guids.into_iter().collect();
                    self.pending_replays
                        .retain(|r| !saved_set.contains(&normalize_guid(&r.match_guid)));
                }
                if errors.is_empty() {
                    if downloaded > 0 {
                        self.show_toast(
                            "REPLAYS SAVED TO DEMOS",
                            format!("Saved {downloaded} new replay(s) ({skipped} already saved)."),
                            theme::EMERALD,
                        );
                    }
                    self.last_sync_status = Some(format!(
                        "Last sync: {downloaded} saved, {skipped} already local."
                    ));
                } else {
                    let first_err = errors[0].clone();
                    self.show_toast("REPLAY SYNC ISSUE", first_err.clone(), theme::AMBER);
                    self.last_sync_status = Some(format!("Sync error: {first_err}"));
                }
            }
            PsynetEvent::RecentReplaysUpdated(list) => {
                self.recent_replays = list;
            }
            PsynetEvent::SessionMatchesObserved(results) => {
                self.session_tracker.record_batch(results);
            }
        }
    }

    fn simulate_mock_match(&mut self, playlist_id: i32, arena: &str, is_replay: bool) {
        let guid = format!("MOCKMATCH{:04}ABCDEF", self.mock_match_counter);
        self.mock_match_counter += 1;
        self.handle_stats_event(StatsEvent::MatchCreated {
            match_guid: guid.clone(),
        });
        self.handle_stats_event(StatsEvent::MatchStateUpdated(MatchSnapshot {
            match_guid: guid,
            playlist_id: Some(playlist_id),
            arena: Some(arena.into()),
            score: (3, 2),
            my_team: Some(0),
            is_replay,
        }));
    }

    fn process_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                AppEvent::Win32(Win32Event::TargetChanged(next)) => {
                    let was_absent = self.target_state.is_none();
                    self.target_state = next;

                    if was_absent && next.is_some() && !self.is_mock {
                        self.folders =
                            ReplayFolders::discover_with_documents(self.known_documents.as_deref());
                        self.session_tracker.reset();
                        let _ = self.psynet_tx.send(PsynetCommand::NotifyGameLaunched);
                    }

                    if let Some(state) = next {
                        if !self.in_tray_window_mode {
                            self.apply_target_rect(ctx, state.rect);
                        }

                        if !state.is_focused && self.interactive && !self.opened_from_tray {
                            self.set_interactive(ctx, false);
                        }
                    } else if self.interactive && !self.opened_from_tray {
                        self.set_interactive(ctx, false);
                    }
                }
                AppEvent::Win32(Win32Event::ToggleInteractive) => {
                    let can_interact = self.is_mock
                        || self.opened_from_tray
                        || self.target_state.is_some_and(|s| s.is_focused);
                    if can_interact {
                        self.set_interactive(ctx, !self.interactive);
                    }
                }
                AppEvent::Win32(Win32Event::TrayOpenMenu) => {
                    let rl_focused = self.target_state.is_some_and(|s| s.is_focused);
                    if rl_focused && !self.is_mock {
                        self.opened_from_tray = true;
                        self.in_tray_window_mode = false;
                        self.set_interactive(ctx, true);
                    } else if !self.is_mock {
                        self.enter_tray_window_mode(ctx);
                    } else {
                        self.opened_from_tray = true;
                        self.set_interactive(ctx, true);
                    }
                }
                AppEvent::Win32(Win32Event::TraySyncNow) => {
                    let _ = self.psynet_tx.send(PsynetCommand::SyncNow);
                }
                AppEvent::Win32(Win32Event::TrayOpenReplaysFolder) => {
                    self.open_replays_folder();
                }
                AppEvent::Win32(Win32Event::TrayQuit) => {
                    self.tracker.shutdown();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                AppEvent::Stats(stats_event) => self.handle_stats_event(stats_event),
                AppEvent::Psynet(psynet_event) => self.handle_psynet_event(psynet_event),
            }
        }
    }

    fn draw_interactive_menu(&mut self, root_ui: &mut egui::Ui) {
        let ctx = root_ui.ctx().clone();
        let mut close_menu = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut quit_app = false;
        let in_tray_mode = self.in_tray_window_mode;

        if in_tray_mode {
            // Standalone tray window: fill the OS viewport with a 2px outer margin so all 4
            // rounded corners and borders stay completely inside the client area.
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(theme::BG_SHELL)
                        .corner_radius(egui::CornerRadius::same(14))
                        .outer_margin(egui::Margin::same(2))
                        .inner_margin(egui::Margin::same(0))
                        .stroke(egui::Stroke::new(1.0, theme::BORDER_SHELL)),
                )
                .show(root_ui, |ui| {
                    let avail = ui.available_size();
                    let menu_w = avail.x.max(320.0);
                    let menu_h = avail.y.max(240.0);
                    self.draw_menu_shell(ui, menu_w, menu_h, true, &mut close_menu, &mut quit_app);
                });
        } else {
            let screen = ctx.content_rect().size();
            let max_w = (screen.x - 40.0).max(480.0);
            let max_h = (screen.y - 40.0).max(360.0);
            let menu_w = (screen.x * 0.56).clamp(580.0, 740.0).min(max_w);
            let menu_h = (screen.y * 0.68).clamp(420.0, 540.0).min(max_h);
            let default_pos = egui::pos2(
                ((screen.x - menu_w) * 0.5).max(8.0),
                ((screen.y - menu_h) * 0.5).max(8.0),
            );

            egui::Area::new(egui::Id::unique("interactive_menu"))
                .default_pos(default_pos)
                .movable(true)
                .constrain(true)
                .show(&ctx, |ui| {
                    egui::Frame::new()
                        .fill(theme::BG_SHELL)
                        .corner_radius(egui::CornerRadius::same(14))
                        .inner_margin(egui::Margin::same(0))
                        .stroke(egui::Stroke::new(1.0, theme::BORDER_SHELL))
                        .show(ui, |ui| {
                            ui.set_min_size(egui::vec2(menu_w, menu_h));
                            ui.set_max_size(egui::vec2(menu_w, menu_h));
                            self.draw_menu_shell(
                                ui,
                                menu_w,
                                menu_h,
                                false,
                                &mut close_menu,
                                &mut quit_app,
                            );
                        });
                });
        }

        // Allow keyboard focus ONLY when the user explicitly clicks into a TextEdit while in-game
        // so normal clicking/toggling inside RL never steals focus or mutes game audio.
        if !self.in_tray_window_mode && !self.is_mock && !close_menu && !quit_app {
            let wants_kb = ctx.egui_wants_keyboard_input();
            if wants_kb && !self.keyboard_focus_active {
                self.keyboard_focus_active = true;
                rl_win32::set_click_through_ex(self.overlay_hwnd, false, false);
                rl_win32::focus_window(self.overlay_hwnd);
            } else if !wants_kb && self.keyboard_focus_active {
                self.keyboard_focus_active = false;
                rl_win32::set_click_through_ex(self.overlay_hwnd, false, true);
                self.tracker.focus_target();
            }
        }

        if quit_app {
            self.tracker.shutdown();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if close_menu {
            self.set_interactive(&ctx, false);
        }
    }

    fn draw_menu_shell(
        &mut self,
        ui: &mut egui::Ui,
        menu_w: f32,
        menu_h: f32,
        in_tray_mode: bool,
        close_menu: &mut bool,
        quit_app: &mut bool,
    ) {
        let ctx = ui.ctx().clone();
        let sidebar_w = (menu_w * 0.25).clamp(155.0, 185.0);
        let content_w = (menu_w - sidebar_w - 1.0).max(200.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

            // --- Left Sidebar (explicit top-down layout!) ---
            ui.allocate_ui_with_layout(
                egui::vec2(sidebar_w, menu_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    egui::Frame::new()
                        .fill(theme::BG_SIDEBAR)
                        .corner_radius(egui::CornerRadius {
                            nw: 14,
                            sw: 14,
                            ne: 0,
                            se: 0,
                        })
                        .inner_margin(egui::Margin::same(14))
                        .show(ui, |ui| {
                            let inner_w = (sidebar_w - 28.0).max(120.0);
                            let inner_h = (menu_h - 28.0).max(180.0);
                            ui.set_min_size(egui::vec2(inner_w, inner_h));
                            ui.set_max_size(egui::vec2(inner_w, inner_h));
                            self.draw_sidebar(ui, in_tray_mode, close_menu, quit_app);
                        });
                },
            );

            // Subtle vertical divider between sidebar and page content
            let (div_rect, _) =
                ui.allocate_exact_size(egui::vec2(1.0, menu_h), egui::Sense::hover());
            ui.painter()
                .rect_filled(div_rect, 0.0, theme::BORDER_SUBTLE);

            // --- Right Content Area (explicit top-down layout!) ---
            ui.allocate_ui_with_layout(
                egui::vec2(content_w, menu_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    egui::Frame::new()
                        .inner_margin(egui::Margin {
                            left: 16,
                            right: 16,
                            top: 12,
                            bottom: 14,
                        })
                        .show(ui, |ui| {
                            let inner_w = (content_w - 32.0).max(160.0);
                            let inner_h = (menu_h - 26.0).max(180.0);
                            ui.set_min_size(egui::vec2(inner_w, inner_h));
                            ui.set_max_size(egui::vec2(inner_w, inner_h));
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);

                            // Slim top title bar (doubles as native multi-monitor drag handle in tray mode).
                            let bar_h = 26.0;
                            ui.allocate_ui_with_layout(
                                egui::vec2(inner_w, bar_h),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
                                    let x_btn = egui::Button::new(
                                        egui::RichText::new("×")
                                            .size(15.0)
                                            .color(theme::TEXT_SECONDARY),
                                    )
                                    .fill(egui::Color32::TRANSPARENT)
                                    .stroke(egui::Stroke::NONE)
                                    .corner_radius(egui::CornerRadius::same(6))
                                    .min_size(egui::vec2(26.0, bar_h));
                                    if ui.add(x_btn).on_hover_text("Close menu").clicked() {
                                        *close_menu = true;
                                    }

                                    let drag_w = ui.available_width().max(80.0);
                                    let (bar_rect, bar_resp) = ui.allocate_exact_size(
                                        egui::vec2(drag_w, bar_h),
                                        if in_tray_mode {
                                            egui::Sense::drag()
                                        } else {
                                            egui::Sense::hover()
                                        },
                                    );
                                    ui.painter().text(
                                        egui::pos2(bar_rect.left(), bar_rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        self.active_tab.label(),
                                        egui::FontId::proportional(14.5),
                                        theme::TEXT_PRIMARY,
                                    );
                                    if in_tray_mode {
                                        let bar_resp =
                                            bar_resp.on_hover_cursor(egui::CursorIcon::Grab);
                                        if bar_resp.drag_started() {
                                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                                        }
                                    }
                                },
                            );

                            let scroll_h = (inner_h - bar_h - 10.0).max(120.0);
                            egui::ScrollArea::vertical()
                                .max_width(inner_w)
                                .max_height(scroll_h)
                                .auto_shrink([false, false])
                                .scroll_source(
                                    egui::scroll_area::ScrollSource::MOUSE_WHEEL
                                        | egui::scroll_area::ScrollSource::SCROLL_BAR,
                                )
                                .show(ui, |ui| {
                                    let page_w = (inner_w - 18.0).max(150.0);
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(page_w, 0.0),
                                        egui::Layout::top_down(egui::Align::LEFT),
                                        |ui| {
                                            ui.set_max_width(page_w);
                                            match self.active_tab {
                                                MenuTab::Dashboard => {
                                                    self.draw_dashboard_page(ui);
                                                }
                                                MenuTab::AutoSave => {
                                                    self.draw_autosave_page(ui);
                                                }
                                                MenuTab::Hud => {
                                                    self.draw_hud_page(ui);
                                                }
                                                MenuTab::Settings => {
                                                    self.draw_settings_page(ui);
                                                }
                                                MenuTab::Dev => {
                                                    self.draw_dev_page(ui);
                                                }
                                            }
                                        },
                                    );
                                });
                        });
                },
            );
        });
    }

    fn draw_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        in_tray_mode: bool,
        close_menu: &mut bool,
        quit_app: &mut bool,
    ) {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);

        let header = ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::Image::new((self.logo_texture.id(), egui::vec2(30.0, 30.0)))
                        .corner_radius(egui::CornerRadius::same(6)),
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(
                        egui::RichText::new("DEENOH'S")
                            .size(10.5)
                            .strong()
                            .color(theme::SKY),
                    );
                    ui.label(
                        egui::RichText::new("RL Overlay")
                            .size(15.5)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                });
            });

            ui.add_space(4.0);
            let (chip_color, chip_text) = if self.stats_connected {
                (theme::EMERALD, "Connected")
            } else {
                (theme::TEXT_MUTED, "Waiting for RL")
            };
            theme::status_chip(ui, chip_color, chip_text);
        });

        if in_tray_mode {
            let drag = ui
                .interact(
                    header.response.rect,
                    egui::Id::unique("tray_sidebar_header_drag"),
                    egui::Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Grab);
            if drag.drag_started() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }

        ui.add_space(12.0);
        ui.separator();
        ui.add_space(8.0);

        let mut tabs = vec![
            MenuTab::Dashboard,
            MenuTab::AutoSave,
            MenuTab::Hud,
            MenuTab::Settings,
        ];
        if self.is_mock {
            tabs.push(MenuTab::Dev);
        }

        for tab in tabs {
            let active = self.active_tab == tab;
            let (fill, border, text_color) = if active {
                (
                    theme::SKY_SOFT,
                    egui::Stroke::new(1.0, theme::SKY),
                    theme::SKY,
                )
            } else {
                (
                    egui::Color32::TRANSPARENT,
                    egui::Stroke::NONE,
                    theme::TEXT_SECONDARY,
                )
            };

            let btn = egui::Button::new(
                egui::RichText::new(tab.label())
                    .size(13.0)
                    .strong()
                    .color(text_color),
            )
            .fill(fill)
            .stroke(border)
            .corner_radius(egui::CornerRadius::same(8))
            .min_size(egui::vec2(ui.available_width(), 32.0));

            if ui.add(btn).clicked() {
                self.active_tab = tab;
            }
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            let quit_btn = egui::Button::new(
                egui::RichText::new("Quit Overlay")
                    .size(12.0)
                    .color(theme::CORAL),
            )
            .fill(egui::Color32::from_rgba_unmultiplied(248, 113, 113, 22))
            .stroke(egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(248, 113, 113, 75),
            ))
            .corner_radius(egui::CornerRadius::same(8))
            .min_size(egui::vec2(ui.available_width(), 30.0));
            if ui.add(quit_btn).clicked() {
                *quit_app = true;
            }

            let close_btn = egui::Button::new(
                egui::RichText::new(format!("Close ({})", self.toggle_hotkey.label()))
                    .size(12.0)
                    .color(theme::TEXT_PRIMARY),
            )
            .min_size(egui::vec2(ui.available_width(), 30.0));
            if ui.add(close_btn).clicked() {
                *close_menu = true;
            }
        });
    }

    fn draw_dashboard_page(&mut self, ui: &mut egui::Ui) {
        let epic_ready = matches!(self.auth_status, AuthStatus::SignedIn { .. });
        let stats_ready = self.stats_config.as_ref().is_some_and(|c| c.enabled);

        // Auto-hiding 2-step onboarding card for first-time players.
        if !epic_ready || !stats_ready {
            theme::accent_card(ui, theme::SKY, |ui| {
                ui.horizontal(|ui| {
                    theme::section_heading(ui, "Quick Setup");
                    theme::status_chip(ui, theme::SKY, "2 steps");
                });
                theme::muted_caption(
                    ui,
                    "Complete these once and replays will auto-save after every match.",
                );
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    if epic_ready {
                        theme::status_chip(ui, theme::EMERALD, "Done");
                        ui.label("1. Epic account linked");
                    } else {
                        theme::status_chip(ui, theme::AMBER, "Step 1");
                        ui.label("Link Epic account");
                        if matches!(
                            self.auth_status,
                            AuthStatus::SignedOut | AuthStatus::Error(_)
                        ) && theme::primary_button(ui, true, "Sign in with Epic").clicked()
                        {
                            let _ = self.psynet_tx.send(PsynetCommand::StartDeviceLogin);
                        }
                    }
                });

                ui.horizontal(|ui| {
                    if stats_ready {
                        theme::status_chip(ui, theme::EMERALD, "Done");
                        ui.label("2. Rocket League auto-detection enabled");
                    } else if self.stats_config.is_some() {
                        theme::status_chip(ui, theme::AMBER, "Step 2");
                        ui.label("Enable Stats API");
                        if theme::primary_button(ui, true, "Enable Auto-Setup").clicked() {
                            self.enable_stats_api_now();
                        }
                    } else {
                        theme::status_chip(ui, theme::AMBER, "Step 2");
                        theme::muted_caption(
                            ui,
                            "Launch Rocket League once so the Documents folder is created.",
                        );
                    }
                });

                if let Some(notice) = &self.config_notice {
                    ui.label(egui::RichText::new(notice).size(11.5).color(theme::EMERALD));
                }
            });
        }

        // Account & Sync card
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                theme::section_heading(ui, "Epic Account & Replay Sync");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let AuthStatus::SignedIn { ref account_label } = self.auth_status {
                        theme::status_chip(ui, theme::EMERALD, account_label);
                    }
                });
            });

            match &self.auth_status {
                AuthStatus::SignedOut => {
                    theme::muted_caption(
                        ui,
                        "Sign in with Epic to pull recent server replays directly from PsyNet.",
                    );
                    if theme::primary_button(ui, true, "Sign in with Epic").clicked() {
                        let _ = self.psynet_tx.send(PsynetCommand::StartDeviceLogin);
                    }
                }
                AuthStatus::WaitingForBrowser(prompt) => {
                    let url = prompt.verification_url.clone();
                    let code = prompt.user_code.clone();
                    ui.label(
                        egui::RichText::new(format!("Enter code in browser: {code}"))
                            .size(13.0)
                            .strong()
                            .color(theme::AMBER),
                    );
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, true, "Open Epic Login Page").clicked() {
                            open_https_url(&url);
                        }
                        if ui.button("Copy Code").clicked() {
                            ui.ctx().copy_text(code);
                        }
                    });
                }
                AuthStatus::SignedIn { .. } => {
                    ui.horizontal(|ui| {
                        let sync_label = if self.is_syncing {
                            "Syncing…"
                        } else {
                            "Sync Now"
                        };
                        if theme::primary_button(ui, !self.is_syncing, sync_label).clicked() {
                            let _ = self.psynet_tx.send(PsynetCommand::SyncNow);
                        }
                        if self.folders.tagame_dir.is_some()
                            && ui.button("Open Replays Folder").clicked()
                        {
                            self.open_replays_folder();
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Sign Out").clicked() {
                                let _ = self.psynet_tx.send(PsynetCommand::SignOut);
                            }
                        });
                    });
                }
                AuthStatus::Error(err) => {
                    ui.label(egui::RichText::new(err).size(11.5).color(theme::CORAL));
                    if theme::primary_button(ui, true, "Retry Epic Login").clicked() {
                        let _ = self.psynet_tx.send(PsynetCommand::StartDeviceLogin);
                    }
                }
            }

            if let Some(status) = &self.last_sync_status {
                theme::muted_caption(ui, status);
            }
        });

        // Session W/L & MMR Snapshot card
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                theme::section_heading(
                    ui,
                    &format!("Current Session ({})", self.session_filter.summary_label()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Reset Session").clicked() {
                        self.session_tracker.reset();
                    }
                });
            });

            let (wins, losses) = self.session_tracker.wins_losses(&self.session_filter);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{wins}W"))
                        .size(16.0)
                        .strong()
                        .color(theme::EMERALD),
                );
                ui.label(egui::RichText::new("—").size(14.0).color(theme::TEXT_MUTED));
                ui.label(
                    egui::RichText::new(format!("{losses}L"))
                        .size(16.0)
                        .strong()
                        .color(theme::CORAL),
                );

                if let Some(pl) = self
                    .session_tracker
                    .last_playlist_summary(&self.session_filter)
                {
                    let mmr_str = pl
                        .current_mmr
                        .map(|m| format!(" {}", m.round() as i32))
                        .unwrap_or_default();
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(format!("{}{mmr_str}", playlist_label(pl.playlist_id)))
                            .size(13.0)
                            .color(theme::TEXT_PRIMARY),
                    );
                    if pl.current_mmr.is_some() {
                        let delta = pl.delta_mmr.round() as i32;
                        let (delta_str, delta_color) = if delta > 0 {
                            (format!("+{delta}"), theme::EMERALD)
                        } else if delta < 0 {
                            (format!("{delta}"), theme::CORAL)
                        } else {
                            ("±0".to_string(), theme::TEXT_SECONDARY)
                        };
                        ui.label(
                            egui::RichText::new(format!("({delta_str})"))
                                .size(13.0)
                                .strong()
                                .color(delta_color),
                        );
                    }
                } else {
                    ui.add_space(8.0);
                    theme::muted_caption(ui, "No tracked matches recorded this session yet.");
                }
            });

            ui.add_space(4.0);
            self.draw_session_filter_pills(ui);
        });

        // Recent Synced Replays card
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                theme::section_heading(
                    ui,
                    &format!("Recent Synced Replays ({})", self.recent_replays.len()),
                );
            });
            if self.recent_replays.is_empty() {
                theme::muted_caption(
                    ui,
                    "No replays synced yet. Click Sync Now to fetch recent matches.",
                );
            } else {
                for rec in self.recent_replays.iter().take(5) {
                    let mode = rec
                        .playlist_id
                        .map(playlist_label)
                        .unwrap_or_else(|| "Online".into());
                    let map = format_map_name(&rec.map_name);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(mode)
                                .size(12.0)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new(format!("•  {map}"))
                                .size(12.0)
                                .color(theme::TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!("{} - {}", rec.score.0, rec.score.1))
                                    .size(12.0)
                                    .strong()
                                    .color(theme::SKY),
                            );
                        });
                    });
                }
            }
        });
    }

    fn draw_autosave_page(&mut self, ui: &mut egui::Ui) {
        // Playlist Filters card
        theme::card(ui, |ui| {
            theme::section_heading(ui, "Auto-Save Playlist Filters");
            theme::muted_caption(
                ui,
                "Choose which online modes are automatically downloaded.",
            );
            ui.add_space(2.0);

            let mut filter_changed = false;
            ui.horizontal_wrapped(|ui| {
                if theme::pill_toggle(ui, self.save_filter.competitive, "Competitive").clicked() {
                    self.save_filter.competitive = !self.save_filter.competitive;
                    filter_changed = true;
                }
                if theme::pill_toggle(ui, self.save_filter.private_matches, "Private Matches")
                    .clicked()
                {
                    self.save_filter.private_matches = !self.save_filter.private_matches;
                    filter_changed = true;
                }
                if theme::pill_toggle(ui, self.save_filter.tournaments, "Tournaments").clicked() {
                    self.save_filter.tournaments = !self.save_filter.tournaments;
                    filter_changed = true;
                }
                if theme::pill_toggle(ui, self.save_filter.casual, "Casual").clicked() {
                    self.save_filter.casual = !self.save_filter.casual;
                    filter_changed = true;
                }
                if theme::pill_toggle(ui, self.save_filter.other_online, "Other / LTMs").clicked() {
                    self.save_filter.other_online = !self.save_filter.other_online;
                    filter_changed = true;
                }
            });
            filter_changed |= ui
                .checkbox(
                    &mut self.save_filter.skip_no_contest,
                    "Skip cancelled / no-contest matches",
                )
                .changed();

            if filter_changed {
                let _ = self
                    .psynet_tx
                    .send(PsynetCommand::UpdateFilter(self.save_filter.clone()));
                self.persist_settings();
            }
        });

        // Sync Timing & Destination Folders card
        theme::card(ui, |ui| {
            theme::section_heading(ui, "Sync Timing & Replay Folders");
            ui.horizontal(|ui| {
                if theme::pill_toggle(
                    ui,
                    self.sync_mode == SyncMode::QuietOnGameExit,
                    "Quiet on Exit (Recommended)",
                )
                .clicked()
                    && self.sync_mode != SyncMode::QuietOnGameExit
                {
                    self.sync_mode = SyncMode::QuietOnGameExit;
                    let _ = self
                        .psynet_tx
                        .send(PsynetCommand::UpdateSyncMode(self.sync_mode));
                    self.persist_settings();
                }
                if theme::pill_toggle(
                    ui,
                    self.sync_mode == SyncMode::AfterMatch,
                    "After Match (20s)",
                )
                .clicked()
                    && self.sync_mode != SyncMode::AfterMatch
                {
                    self.sync_mode = SyncMode::AfterMatch;
                    let _ = self
                        .psynet_tx
                        .send(PsynetCommand::UpdateSyncMode(self.sync_mode));
                    self.persist_settings();
                }
            });
            if self.sync_mode == SyncMode::AfterMatch {
                ui.label(
                    egui::RichText::new(
                        "Warning: Syncing while Rocket League is open triggers a 'Duplicate Login' prompt in-game (PsyNet allows one active session per account).",
                    )
                    .size(11.0)
                    .color(theme::AMBER),
                );
            } else {
                theme::muted_caption(
                    ui,
                    "Syncs automatically after Rocket League closes (zero in-game reconnect popups). Live W-L still updates after each match.",
                );
            }

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let epic_tag = if self.folders.epic_demos.is_some() {
                    "Epic (DemosEpic)"
                } else {
                    "Epic (not found)"
                };
                let steam_tag = if self.folders.steam_demos.is_some() {
                    "Steam (Demos)"
                } else {
                    "Steam (not found)"
                };

                let mut dest_changed = false;
                if theme::pill_toggle(ui, self.destinations.save_to_epic, epic_tag).clicked() {
                    self.destinations.save_to_epic = !self.destinations.save_to_epic;
                    dest_changed = true;
                }
                if theme::pill_toggle(ui, self.destinations.save_to_steam, steam_tag).clicked() {
                    self.destinations.save_to_steam = !self.destinations.save_to_steam;
                    dest_changed = true;
                }
                if dest_changed {
                    let _ = self
                        .psynet_tx
                        .send(PsynetCommand::UpdateDestinations(self.destinations.clone()));
                    self.persist_settings();
                }
            });
            theme::muted_caption(
                ui,
                "Tip: Rocket League reads DemosEpic on both Steam and Epic. Enabling both creates duplicate replays in-game.",
            );
        });

        // Esports / Scrim Mode card
        theme::card(ui, |ui| {
            theme::section_heading(ui, "Esports / Scrim Mode");
            theme::muted_caption(
                ui,
                "Also save readable copies for Private Matches & Custom Tournaments.",
            );

            let mut scrim_changed = false;
            scrim_changed |= ui
                .checkbox(&mut self.scrim.enabled, "Enable Scrim Mode")
                .changed();

            if self.scrim.enabled {
                ui.horizontal(|ui| {
                    ui.label("Opponent / event tag:");
                    scrim_changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.scrim.session_tag)
                                .hint_text("e.g. vs_TeamX")
                                .desired_width(170.0),
                        )
                        .changed();
                });
                ui.horizontal(|ui| {
                    ui.label("Custom folder:");
                    scrim_changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.scrim.custom_dir)
                                .hint_text(r"Default: TAGame\Scrims")
                                .desired_width(240.0),
                        )
                        .changed();
                });
                if resolve_scrim_base_dir(&self.folders, &self.scrim).is_some()
                    && ui.button("Open Scrims Folder").clicked()
                {
                    self.open_scrims_folder();
                }
            }

            if scrim_changed {
                let _ = self
                    .psynet_tx
                    .send(PsynetCommand::UpdateScrim(self.scrim.clone()));
                self.persist_settings();
            }
        });
    }

    fn draw_hud_page(&mut self, ui: &mut egui::Ui) {
        // HUD Position & Opacity card
        theme::card(ui, |ui| {
            theme::section_heading(ui, "HUD Placement & Transparency");
            theme::muted_caption(
                ui,
                "Anchor pills away from Rocket League's Quick Chat or Boost Meter. Toasts appear on the opposite side.",
            );
            ui.add_space(4.0);

            let mut hud_changed = false;
            ui.horizontal(|ui| {
                for corner in [HudCorner::TopLeft, HudCorner::TopRight] {
                    if theme::pill_toggle(ui, self.hud_corner == corner, corner.label()).clicked()
                        && self.hud_corner != corner
                    {
                        self.hud_corner = corner;
                        hud_changed = true;
                    }
                }
            });
            ui.horizontal(|ui| {
                for corner in [HudCorner::BottomLeft, HudCorner::BottomRight] {
                    if theme::pill_toggle(ui, self.hud_corner == corner, corner.label()).clicked()
                        && self.hud_corner != corner
                    {
                        self.hud_corner = corner;
                        hud_changed = true;
                    }
                }
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Background opacity:");
                let mut opacity = self.hud_opacity_pct;
                if ui
                    .add(egui::Slider::new(&mut opacity, 50..=100).suffix("%"))
                    .changed()
                {
                    self.hud_opacity_pct = opacity;
                    hud_changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("HUD scale:");
                let mut scale = self.hud_scale_pct;
                if ui
                    .add(egui::Slider::new(&mut scale, 70..=150).suffix("%"))
                    .changed()
                {
                    self.hud_scale_pct = scale;
                    hud_changed = true;
                }
            });

            if hud_changed {
                self.persist_settings();
            }
        });

        // Active Widgets card
        theme::card(ui, |ui| {
            theme::section_heading(ui, "Visible HUD Widgets");
            let mut widgets_changed = false;
            for widget in &mut self.widgets {
                let mut enabled = widget.enabled();
                if ui.checkbox(&mut enabled, widget.id()).changed() {
                    widget.set_enabled(enabled);
                    widgets_changed = true;
                }
            }
            if ui
                .checkbox(
                    &mut self.show_session_hud_at_zero,
                    "Show session HUD before first match",
                )
                .changed()
            {
                widgets_changed = true;
            }
            if widgets_changed {
                self.persist_settings();
            }
        });

        // Session W-L Counter Modes card
        theme::card(ui, |ui| {
            theme::section_heading(ui, "Session W-L Counter Modes");
            theme::muted_caption(
                ui,
                "Choose one or more game modes to include in the session Win-Loss counter.",
            );
            ui.add_space(4.0);
            self.draw_session_filter_pills(ui);
        });
    }

    fn draw_session_filter_pills(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            if theme::pill_toggle(ui, self.session_filter.competitive, "Ranked").clicked() {
                self.session_filter.competitive = !self.session_filter.competitive;
                changed = true;
            }
            if theme::pill_toggle(ui, self.session_filter.casual, "Casual").clicked() {
                self.session_filter.casual = !self.session_filter.casual;
                changed = true;
            }
            if theme::pill_toggle(ui, self.session_filter.tournaments, "Tournaments").clicked() {
                self.session_filter.tournaments = !self.session_filter.tournaments;
                changed = true;
            }
            if theme::pill_toggle(ui, self.session_filter.private_matches, "Private / Scrims")
                .clicked()
            {
                self.session_filter.private_matches = !self.session_filter.private_matches;
                changed = true;
            }
            if theme::pill_toggle(ui, self.session_filter.other_online, "Other Online").clicked() {
                self.session_filter.other_online = !self.session_filter.other_online;
                changed = true;
            }
        });
        if changed {
            self.persist_settings();
        }
    }

    fn draw_settings_page(&mut self, ui: &mut egui::Ui) {
        // Hotkey & Startup card
        theme::card(ui, |ui| {
            theme::section_heading(ui, "Controls & Windows Startup");
            theme::muted_caption(
                ui,
                "Pick a menu toggle key that doesn't conflict with BakkesMod or other tools.",
            );
            ui.horizontal_wrapped(|ui| {
                for hk in ToggleHotkey::ALL {
                    if theme::pill_toggle(ui, self.toggle_hotkey == hk, hk.label()).clicked()
                        && self.toggle_hotkey != hk
                    {
                        self.toggle_hotkey = hk;
                        self.tracker.set_hotkey(hk);
                        self.persist_settings();
                    }
                }
            });

            ui.add_space(4.0);
            if ui
                .checkbox(&mut self.start_with_windows, "Start with Windows")
                .changed()
            {
                match rl_win32::set_start_with_windows(self.start_with_windows) {
                    Ok(()) => self.startup_notice = None,
                    Err(err) => {
                        self.start_with_windows = rl_win32::is_start_with_windows_enabled();
                        self.startup_notice = Some(err);
                    }
                }
            }
            if let Some(notice) = &self.startup_notice {
                ui.label(egui::RichText::new(notice).size(11.5).color(theme::CORAL));
            }
        });

        // Rocket League Stats API card
        theme::card(ui, |ui| {
            theme::section_heading(ui, "Rocket League Stats API");
            match &self.stats_config {
                Some(cfg) if cfg.enabled => {
                    ui.horizontal(|ui| {
                        theme::status_chip(ui, theme::EMERALD, "Enabled");
                        ui.label(
                            egui::RichText::new(format!(
                                "Port {}  •  {} Hz  •  Socket: {}",
                                cfg.port,
                                cfg.packet_send_rate,
                                if self.stats_connected {
                                    "Connected"
                                } else {
                                    "Waiting for RL"
                                }
                            ))
                            .size(12.0)
                            .color(theme::TEXT_SECONDARY),
                        );
                    });
                }
                Some(_) => {
                    theme::muted_caption(ui, "Not yet enabled in TAStatsAPI.ini.");
                    if theme::primary_button(ui, true, "Enable Auto-Setup").clicked() {
                        self.enable_stats_api_now();
                    }
                }
                None => {
                    ui.label(
                        egui::RichText::new("Rocket League Documents folder not detected.")
                            .size(12.0)
                            .color(theme::AMBER),
                    );
                }
            }
            if let Some(notice) = &self.config_notice {
                ui.label(egui::RichText::new(notice).size(11.5).color(theme::EMERALD));
            }
        });
    }

    fn draw_dev_page(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, |ui| {
            theme::section_heading(ui, "Match Event Simulator (--mock)");
            theme::muted_caption(
                ui,
                "Simulate Rocket League Stats API match lifecycle and ranked MMR updates.",
            );
            ui.horizontal_wrapped(|ui| {
                if ui.button("Ranked 2v2").clicked() {
                    self.simulate_mock_match(11, "DFH Stadium", false);
                }
                if ui.button("Private Match").clicked() {
                    self.simulate_mock_match(6, "Mannfield", false);
                }
                if ui.button("LAN / Offline").clicked() {
                    self.simulate_mock_match(24, "Beckwith Park", false);
                }
                if ui.button("Replay Playback").clicked() {
                    self.simulate_mock_match(11, "DFH Stadium", true);
                }
            });
            ui.horizontal_wrapped(|ui| {
                if theme::primary_button(ui, true, "End Match").clicked() {
                    let active_info = self
                        .active_match
                        .as_ref()
                        .map(|m| (m.guid.clone(), m.playlist_id));
                    let guid = active_info
                        .as_ref()
                        .map(|(g, _)| g.clone())
                        .unwrap_or_default();
                    if let Some((ref g, Some(pid))) = active_info
                        && classify_playlist(pid) == PlaylistCategory::Competitive
                    {
                        let prev = self.mock_mmr;
                        let won = self.mock_match_counter.is_multiple_of(2);
                        let next = if won { prev + 9.0 } else { prev - 8.0 };
                        self.mock_mmr = next;
                        let ts = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0);
                        self.session_tracker.record(SessionMatchResult {
                            match_guid: g.clone(),
                            playlist_id: pid,
                            timestamp: ts,
                            won,
                            mmr: Some(next),
                            prev_mmr: Some(prev),
                        });
                    }
                    self.handle_stats_event(StatsEvent::MatchEnded {
                        match_guid: guid,
                        winner_team: 0,
                    });
                }
                if ui.button("No-Contest End").clicked() {
                    let guid = self
                        .active_match
                        .as_ref()
                        .map(|m| m.guid.clone())
                        .unwrap_or_default();
                    self.handle_stats_event(StatsEvent::MatchEnded {
                        match_guid: guid,
                        winner_team: -1,
                    });
                }
                if ui.button("Rage Quit").clicked() {
                    self.handle_stats_event(StatsEvent::Disconnected);
                }
            });
        });

        theme::card(ui, |ui| {
            theme::section_heading(
                ui,
                &format!("Pending Auto-Save Queue ({})", self.pending_replays.len()),
            );
            if self.pending_replays.is_empty() {
                theme::muted_caption(ui, "No matches queued yet.");
            } else {
                for item in self.pending_replays.iter().rev().take(5) {
                    let mode = item
                        .playlist_id
                        .map(playlist_label)
                        .unwrap_or_else(|| "Online".into());
                    let arena = item.arena.as_deref().unwrap_or("Unknown Arena");
                    ui.label(
                        egui::RichText::new(format!(
                            "• {mode} • {arena} ({}-{}) — {}",
                            item.score.0,
                            item.score.1,
                            item.reason.label()
                        ))
                        .size(12.0),
                    );
                }
            }
        });
    }
}

impl Drop for OverlayApp {
    fn drop(&mut self) {
        self.tracker.shutdown();
    }
}

impl eframe::App for OverlayApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.process_events(&ctx);

        if self
            .active_toast
            .as_ref()
            .is_some_and(|t| Instant::now() >= t.expires_at)
        {
            self.active_toast = None;
        }

        let target_focused = self.is_mock || self.target_state.is_some_and(|s| s.is_focused);
        let should_render = target_focused || (self.opened_from_tray && self.interactive);
        if !should_render {
            return;
        }

        if target_focused && !self.in_tray_window_mode {
            let target_label = match &self.target_spec {
                TargetSpec::RocketLeague => "Rocket League",
                TargetSpec::WindowClass(c) => c.as_str(),
                TargetSpec::Mock => "Mock Mode",
            };
            let badge_state = self.compute_badge_state();
            let (wins, losses) = self.session_tracker.wins_losses(&self.session_filter);
            let playlist_summary = self
                .session_tracker
                .last_playlist_summary(&self.session_filter);
            let session_hud = SessionHudData {
                wins,
                losses,
                playlist_label: playlist_summary
                    .as_ref()
                    .map(|p| playlist_label(p.playlist_id)),
                current_mmr: playlist_summary.as_ref().and_then(|p| p.current_mmr),
                delta_mmr: playlist_summary
                    .as_ref()
                    .map(|p| p.delta_mmr)
                    .unwrap_or(0.0),
                show_at_zero: self.show_session_hud_at_zero,
                is_mock: self.is_mock,
            };

            let widget_ctx = WidgetContext {
                target_label,
                hotkey_label: self.toggle_hotkey.label(),
                hud_corner: self.hud_corner,
                hud_opacity_pct: self.hud_opacity_pct,
                hud_scale_pct: self.hud_scale_pct,
                hud_stack_offset: Cell::new(0.0),
                badge_state: &badge_state,
                session_hud: Some(&session_hud),
                active_toast: self.active_toast.as_ref(),
            };

            for widget in &mut self.widgets {
                if widget.enabled() {
                    widget.draw(&ctx, &widget_ctx);
                }
            }
        }

        if self.interactive {
            self.draw_interactive_menu(ui);
        }
    }
}
