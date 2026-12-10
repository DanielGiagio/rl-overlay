use std::fs;
use std::path::Path;

use rl_core::{
    AuthStatus, DeviceLoginPrompt, PlaylistCategory, SessionMatchResult, classify_playlist,
};
use rlru::auth::{AuthManager, EosTokenResponse};
use rlru::paths::AppPaths;
use rlru::psynet::MatchEntry;
use secrecy::ExposeSecret;

use crate::RemoteMatchReplay;
use crate::client::PsynetError;

const DEFAULT_ACCOUNT_SLOT: u32 = 1;

fn auth_manager() -> Result<AuthManager, String> {
    let paths = AppPaths::discover().map_err(|e| format!("failed to resolve auth paths: {e}"))?;
    Ok(AuthManager::new(&paths, DEFAULT_ACCOUNT_SLOT))
}

fn has_non_empty_file(path: &Path) -> bool {
    fs::read_to_string(path)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

fn has_saved_tokens_in_dir(tokens_dir: &Path, account_slot: u32) -> bool {
    let egs = tokens_dir.join(format!("account-{account_slot}-egs.refresh"));
    let eos = tokens_dir.join(format!("account-{account_slot}-eos.refresh"));
    has_non_empty_file(&egs) || has_non_empty_file(&eos)
}

fn effective_account_id(eos: &EosTokenResponse) -> &str {
    if !eos.selected_account_id.is_empty() {
        &eos.selected_account_id
    } else {
        &eos.account_id
    }
}

pub fn check_saved_login() -> AuthStatus {
    let paths = match AppPaths::discover() {
        Ok(p) => p,
        Err(err) => return AuthStatus::Error(format!("failed to resolve auth paths: {err}")),
    };

    // rlru's AuthManager::has_saved_login() only checks the EGS refresh token,
    // whereas device-code logins persist the EOS refresh token (account-1-eos.refresh).
    // Check both so device logins stay signed in across app restarts.
    let am = AuthManager::new(&paths, DEFAULT_ACCOUNT_SLOT);
    let has_egs = am.has_saved_login().unwrap_or(false);
    let has_any = has_egs || has_saved_tokens_in_dir(&paths.tokens_dir(), DEFAULT_ACCOUNT_SLOT);

    if has_any {
        AuthStatus::SignedIn {
            account_label: "Saved Epic Session".into(),
        }
    } else {
        AuthStatus::SignedOut
    }
}

pub async fn run_device_login(
    on_prompt: impl Fn(DeviceLoginPrompt) + Send + Sync + 'static,
) -> Result<String, String> {
    let auth = auth_manager()?;
    let device = auth
        .begin_device_auth()
        .await
        .map_err(|e| format!("Epic device login failed to start: {e}"))?;

    on_prompt(DeviceLoginPrompt {
        verification_url: device.verification_uri.clone(),
        user_code: device.user_code.clone(),
    });

    let eos = auth
        .wait_for_device_auth(&device)
        .await
        .map_err(|e| format!("Epic login did not complete: {e}"))?;

    let acct = effective_account_id(&eos);
    let short: String = acct.chars().take(8).collect();
    Ok(format!("Epic ({short}…)"))
}

pub fn sign_out() -> Result<(), String> {
    let auth = auth_manager()?;
    auth.clear()
        .map_err(|e| format!("failed to clear saved login: {e}"))
}

pub async fn fetch_recent_matches(
    http: &reqwest::Client,
    known_documents: Option<&Path>,
) -> Result<Vec<RemoteMatchReplay>, PsynetError> {
    let auth = auth_manager().map_err(PsynetError::Other)?;
    let eos = auth.restore_or_refresh().await.map_err(|e| {
        PsynetError::Other(format!(
            "Epic session refresh failed (try signing in again): {e}"
        ))
    })?;

    let account_id = effective_account_id(&eos);
    let primary_player_id = crate::client::discover_primary_player_id(known_documents);
    let entries = crate::client::fetch_match_history(
        http,
        account_id,
        eos.access_token.expose_secret(),
        known_documents,
    )
    .await?;

    Ok(entries
        .into_iter()
        .map(|entry| {
            let session_result =
                extract_session_result(&entry, account_id, primary_player_id.as_deref());
            RemoteMatchReplay {
                match_guid: entry.match_info.match_guid,
                replay_url: entry.replay_url,
                playlist_id: Some(entry.match_info.playlist as i32),
                map_name: entry.match_info.map_name,
                score: (
                    entry.match_info.team0_score as i32,
                    entry.match_info.team1_score as i32,
                ),
                timestamp: entry.match_info.record_start_timestamp,
                session_result,
            }
        })
        .collect())
}

fn extract_session_result(
    entry: &MatchEntry,
    epic_account_id: &str,
    primary_player_id: Option<&str>,
) -> Option<SessionMatchResult> {
    let playlist_id = entry.match_info.playlist as i32;
    if classify_playlist(playlist_id) == PlaylistCategory::Offline {
        return None;
    }

    let epic_full = format!("Epic|{epic_account_id}|0");
    let player = entry
        .match_info
        .players
        .iter()
        .find(|p| primary_player_id.is_some_and(|id| p.player_id.eq_ignore_ascii_case(id)))
        .or_else(|| {
            entry
                .match_info
                .players
                .iter()
                .find(|p| p.player_id.eq_ignore_ascii_case(&epic_full))
        })
        .or_else(|| {
            entry
                .match_info
                .players
                .iter()
                .find(|p| !epic_account_id.is_empty() && p.player_id.contains(epic_account_id))
        })?;

    let t0 = entry.match_info.team0_score;
    let t1 = entry.match_info.team1_score;
    let won = if t0 != t1 {
        if player.last_team == 0 {
            t0 > t1
        } else {
            t1 > t0
        }
    } else if player.skills.valid && (player.skills.mu - player.skills.prev_mu).abs() > 1e-6 {
        // Tied forfeit or abandon (e.g. 0-0 / 1-1): determine outcome from PsyNet MMR delta.
        player.skills.mu > player.skills.prev_mu
    } else {
        return None;
    };

    let (mmr, prev_mmr) = if player.skills.valid {
        (Some(player.skills.mmr()), Some(player.skills.prev_mmr()))
    } else {
        (None, None)
    };

    Some(SessionMatchResult {
        match_guid: entry.match_info.match_guid.clone(),
        playlist_id,
        timestamp: entry.match_info.record_start_timestamp,
        won,
        mmr,
        prev_mmr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_saved_eos_device_login_token() {
        let dir = std::env::temp_dir().join(format!("rl_overlay_epic_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        assert!(!has_saved_tokens_in_dir(&dir, 1));

        let eos = dir.join("account-1-eos.refresh");
        fs::write(&eos, "   \n").unwrap();
        assert!(!has_saved_tokens_in_dir(&dir, 1));

        fs::write(&eos, "sample-refresh-token\n").unwrap();
        assert!(has_saved_tokens_in_dir(&dir, 1));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn infers_tied_forfeit_outcome_from_mmr_delta() {
        use rlru::psynet::{Match, MatchPlayer, MatchSkills};

        let entry = MatchEntry {
            match_info: Match {
                match_guid: "TIE-FF-1".into(),
                record_start_timestamp: 2_000,
                map_name: "Stadium_P".into(),
                playlist: 11,
                team0_score: 1,
                team1_score: 1,
                players: vec![MatchPlayer {
                    player_id: "Epic|acct123|0".into(),
                    last_team: 0,
                    skills: MatchSkills {
                        mu: 49.5,
                        prev_mu: 50.0,
                        valid: true,
                        ..Default::default()
                    },
                    ..Default::default()
                }],
            },
            replay_url: String::new(),
        };

        let res = extract_session_result(&entry, "acct123", None)
            .expect("should infer loss on tied forfeit from negative MMR delta");
        assert!(!res.won);
        assert_eq!(res.match_guid, "TIE-FF-1");
    }
}
