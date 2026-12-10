use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetSpec {
    RocketLeague,
    WindowClass(String),
    Mock,
}

impl TargetSpec {
    pub fn class_name(&self) -> Option<&str> {
        match self {
            Self::RocketLeague => Some("LaunchUnrealUWindowsClient"),
            Self::WindowClass(name) => Some(name.as_str()),
            Self::Mock => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub dpi_scale: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetState {
    pub rect: TargetRect,
    pub is_focused: bool,
}

#[derive(Debug, Clone)]
pub enum Win32Event {
    TargetChanged(Option<TargetState>),
    ToggleInteractive,
    TrayOpenMenu,
    TraySyncNow,
    TrayOpenReplaysFolder,
    TrayQuit,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToggleHotkey {
    #[default]
    F2,
    F3,
    F6,
    F8,
    F9,
    Insert,
}

impl ToggleHotkey {
    pub const ALL: [Self; 6] = [
        Self::F2,
        Self::F3,
        Self::F6,
        Self::F8,
        Self::F9,
        Self::Insert,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F6 => "F6",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::Insert => "Insert",
        }
    }

    /// Windows virtual-key code (`VK_*`) for `RegisterHotKey`.
    pub fn vk_code(self) -> u32 {
        match self {
            Self::F2 => 0x71,
            Self::F3 => 0x72,
            Self::F6 => 0x75,
            Self::F8 => 0x77,
            Self::F9 => 0x78,
            Self::Insert => 0x2D,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistCategory {
    Competitive,
    Casual,
    Private,
    Tournament,
    OtherOnline,
    Offline,
}

pub fn classify_playlist(id: i32) -> PlaylistCategory {
    match id {
        // Offline / local modes (no PsyNet server replay exists)
        0 | 7 | 8 | 9 | 19 | 20 | 21 | 24 => PlaylistCategory::Offline,
        // Private matches (scrims, leagues, custom lobbies)
        6 => PlaylistCategory::Private,
        // Competitive playlists (1v1, 2v2, Solo 3v3, 3v3, Extra Modes)
        10 | 11 | 12 | 13 | 27 | 28 | 29 | 30 => PlaylistCategory::Competitive,
        // Tournaments (Custom + Scheduled Competitive)
        22 | 34 => PlaylistCategory::Tournament,
        // Standard Casual & Casual Extra Modes
        1 | 2 | 3 | 4 | 15 | 16 | 17 | 18 | 23 => PlaylistCategory::Casual,
        // New LTMs or rotating online playlists
        _ => PlaylistCategory::OtherOnline,
    }
}

pub fn playlist_label(id: i32) -> String {
    match id {
        1 => "Casual 1v1".into(),
        2 => "Casual 2v2".into(),
        3 => "Casual 3v3".into(),
        4 => "Casual 4v4".into(),
        6 => "Private Match".into(),
        7 => "Offline Season".into(),
        8 => "Exhibition".into(),
        9 => "Free Play / Training".into(),
        10 => "Ranked 1v1".into(),
        11 => "Ranked 2v2".into(),
        12 => "Ranked Solo 3v3".into(),
        13 => "Ranked 3v3".into(),
        15 => "Casual Snow Day".into(),
        16 => "Rocket Labs".into(),
        17 => "Casual Hoops".into(),
        18 => "Casual Rumble".into(),
        19 => "Workshop".into(),
        20 | 21 => "Custom Training".into(),
        22 => "Custom Tournament".into(),
        23 => "Casual Dropshot".into(),
        24 => "LAN Match".into(),
        27 => "Ranked Hoops".into(),
        28 => "Ranked Rumble".into(),
        29 => "Ranked Dropshot".into(),
        30 => "Ranked Snow Day".into(),
        34 => "Tournament".into(),
        other => format!("Online (ID {other})"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoSaveFilter {
    pub competitive: bool,
    pub private_matches: bool,
    pub tournaments: bool,
    pub casual: bool,
    pub other_online: bool,
    pub skip_no_contest: bool,
}

impl Default for AutoSaveFilter {
    fn default() -> Self {
        Self {
            competitive: true,
            private_matches: true,
            tournaments: true,
            casual: true,
            other_online: true,
            skip_no_contest: true,
        }
    }
}

impl AutoSaveFilter {
    pub fn allows(&self, category: PlaylistCategory) -> bool {
        match category {
            PlaylistCategory::Competitive => self.competitive,
            PlaylistCategory::Private => self.private_matches,
            PlaylistCategory::Tournament => self.tournaments,
            PlaylistCategory::Casual => self.casual,
            PlaylistCategory::OtherOnline => self.other_online,
            PlaylistCategory::Offline => false,
        }
    }
}

/// Controls which online game-mode categories count toward the Session W-L counter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionFilter {
    pub competitive: bool,
    pub casual: bool,
    pub tournaments: bool,
    pub private_matches: bool,
    pub other_online: bool,
}

impl Default for SessionFilter {
    fn default() -> Self {
        Self {
            competitive: true,
            casual: false,
            tournaments: false,
            private_matches: false,
            other_online: false,
        }
    }
}

impl SessionFilter {
    pub fn allows(&self, category: PlaylistCategory) -> bool {
        match category {
            PlaylistCategory::Competitive => self.competitive,
            PlaylistCategory::Casual => self.casual,
            PlaylistCategory::Tournament => self.tournaments,
            PlaylistCategory::Private => self.private_matches,
            PlaylistCategory::OtherOnline => self.other_online,
            PlaylistCategory::Offline => false,
        }
    }

    /// Short human-readable label of active tracked modes (e.g. "Ranked", "Ranked + Casual", "All Online").
    pub fn summary_label(&self) -> String {
        if self.competitive
            && self.casual
            && self.tournaments
            && self.private_matches
            && self.other_online
        {
            return "All Online".into();
        }
        let mut parts = Vec::new();
        if self.competitive {
            parts.push("Ranked");
        }
        if self.casual {
            parts.push("Casual");
        }
        if self.tournaments {
            parts.push("Tournaments");
        }
        if self.private_matches {
            parts.push("Private");
        }
        if self.other_online {
            parts.push("Other");
        }
        if parts.is_empty() {
            "None selected".into()
        } else {
            parts.join(" + ")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchSnapshot {
    pub match_guid: String,
    pub playlist_id: Option<i32>,
    pub arena: Option<String>,
    /// `(team0_blue, team1_orange)` raw scores from Rocket League Stats API.
    pub score: (i32, i32),
    /// Local player's team index (`Some(0)` = Blue, `Some(1)` = Orange) if detected.
    pub my_team: Option<i32>,
    pub is_replay: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatsEvent {
    Connected,
    Disconnected,
    MatchCreated {
        match_guid: String,
    },
    MatchStateUpdated(MatchSnapshot),
    MatchEnded {
        match_guid: String,
        winner_team: i32,
    },
    MatchDestroyed {
        match_guid: String,
    },
    ReplaySavedLocally {
        match_guid: String,
        file_name: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveTriggerReason {
    MatchEnded,
    LeftEarly,
    GameClosedMidMatch,
}

impl SaveTriggerReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::MatchEnded => "Match finished",
            Self::LeftEarly => "Left match early",
            Self::GameClosedMidMatch => "Game closed mid-match",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PendingReplay {
    pub match_guid: String,
    pub playlist_id: Option<i32>,
    pub arena: Option<String>,
    pub score: (i32, i32),
    pub reason: SaveTriggerReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceLoginPrompt {
    pub verification_url: String,
    pub user_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthStatus {
    SignedOut,
    WaitingForBrowser(DeviceLoginPrompt),
    SignedIn { account_label: String },
    Error(String),
}

#[derive(Debug, Clone)]
pub enum PsynetCommand {
    StartDeviceLogin,
    SignOut,
    SyncNow,
    UpdateDestinations(ReplayDestinations),
    UpdateSyncMode(SyncMode),
    UpdateFilter(AutoSaveFilter),
    UpdateScrim(ScrimSettings),
    MarkSavedLocally(String),
    NotifyMatchQueued(String),
    NotifyGameLaunched,
    NotifyGameExited,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncedReplayRecord {
    pub match_guid: String,
    pub playlist_id: Option<i32>,
    pub map_name: String,
    pub score: (i32, i32),
    pub timestamp: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionMatchResult {
    pub match_guid: String,
    pub playlist_id: i32,
    pub timestamp: i64,
    pub won: bool,
    pub mmr: Option<f64>,
    pub prev_mmr: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionPlaylistSummary {
    pub playlist_id: i32,
    pub current_mmr: Option<f64>,
    pub delta_mmr: f64,
}

/// Tracks online match W/L and cumulative MMR delta for the current play session,
/// filtered dynamically by the user's chosen [`SessionFilter`].
#[derive(Debug, Clone)]
pub struct SessionTracker {
    started_at_unix: i64,
    matches: HashMap<String, SessionMatchResult>,
}

impl Default for SessionTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionTracker {
    pub fn new() -> Self {
        Self::with_start_timestamp(now_unix_secs())
    }

    pub fn with_start_timestamp(started_at_unix: i64) -> Self {
        Self {
            started_at_unix,
            matches: HashMap::new(),
        }
    }

    pub fn reset(&mut self) {
        self.started_at_unix = now_unix_secs();
        self.matches.clear();
    }

    pub fn record(&mut self, mut item: SessionMatchResult) {
        if classify_playlist(item.playlist_id) == PlaylistCategory::Offline {
            return;
        }
        if item.timestamp < self.started_at_unix {
            return;
        }
        let key = item.match_guid.to_ascii_uppercase();
        if key.is_empty() {
            return;
        }
        // Preserve previously synced MMR if a local-only update arrives for the same match.
        if let Some(existing) = self.matches.get(&key) {
            if item.mmr.is_none() {
                item.mmr = existing.mmr;
            }
            if item.prev_mmr.is_none() {
                item.prev_mmr = existing.prev_mmr;
            }
        }
        self.matches.insert(key, item);
    }

    pub fn record_batch(&mut self, items: impl IntoIterator<Item = SessionMatchResult>) {
        for item in items {
            self.record(item);
        }
    }

    pub fn wins_losses(&self, filter: &SessionFilter) -> (u32, u32) {
        let mut wins = 0u32;
        let mut losses = 0u32;
        for m in self
            .matches
            .values()
            .filter(|m| filter.allows(classify_playlist(m.playlist_id)))
        {
            if m.won {
                wins += 1;
            } else {
                losses += 1;
            }
        }
        (wins, losses)
    }

    pub fn total_matches(&self, filter: &SessionFilter) -> usize {
        self.matches
            .values()
            .filter(|m| filter.allows(classify_playlist(m.playlist_id)))
            .count()
    }

    /// Returns the most recently played playlist matching `filter` this session along with
    /// its latest MMR and cumulative session MMR delta (if available).
    pub fn last_playlist_summary(&self, filter: &SessionFilter) -> Option<SessionPlaylistSummary> {
        let latest = self
            .matches
            .values()
            .filter(|m| filter.allows(classify_playlist(m.playlist_id)))
            .max_by_key(|m| m.timestamp)?;
        let playlist_id = latest.playlist_id;

        let mut playlist_matches: Vec<&SessionMatchResult> = self
            .matches
            .values()
            .filter(|m| m.playlist_id == playlist_id)
            .collect();
        playlist_matches.sort_by_key(|m| m.timestamp);

        let current_mmr = playlist_matches.iter().rev().find_map(|m| m.mmr);
        let delta_mmr: f64 = playlist_matches
            .iter()
            .filter_map(|m| Some(m.mmr? - m.prev_mmr?))
            .sum();

        Some(SessionPlaylistSummary {
            playlist_id,
            current_mmr,
            delta_mmr,
        })
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub enum PsynetEvent {
    AuthChanged(AuthStatus),
    SyncStarted,
    SyncFinished {
        downloaded: usize,
        skipped: usize,
        saved_guids: Vec<String>,
        errors: Vec<String>,
    },
    RecentReplaysUpdated(Vec<SyncedReplayRecord>),
    SessionMatchesObserved(Vec<SessionMatchResult>),
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    Win32(Win32Event),
    Stats(StatsEvent),
    Psynet(PsynetEvent),
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncMode {
    /// Wait briefly after a match ends then fetch (note: PsyNet kicks the in-game session with
    /// a "Duplicate Login" prompt if synced while Rocket League is open).
    AfterMatch,
    /// Only sync once Rocket League closes (recommended — zero "Duplicate Login" popups).
    #[default]
    QuietOnGameExit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplayDestinations {
    pub save_to_steam: bool,
    pub save_to_epic: bool,
}

impl Default for ReplayDestinations {
    fn default() -> Self {
        Self {
            // Rocket League reads DemosEpic on both Steam and Epic; saving to both creates duplicates.
            save_to_steam: false,
            save_to_epic: true,
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScrimSettings {
    pub enabled: bool,
    pub custom_dir: String,
    pub session_tag: String,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HudCorner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl HudCorner {
    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top Left",
            Self::TopRight => "Top Right",
            Self::BottomLeft => "Bottom Left",
            Self::BottomRight => "Bottom Right",
        }
    }
}

fn default_hud_opacity_pct() -> u8 {
    88
}

fn default_hud_scale_pct() -> u8 {
    100
}

/// Persistent user preferences stored in `%LOCALAPPDATA%\rl-overlay\settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub save_filter: AutoSaveFilter,
    #[serde(default)]
    pub session_filter: SessionFilter,
    pub sync_mode: SyncMode,
    pub destinations: ReplayDestinations,
    pub toggle_hotkey: ToggleHotkey,
    pub scrim: ScrimSettings,
    pub hud_corner: HudCorner,
    #[serde(default = "default_hud_opacity_pct")]
    pub hud_opacity_pct: u8,
    #[serde(default = "default_hud_scale_pct")]
    pub hud_scale_pct: u8,
    #[serde(default = "default_true")]
    pub show_status_badge: bool,
    #[serde(default = "default_true")]
    pub show_toasts: bool,
    #[serde(default = "default_true")]
    pub show_session_hud: bool,
    #[serde(default)]
    pub show_session_hud_at_zero: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            save_filter: AutoSaveFilter::default(),
            session_filter: SessionFilter::default(),
            sync_mode: SyncMode::default(),
            destinations: ReplayDestinations::default(),
            toggle_hotkey: ToggleHotkey::default(),
            scrim: ScrimSettings::default(),
            hud_corner: HudCorner::default(),
            hud_opacity_pct: default_hud_opacity_pct(),
            hud_scale_pct: default_hud_scale_pct(),
            show_status_badge: true,
            show_toasts: true,
            show_session_hud: true,
            show_session_hud_at_zero: false,
        }
    }
}

impl AppSettings {
    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("rl-overlay").join("settings.json")
    }

    pub fn load_or_default(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let part = path.with_extension("part");
        fs::write(&part, json.as_bytes())?;
        fs::rename(&part, path)?;
        Ok(())
    }
}

/// Returns candidate `My Games\Rocket League\TAGame` folders in priority order,
/// starting with Windows' Known Folder (`FOLDERID_Documents`) when provided,
/// followed by OneDrive and `USERPROFILE` fallbacks.
pub fn rocket_league_tagame_candidates(known_documents: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    let mut push_docs = |docs: PathBuf| {
        let tagame = docs.join("My Games").join("Rocket League").join("TAGame");
        let key = tagame.to_string_lossy().to_ascii_lowercase();
        if seen.insert(key) {
            out.push(tagame);
        }
    };

    if let Some(docs) = known_documents {
        push_docs(docs.to_path_buf());
    }

    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Some(base) = std::env::var_os(var) {
            push_docs(PathBuf::from(base).join("Documents"));
        }
    }

    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let profile = PathBuf::from(profile);
        push_docs(profile.join("Documents"));
        push_docs(profile.join("OneDrive").join("Documents"));
    }

    out
}

/// Picks the most active existing `TAGame` folder across candidate Documents roots.
/// Prefers the folder with the newest `Logs\Launch.log` (breaking ties by candidate priority,
/// so Windows' `FOLDERID_Documents` wins when no log exists yet).
pub fn discover_tagame_dir(known_documents: Option<&Path>) -> Option<PathBuf> {
    let existing: Vec<PathBuf> = rocket_league_tagame_candidates(known_documents)
        .into_iter()
        .filter(|p| p.exists())
        .collect();

    let newest_with_log = existing
        .iter()
        .enumerate()
        .filter_map(|(idx, dir)| {
            let mtime = fs::metadata(dir.join("Logs").join("Launch.log"))
                .and_then(|m| m.modified())
                .ok()?;
            Some((mtime, std::cmp::Reverse(idx), dir))
        })
        .max_by_key(|(mtime, rev_idx, _)| (*mtime, *rev_idx))
        .map(|(_, _, dir)| dir.clone());

    newest_with_log.or_else(|| existing.into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_settings_round_trip_and_partial_json_defaults() {
        let dir = std::env::temp_dir().join(format!("rl_overlay_cfg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");

        let custom = AppSettings {
            save_filter: AutoSaveFilter {
                casual: false,
                other_online: false,
                ..AutoSaveFilter::default()
            },
            session_filter: SessionFilter {
                competitive: true,
                casual: true,
                tournaments: false,
                private_matches: true,
                other_online: false,
            },
            sync_mode: SyncMode::QuietOnGameExit,
            destinations: ReplayDestinations {
                save_to_steam: false,
                save_to_epic: true,
            },
            toggle_hotkey: ToggleHotkey::F8,
            scrim: ScrimSettings {
                enabled: true,
                custom_dir: r"D:\Scrims".into(),
                session_tag: "vs_G2".into(),
            },
            hud_corner: HudCorner::BottomLeft,
            hud_opacity_pct: 75,
            hud_scale_pct: 120,
            show_status_badge: false,
            show_toasts: true,
            show_session_hud: true,
            show_session_hud_at_zero: true,
        };

        custom.save(&path).expect("settings save should succeed");
        let loaded = AppSettings::load_or_default(&path);
        assert_eq!(loaded, custom);

        // Partial/older settings JSON should cleanly fill defaults for missing fields.
        fs::write(&path, r#"{"sync_mode":"AfterMatch"}"#).unwrap();
        let partial = AppSettings::load_or_default(&path);
        assert_eq!(partial.sync_mode, SyncMode::AfterMatch);
        assert!(partial.save_filter.competitive);
        assert!(partial.session_filter.competitive);
        assert!(!partial.session_filter.casual);
        assert!(!partial.session_filter.private_matches);
        assert!(partial.show_status_badge);
        assert!(partial.show_toasts);
        assert!(partial.show_session_hud);
        assert!(!partial.show_session_hud_at_zero);
        assert!(!partial.scrim.enabled);
        assert_eq!(partial.hud_corner, HudCorner::TopLeft);
        assert_eq!(partial.hud_opacity_pct, 88);
        assert_eq!(partial.hud_scale_pct, 100);
        assert!(!partial.destinations.save_to_steam);
        assert!(partial.destinations.save_to_epic);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_tracker_filters_by_mode_and_sums_mmr_delta() {
        let mut tracker = SessionTracker::with_start_timestamp(1_000);

        // Before session start -> ignored.
        tracker.record(SessionMatchResult {
            match_guid: "OLD".into(),
            playlist_id: 11,
            timestamp: 900,
            won: true,
            mmr: Some(1400.0),
            prev_mmr: Some(1391.0),
        });

        // Offline match -> always ignored.
        tracker.record(SessionMatchResult {
            match_guid: "OFF".into(),
            playlist_id: 24,
            timestamp: 1_050,
            won: true,
            mmr: None,
            prev_mmr: None,
        });

        // Casual match during session.
        tracker.record(SessionMatchResult {
            match_guid: "CAS".into(),
            playlist_id: 2,
            timestamp: 1_100,
            won: true,
            mmr: Some(1500.0),
            prev_mmr: Some(1490.0),
        });

        // Private match during session.
        tracker.record(SessionMatchResult {
            match_guid: "PRIV".into(),
            playlist_id: 6,
            timestamp: 1_150,
            won: true,
            mmr: None,
            prev_mmr: None,
        });

        // Two Ranked 2v2 matches during session.
        tracker.record(SessionMatchResult {
            match_guid: "M1".into(),
            playlist_id: 11,
            timestamp: 1_200,
            won: true,
            mmr: Some(1410.0),
            prev_mmr: Some(1400.0),
        });
        tracker.record(SessionMatchResult {
            match_guid: "M2".into(),
            playlist_id: 11,
            timestamp: 1_500,
            won: false,
            mmr: Some(1402.0),
            prev_mmr: Some(1410.0),
        });

        // Default filter: Ranked only -> 1W 1L.
        let ranked_only = SessionFilter::default();
        assert_eq!(tracker.wins_losses(&ranked_only), (1, 1));
        assert_eq!(tracker.total_matches(&ranked_only), 2);
        let summary = tracker
            .last_playlist_summary(&ranked_only)
            .expect("should summarize 2v2");
        assert_eq!(summary.playlist_id, 11);
        assert_eq!(summary.current_mmr, Some(1402.0));
        assert!((summary.delta_mmr - 2.0).abs() < 1e-6);

        // Adding Casual + Private dynamically updates W-L to 3W 1L!
        let ranked_casual_private = SessionFilter {
            competitive: true,
            casual: true,
            private_matches: true,
            ..SessionFilter::default()
        };
        assert_eq!(tracker.wins_losses(&ranked_casual_private), (3, 1));
        assert_eq!(tracker.total_matches(&ranked_casual_private), 4);
    }
}
