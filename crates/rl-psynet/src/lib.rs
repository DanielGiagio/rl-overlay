pub mod client;
pub mod epic;
pub mod storage;
pub mod worker;

use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Client;
use rl_core::{
    AutoSaveFilter, PlaylistCategory, ScrimSettings, SessionMatchResult, SyncedReplayRecord,
    classify_playlist,
};
use storage::{ReplayIndex, is_scrim_playlist, write_replay_to_targets, write_scrim_copy};

/// A match record returned by PsyNet's `Matches/GetMatchHistory v1`.
#[derive(Debug, Clone)]
pub struct RemoteMatchReplay {
    pub match_guid: String,
    pub replay_url: String,
    pub playlist_id: Option<i32>,
    pub map_name: String,
    pub score: (i32, i32),
    pub timestamp: i64,
    pub session_result: Option<SessionMatchResult>,
}

#[derive(Debug, Default, Clone)]
pub struct SyncSummary {
    pub downloaded: usize,
    pub skipped_existing: usize,
    pub skipped_filtered: usize,
    pub failed: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchSyncDecision {
    Download,
    SkipEmpty,
    SkipAlreadySaved,
    SkipFiltered,
}

pub fn decide_match_sync(
    entry: &RemoteMatchReplay,
    filter: &AutoSaveFilter,
    index: &ReplayIndex,
) -> MatchSyncDecision {
    if entry.match_guid.is_empty() || entry.replay_url.is_empty() {
        return MatchSyncDecision::SkipEmpty;
    }
    if index.is_saved(&entry.match_guid) {
        return MatchSyncDecision::SkipAlreadySaved;
    }
    if let Some(pid) = entry.playlist_id {
        let category = classify_playlist(pid);
        if category == PlaylistCategory::Offline || !filter.allows(category) {
            return MatchSyncDecision::SkipFiltered;
        }
    }
    MatchSyncDecision::Download
}

const MAX_REPLAY_BYTES: usize = 16 * 1024 * 1024;

pub fn is_valid_replay_download_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty()
        || url.len() > 2048
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    !host.is_empty()
        && host != "localhost"
        && host != "127.0.0.1"
        && host != "::1"
        && !host.starts_with('[')
}

pub fn build_http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))
}

pub async fn download_replay_bytes(client: &Client, url: &str) -> Result<Vec<u8>, String> {
    if !is_valid_replay_download_url(url) {
        return Err("refused invalid or non-HTTPS replay download URL".into());
    }

    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("network error: {e}"))?
        .error_for_status()
        .map_err(|e| format!("HTTP error: {e}"))?;

    if resp
        .content_length()
        .is_some_and(|len| len > MAX_REPLAY_BYTES as u64)
    {
        return Err("replay response exceeds 16 MB safety limit".into());
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("read body failed: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_REPLAY_BYTES {
            return Err("replay response exceeds 16 MB safety limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }

    if bytes.is_empty() {
        return Err("empty replay response".into());
    }
    Ok(bytes)
}

/// Downloads all unsaved matches allowed by `filter` from PsyNet history into the configured
/// `Demos` / `DemosEpic` folders, plus an optional human-readable Scrim copy for Private Matches
/// and Custom Tournaments when `scrim.enabled` is true.
#[allow(clippy::too_many_arguments)]
pub async fn sync_replays(
    client: &Client,
    matches: &[RemoteMatchReplay],
    targets: &[PathBuf],
    filter: &AutoSaveFilter,
    scrim: &ScrimSettings,
    scrim_base_dir: Option<&Path>,
    utc_offset_secs: i64,
    index: &mut ReplayIndex,
) -> SyncSummary {
    let mut summary = SyncSummary::default();

    if targets.is_empty() {
        summary.failed.push((
            "storage".into(),
            "No Demos or DemosEpic destination folder found".into(),
        ));
        return summary;
    }

    let mut backfilled = false;
    for entry in matches {
        match decide_match_sync(entry, filter, index) {
            MatchSyncDecision::SkipEmpty => continue,
            MatchSyncDecision::SkipAlreadySaved => {
                summary.skipped_existing += 1;
                backfilled |= index.backfill_recent(SyncedReplayRecord {
                    match_guid: entry.match_guid.clone(),
                    playlist_id: entry.playlist_id,
                    map_name: entry.map_name.clone(),
                    score: entry.score,
                    timestamp: entry.timestamp,
                });
                continue;
            }
            MatchSyncDecision::SkipFiltered => {
                summary.skipped_filtered += 1;
                continue;
            }
            MatchSyncDecision::Download => {}
        }

        match download_replay_bytes(client, &entry.replay_url).await {
            Ok(bytes) => match write_replay_to_targets(&entry.match_guid, &bytes, targets) {
                Ok(_) => {
                    let record = SyncedReplayRecord {
                        match_guid: entry.match_guid.clone(),
                        playlist_id: entry.playlist_id,
                        map_name: entry.map_name.clone(),
                        score: entry.score,
                        timestamp: entry.timestamp,
                    };
                    if scrim.enabled
                        && is_scrim_playlist(entry.playlist_id)
                        && let Some(scrim_dir) = scrim_base_dir
                        && let Err(err) = write_scrim_copy(
                            scrim_dir,
                            &scrim.session_tag,
                            &record,
                            utc_offset_secs,
                            &bytes,
                        )
                    {
                        summary
                            .failed
                            .push((entry.match_guid.clone(), format!("scrim copy error: {err}")));
                    }

                    if let Err(err) = index.record_synced(record) {
                        summary
                            .failed
                            .push((entry.match_guid.clone(), format!("index save error: {err}")));
                    } else {
                        summary.downloaded += 1;
                    }
                }
                Err(err) => {
                    summary
                        .failed
                        .push((entry.match_guid.clone(), format!("disk write error: {err}")));
                }
            },
            Err(err) => {
                summary.failed.push((entry.match_guid.clone(), err));
            }
        }
    }

    if backfilled {
        let _ = index.save();
    }

    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn honors_auto_save_filter_and_saved_index() {
        let dir =
            std::env::temp_dir().join(format!("rl_overlay_filter_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut index = ReplayIndex::load_or_default(dir.join("index.json"));
        index.mark_saved("SAVED-1").unwrap();

        let filter = AutoSaveFilter {
            casual: false,
            competitive: true,
            ..AutoSaveFilter::default()
        };

        let ranked = RemoteMatchReplay {
            match_guid: "RANKED-1".into(),
            replay_url: "https://example.invalid/ranked.replay".into(),
            playlist_id: Some(11),
            map_name: "Stadium_P".into(),
            score: (3, 1),
            timestamp: 100,
            session_result: None,
        };
        let casual = RemoteMatchReplay {
            match_guid: "CASUAL-1".into(),
            replay_url: "https://example.invalid/casual.replay".into(),
            playlist_id: Some(2),
            map_name: "Park_P".into(),
            score: (2, 2),
            timestamp: 101,
            session_result: None,
        };
        let already_saved = RemoteMatchReplay {
            match_guid: "saved-1".into(),
            replay_url: "https://example.invalid/saved.replay".into(),
            playlist_id: Some(11),
            map_name: "UtopiaStadium_P".into(),
            score: (1, 0),
            timestamp: 102,
            session_result: None,
        };

        assert_eq!(
            decide_match_sync(&ranked, &filter, &index),
            MatchSyncDecision::Download
        );
        assert_eq!(
            decide_match_sync(&casual, &filter, &index),
            MatchSyncDecision::SkipFiltered
        );
        assert_eq!(
            decide_match_sync(&already_saved, &filter, &index),
            MatchSyncDecision::SkipAlreadySaved
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replay_download_url_validator_enforces_https() {
        assert!(is_valid_replay_download_url(
            "https://replays.psynet.gg/abc123.replay"
        ));
        assert!(!is_valid_replay_download_url(
            "http://replays.psynet.gg/abc123.replay"
        ));
        assert!(!is_valid_replay_download_url(
            "https://127.0.0.1/abc123.replay"
        ));
        assert!(!is_valid_replay_download_url(
            "https://localhost/abc123.replay"
        ));
        assert!(!is_valid_replay_download_url(
            "https://user:pass@replays.psynet.gg/abc123.replay"
        ));
    }
}
