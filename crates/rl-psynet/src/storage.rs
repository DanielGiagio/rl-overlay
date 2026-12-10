use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rl_core::{ReplayDestinations, SyncedReplayRecord};
use serde::{Deserialize, Serialize};

const MAX_RECENT_REPLAYS: usize = 15;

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
        self.recent.retain(|r| normalize_guid(&r.match_guid) != norm);
        self.recent.push(record);
        self.recent.sort_by_key(|r| std::cmp::Reverse(r.timestamp));
        self.recent.truncate(MAX_RECENT_REPLAYS);
        self.save()
    }

    pub fn backfill_recent(&mut self, mut record: SyncedReplayRecord) -> bool {
        let norm = normalize_guid(&record.match_guid);
        if self.recent.iter().any(|r| normalize_guid(&r.match_guid) == norm) {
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
    guid.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>()
        .to_uppercase()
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
    let file_name = replay_file_name(match_guid);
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
}