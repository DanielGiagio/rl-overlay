use rl_core::{AuthStatus, DeviceLoginPrompt};
use rlru::auth::{AuthManager, EosTokenResponse};
use rlru::paths::AppPaths;
use secrecy::ExposeSecret;

use crate::RemoteMatchReplay;

const DEFAULT_ACCOUNT_SLOT: u32 = 1;

fn auth_manager() -> Result<AuthManager, String> {
    let paths = AppPaths::discover().map_err(|e| format!("failed to resolve auth paths: {e}"))?;
    Ok(AuthManager::new(&paths, DEFAULT_ACCOUNT_SLOT))
}

fn effective_account_id(eos: &EosTokenResponse) -> &str {
    if !eos.selected_account_id.is_empty() {
        &eos.selected_account_id
    } else {
        &eos.account_id
    }
}

pub fn check_saved_login() -> AuthStatus {
    match auth_manager().and_then(|am| {
        am.has_saved_login()
            .map_err(|e| format!("failed to read saved login: {e}"))
    }) {
        Ok(true) => AuthStatus::SignedIn {
            account_label: "Saved Epic Session".into(),
        },
        Ok(false) => AuthStatus::SignedOut,
        Err(err) => AuthStatus::Error(err),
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
) -> Result<Vec<RemoteMatchReplay>, String> {
    let auth = auth_manager()?;
    let eos = auth
        .restore_or_refresh()
        .await
        .map_err(|e| format!("Epic session refresh failed (try signing in again): {e}"))?;

    let account_id = effective_account_id(&eos);
    let entries = crate::client::fetch_match_history(
        http,
        account_id,
        eos.access_token.expose_secret(),
    )
    .await?;

    Ok(entries
        .into_iter()
        .map(|entry| RemoteMatchReplay {
            match_guid: entry.match_info.match_guid,
            replay_url: entry.replay_url,
            playlist_id: Some(entry.match_info.playlist as i32),
        })
        .collect())
}