use std::fs;
use std::path::Path;

use rl_core::{AuthStatus, DeviceLoginPrompt};
use rlru::auth::{AuthManager, EosTokenResponse};
use rlru::paths::AppPaths;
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
    let eos = auth
        .restore_or_refresh()
        .await
        .map_err(|e| {
            PsynetError::Other(format!(
                "Epic session refresh failed (try signing in again): {e}"
            ))
        })?;

    let account_id = effective_account_id(&eos);
    let entries = crate::client::fetch_match_history(
        http,
        account_id,
        eos.access_token.expose_secret(),
        known_documents,
    )
    .await?;

    Ok(entries
        .into_iter()
        .map(|entry| RemoteMatchReplay {
            match_guid: entry.match_info.match_guid,
            replay_url: entry.replay_url,
            playlist_id: Some(entry.match_info.playlist as i32),
            map_name: entry.match_info.map_name,
            score: (
                entry.match_info.team0_score as i32,
                entry.match_info.team1_score as i32,
            ),
            timestamp: entry.match_info.record_start_timestamp,
        })
        .collect())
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
}