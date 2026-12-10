pub mod client;
pub mod epic;
pub mod storage;
pub mod worker;

use std::path::PathBuf;
use std::time::Duration;

use reqwest::Client;
use storage::{ReplayIndex, write_replay_to_targets};

/// A match record returned by PsyNet's `Matches/GetMatchHistory v1`.
#[derive(Debug, Clone)]
pub struct RemoteMatchReplay {
    pub match_guid: String,
    pub replay_url: String,
    pub playlist_id: Option<i32>,
}

#[derive(Debug, Default, Clone)]
pub struct SyncSummary {
    pub downloaded: usize,
    pub skipped_existing: usize,
    pub failed: Vec<(String, String)>,
}

pub fn build_http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))
}

pub async fn download_replay_bytes(client: &Client, url: &str) -> Result<Vec<u8>, String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("network error: {e}"))?
        .error_for_status()
        .map_err(|e| format!("HTTP error: {e}"))?;

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("read body failed: {e}"))?;

    if bytes.is_empty() {
        return Err("empty replay response".into());
    }
    Ok(bytes.to_vec())
}

/// Downloads all unsaved matches from PsyNet history into the configured `Demos` / `DemosEpic` folders.
pub async fn sync_replays(
    client: &Client,
    matches: &[RemoteMatchReplay],
    targets: &[PathBuf],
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

    for entry in matches {
        if entry.match_guid.is_empty() || entry.replay_url.is_empty() {
            continue;
        }
        if index.is_saved(&entry.match_guid) {
            summary.skipped_existing += 1;
            continue;
        }

        match download_replay_bytes(client, &entry.replay_url).await {
            Ok(bytes) => match write_replay_to_targets(&entry.match_guid, &bytes, targets) {
                Ok(_) => {
                    if let Err(err) = index.mark_saved(&entry.match_guid) {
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

    summary
}