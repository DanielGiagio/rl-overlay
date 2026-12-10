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

#[derive(Debug, Clone, PartialEq, Eq)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchSnapshot {
    pub match_guid: String,
    pub playlist_id: Option<i32>,
    pub arena: Option<String>,
    pub score: (i32, i32),
    pub is_replay: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatsEvent {
    Connected,
    Disconnected,
    MatchCreated { match_guid: String },
    MatchStateUpdated(MatchSnapshot),
    MatchEnded { match_guid: String, winner_team: i32 },
    MatchDestroyed { match_guid: String },
    ReplaySavedLocally { match_guid: String, file_name: String },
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
    NotifyMatchQueued,
    NotifyGameExited,
}

#[derive(Debug, Clone)]
pub enum PsynetEvent {
    AuthChanged(AuthStatus),
    SyncStarted,
    SyncFinished {
        downloaded: usize,
        skipped: usize,
        errors: Vec<String>,
    },
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    Win32(Win32Event),
    Stats(StatsEvent),
    Psynet(PsynetEvent),
}

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncMode {
    /// Wait briefly after a match ends (gives PsyNet time to finalize the replay) then fetch.
    AfterMatch,
    /// Only sync once Rocket League closes (zero risk of the in-menu "reconnect to Epic" popup).
    QuietOnGameExit,
}

impl Default for SyncMode {
    fn default() -> Self {
        Self::AfterMatch
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayDestinations {
    pub save_to_steam: bool,
    pub save_to_epic: bool,
}

impl Default for ReplayDestinations {
    fn default() -> Self {
        Self {
            save_to_steam: true,
            save_to_epic: true,
        }
    }
}