use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rl_core::{ReplayDestinations, ScrimSettings, SyncedReplayRecord};
use serde::{Deserialize, Serialize};

const MAX_RECENT_REPLAYS: usize = 15;

pub fn is_scrim_playlist(playlist_id: Option<i32>) -> bool {
    matches!(playlist_id, Some(6 | 22))
}

pub fn resolve_scrim_base_dir(folders: &ReplayFolders, scrim: &ScrimSettings) -> Option<PathBuf> {
    let custom = scrim.custom_dir.trim();
    if !custom.is_empty() && !custom.starts_with(r"\\") && !custom.starts_with("//") {
        let p = PathBuf::from(custom);
        if p.is_absolute() {
            return Some(p);
        }
    }
    folders.tagame_dir.as_ref().map(|d| d.join("Scrims"))
}

/// Auto-discovered Rocket League replay directories for Steam (`Demos`) and Epic (`DemosEpic`).
#[derive(Debug, Clone, Default)]
pub struct ReplayFolders {
    pub tagame_dir: Option<PathBuf>,
    pub steam_demos: Option<PathBuf>,
    pub epic_demos: Option<PathBuf>,
}

impl ReplayFolders {
    pub fn discover() -> Self {
        Self::discover_with_documents(None)
    }

    pub fn discover_with_documents(known_documents: Option<&Path>) -> Self {
        let Some(tagame_dir) = rl_core::discover_tagame_dir(known_documents) else {
            return Self::default();
        };

        let steam = tagame_dir.join("Demos");
        let epic = tagame_dir.join("DemosEpic");

        Self {
            steam_demos: steam.exists().then_some(steam),
            epic_demos: epic.exists().then_some(epic),
            tagame_dir: Some(tagame_dir),
        }
    }

    /// Returns the concrete destination folders based on user preferences.
    /// Only writes to folders that already exist (or falls back to creating `DemosEpic` if neither exists).
    pub fn active_targets(&self, prefs: &ReplayDestinations) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if prefs.save_to_steam
            && let Some(p) = &self.steam_demos
        {
            out.push(p.clone());
        }
        if prefs.save_to_epic
            && let Some(p) = &self.epic_demos
        {
            out.push(p.clone());
        }
        // If Rocket League has never saved a replay before, neither Demos folder may exist yet.
        if out.is_empty()
            && let Some(tagame) = &self.tagame_dir
        {
            if prefs.save_to_epic {
                out.push(tagame.join("DemosEpic"));
            } else if prefs.save_to_steam {
                out.push(tagame.join("Demos"));
            }
        }
        out
    }
}

/// Persistent set of `MatchGuid`s already saved so we never re-download the same match,
/// alongside a short history of recently synced match metadata for display in the overlay UI.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ReplayIndex {
    saved_guids: HashSet<String>,
    #[serde(default)]
    recent: Vec<SyncedReplayRecord>,
    #[serde(skip)]
    path: PathBuf,
}

impl ReplayIndex {
    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("rl-overlay").join("saved_replays.json")
    }

    pub fn load_or_default(path: PathBuf) -> Self {
        let mut index = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<ReplayIndex>(&s).ok())
            .unwrap_or_default();
        index.path = path;
        index
    }

    pub fn is_saved(&self, match_guid: &str) -> bool {
        self.saved_guids.contains(&normalize_guid(match_guid))
    }

    pub fn mark_saved(&mut self, match_guid: &str) -> io::Result<()> {
        self.saved_guids.insert(normalize_guid(match_guid));
        self.save()
    }

    pub fn record_synced(&mut self, mut record: SyncedReplayRecord) -> io::Result<()> {
        let norm = normalize_guid(&record.match_guid);
        record.match_guid = norm.clone();
        self.saved_guids.insert(norm.clone());
        self.recent
            .retain(|r| normalize_guid(&r.match_guid) != norm);
        self.recent.push(record);
        self.recent.sort_by_key(|r| std::cmp::Reverse(r.timestamp));
        self.recent.truncate(MAX_RECENT_REPLAYS);
        self.save()
    }

    pub fn backfill_recent(&mut self, mut record: SyncedReplayRecord) -> bool {
        let norm = normalize_guid(&record.match_guid);
        if self
            .recent
            .iter()
            .any(|r| normalize_guid(&r.match_guid) == norm)
        {
            return false;
        }
        record.match_guid = norm;
        self.recent.push(record);
        self.recent.sort_by_key(|r| std::cmp::Reverse(r.timestamp));
        self.recent.truncate(MAX_RECENT_REPLAYS);
        true
    }

    pub fn recent_replays(&self) -> &[SyncedReplayRecord] {
        &self.recent
    }

    pub fn save(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        atomic_write(&self.path, json.as_bytes())
    }
}

pub fn normalize_guid(guid: &str) -> String {
    let norm: String = guid
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>()
        .to_uppercase();
    if is_windows_reserved_name(&norm) {
        format!("RL_{norm}")
    } else {
        norm
    }
}

fn is_windows_reserved_name(name: &str) -> bool {
    matches!(
        name,
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn replay_file_name(match_guid: &str) -> String {
    format!("{}.replay", normalize_guid(match_guid))
}

/// Writes `.replay` bytes atomically into every target directory so Rocket League
/// never reads a half-written file.
pub fn write_replay_to_targets(
    match_guid: &str,
    bytes: &[u8],
    targets: &[PathBuf],
) -> io::Result<Vec<PathBuf>> {
    let norm = normalize_guid(match_guid);
    if norm.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty match GUID after sanitization",
        ));
    }
    let file_name = format!("{norm}.replay");
    let mut written = Vec::new();

    for dir in targets {
        fs::create_dir_all(dir)?;
        let dest = dir.join(&file_name);
        if dest.exists() {
            continue;
        }
        atomic_write(&dest, bytes)?;
        written.push(dest);
    }

    Ok(written)
}

/// Writes an extra human-readable `.replay` copy for Private Matches / Custom Tournaments
/// inside `<base>/<YYYY-MM-DD>[_<tag>]/<HH-MM>_<Arena>_<score>.replay`.
pub fn write_scrim_copy(
    base_dir: &Path,
    session_tag: &str,
    record: &SyncedReplayRecord,
    utc_offset_secs: i64,
    bytes: &[u8],
) -> io::Result<PathBuf> {
    let (year, month, day, hour, minute) = unix_to_local_ymd_hm(record.timestamp, utc_offset_secs);
    let date_str = format!("{year:04}-{month:02}-{day:02}");
    let clean_tag = sanitize_path_token(session_tag);
    let subfolder = if clean_tag.is_empty() {
        date_str
    } else {
        format!("{date_str}_{clean_tag}")
    };

    let dir = base_dir.join(subfolder);
    fs::create_dir_all(&dir)?;

    let clean_map = sanitize_map_token(&record.map_name);
    let base_stem = format!(
        "{hour:02}-{minute:02}_{clean_map}_{}-{}",
        record.score.0, record.score.1
    );
    let mut dest = dir.join(format!("{base_stem}.replay"));
    if dest.exists() {
        let short_guid: String = normalize_guid(&record.match_guid).chars().take(6).collect();
        dest = dir.join(format!("{base_stem}_{short_guid}.replay"));
    }

    if !dest.exists() {
        atomic_write(&dest, bytes)?;
    }
    Ok(dest)
}

fn sanitize_path_token(raw: &str) -> String {
    let mut out = String::new();
    let mut last_underscore = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            out.push(ch);
            last_underscore = false;
        } else if (ch.is_whitespace() || ch == '_') && !last_underscore && !out.is_empty() {
            out.push('_');
            last_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

fn sanitize_map_token(raw: &str) -> String {
    let stripped = raw
        .strip_suffix("_P")
        .or_else(|| raw.strip_suffix("_p"))
        .unwrap_or(raw);
    let cleaned = sanitize_path_token(stripped);
    if cleaned.is_empty() {
        "Arena".to_string()
    } else {
        cleaned
    }
}

/// Converts a Unix timestamp (seconds) plus timezone offset (seconds) into `(Y, M, D, H, Min)`
/// using Howard Hinnant's civil-from-days algorithm (zero external crate dependencies).
fn unix_to_local_ymd_hm(timestamp_unix: i64, utc_offset_secs: i64) -> (i64, u32, u32, u32, u32) {
    let local = timestamp_unix.saturating_add(utc_offset_secs);
    let days = local.div_euclid(86_400);
    let secs_of_day = local.rem_euclid(86_400);
    let hour = (secs_of_day / 3_600) as u32;
    let minute = ((secs_of_day % 3_600) / 60) as u32;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = y + i64::from(m <= 2);

    (year, m, d, hour, minute)
}

fn atomic_write(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    let part = dest.with_extension("part");
    fs::write(&part, bytes)?;
    fs::rename(&part, dest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_atomically_and_deduplicates_across_steam_and_epic() {
        let root = std::env::temp_dir().join(format!("rl_overlay_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);

        let steam = root.join("Demos");
        let epic = root.join("DemosEpic");
        let index_path = root.join("saved_replays.json");

        let mut index = ReplayIndex::load_or_default(index_path.clone());
        let guid = "ab12-cd34-ef56";
        assert!(!index.is_saved(guid));

        let fake_replay = b"FAKE_RL_REPLAY_HEADER_BYTES";
        let written = write_replay_to_targets(guid, fake_replay, &[steam.clone(), epic.clone()])
            .expect("write should succeed");
        assert_eq!(written.len(), 2);
        assert!(steam.join("AB12-CD34-EF56.replay").exists());
        assert!(epic.join("AB12-CD34-EF56.replay").exists());

        index.mark_saved(guid).expect("index save should succeed");
        let reloaded = ReplayIndex::load_or_default(index_path);
        assert!(reloaded.is_saved("AB12-CD34-EF56"));

        // Second write should skip existing files cleanly.
        let second = write_replay_to_targets(guid, fake_replay, &[steam, epic]).unwrap();
        assert!(second.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn writes_readable_scrim_copy_with_tag_and_collision_suffix() {
        let root =
            std::env::temp_dir().join(format!("rl_overlay_scrim_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);

        // 2026-12-10 19:35:00 UTC -> 14:35 local at UTC-5 (-18000s)
        let ts = 1_796_931_300i64;
        let rec1 = SyncedReplayRecord {
            match_guid: "ABCDEF123456".into(),
            playlist_id: Some(6),
            map_name: "Mannfield_P".into(),
            score: (3, 2),
            timestamp: ts,
        };
        let first = write_scrim_copy(&root, "vs Team X!", &rec1, -18_000, b"REPLAY_ONE")
            .expect("first scrim write should succeed");
        assert!(first.ends_with(r"2026-12-10_vs_Team_X\14-35_Mannfield_3-2.replay"));
        assert!(first.exists());

        // Second match in the same minute with same arena/score gets a short GUID suffix.
        let rec2 = SyncedReplayRecord {
            match_guid: "998877665544".into(),
            playlist_id: Some(6),
            map_name: "Mannfield_P".into(),
            score: (3, 2),
            timestamp: ts,
        };
        let second = write_scrim_copy(&root, "vs Team X!", &rec2, -18_000, b"REPLAY_TWO")
            .expect("second scrim write should succeed");
        assert!(second.ends_with(r"2026-12-10_vs_Team_X\14-35_Mannfield_3-2_998877.replay"));
        assert!(second.exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn guards_empty_and_reserved_windows_guids() {
        assert_eq!(normalize_guid("../con"), "RL_CON");
        assert_eq!(normalize_guid("nul"), "RL_NUL");
        assert_eq!(normalize_guid("...///"), "");

        let err = write_replay_to_targets("...///", b"data", &[PathBuf::from(".")]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
}
