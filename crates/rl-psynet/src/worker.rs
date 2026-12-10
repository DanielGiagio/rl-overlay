use std::path::{Path, PathBuf};
use std::time::Duration;

use rl_core::{
    AppSettings, AuthStatus, AutoSaveFilter, PsynetCommand, PsynetEvent, ReplayDestinations,
    ScrimSettings, SyncMode,
};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

use crate::storage::{ReplayFolders, ReplayIndex, resolve_scrim_base_dir};
use crate::{build_http_client, epic, sync_replays};

const AFTER_MATCH_DELAY: Duration = Duration::from_secs(15);
const GAME_EXIT_DELAY: Duration = Duration::from_secs(3);
const GAME_LAUNCH_RETRY_DELAY: Duration = Duration::from_secs(5);
const LOGIN_BAN_COOLDOWN: Duration = Duration::from_secs(10 * 60);
const MIN_MANUAL_SYNC_GAP: Duration = Duration::from_secs(3);

fn schedule_after_cooldown(desired: Instant, ban_until: Option<Instant>) -> Instant {
    match ban_until {
        Some(until) if until > desired => until,
        _ => desired,
    }
}

pub async fn run_psynet_worker(
    known_documents: Option<PathBuf>,
    initial_settings: AppSettings,
    local_utc_offset_secs: i64,
    mut cmd_rx: UnboundedReceiver<PsynetCommand>,
    on_event: impl Fn(PsynetEvent) + Send + Sync + 'static,
) {
    let client = match build_http_client() {
        Ok(c) => c,
        Err(err) => {
            on_event(PsynetEvent::AuthChanged(AuthStatus::Error(err)));
            return;
        }
    };

    let mut folders = ReplayFolders::discover_with_documents(known_documents.as_deref());
    let mut index = ReplayIndex::load_or_default(ReplayIndex::default_path());
    let mut destinations = initial_settings.destinations;
    let mut sync_mode = initial_settings.sync_mode;
    let mut save_filter = initial_settings.save_filter;
    let mut scrim = initial_settings.scrim;
    let mut has_pending_matches = false;
    let mut waiting_for_game_update = false;
    let mut login_ban_until: Option<Instant> = None;
    let mut last_sync_finished: Option<Instant> = None;
    let mut scheduled_sync: Option<Instant> = None;

    let initial_auth = epic::check_saved_login();
    let mut is_signed_in = matches!(initial_auth, AuthStatus::SignedIn { .. });
    on_event(PsynetEvent::AuthChanged(initial_auth));
    on_event(PsynetEvent::RecentReplaysUpdated(
        index.recent_replays().to_vec(),
    ));

    let on_event = std::sync::Arc::new(on_event);

    loop {
        tokio::select! {
            maybe_cmd = cmd_rx.recv() => {
                let Some(cmd) = maybe_cmd else { break };

                match cmd {
                    PsynetCommand::UpdateDestinations(next) => {
                        destinations = next;
                    }
                    PsynetCommand::UpdateSyncMode(next) => {
                        sync_mode = next;
                        if sync_mode == SyncMode::QuietOnGameExit {
                            scheduled_sync = None;
                        }
                    }
                    PsynetCommand::UpdateFilter(next) => {
                        save_filter = next;
                    }
                    PsynetCommand::UpdateScrim(next) => {
                        scrim = next;
                    }
                    PsynetCommand::MarkSavedLocally(guid) => {
                        if !guid.is_empty() {
                            let _ = index.mark_saved(&guid);
                        }
                    }
                    PsynetCommand::NotifyMatchQueued => {
                        has_pending_matches = true;
                        if is_signed_in && sync_mode == SyncMode::AfterMatch {
                            scheduled_sync = Some(schedule_after_cooldown(
                                Instant::now() + AFTER_MATCH_DELAY,
                                login_ban_until,
                            ));
                        }
                    }
                    PsynetCommand::NotifyGameLaunched => {
                        folders = ReplayFolders::discover_with_documents(known_documents.as_deref());
                        if is_signed_in && waiting_for_game_update {
                            scheduled_sync = Some(schedule_after_cooldown(
                                Instant::now() + GAME_LAUNCH_RETRY_DELAY,
                                login_ban_until,
                            ));
                        }
                    }
                    PsynetCommand::NotifyGameExited => {
                        if is_signed_in && (has_pending_matches || waiting_for_game_update) {
                            scheduled_sync = Some(schedule_after_cooldown(
                                Instant::now() + GAME_EXIT_DELAY,
                                login_ban_until,
                            ));
                        }
                    }
                    PsynetCommand::StartDeviceLogin => {
                        let prompt_cb = std::sync::Arc::clone(&on_event);
                        match epic::run_device_login(move |prompt| {
                            prompt_cb(PsynetEvent::AuthChanged(AuthStatus::WaitingForBrowser(prompt)));
                        }).await {
                            Ok(account_label) => {
                                is_signed_in = true;
                                on_event(PsynetEvent::AuthChanged(AuthStatus::SignedIn { account_label }));
                            }
                            Err(err) => {
                                is_signed_in = false;
                                on_event(PsynetEvent::AuthChanged(AuthStatus::Error(err)));
                            }
                        }
                    }
                    PsynetCommand::SignOut => {
                        let _ = epic::sign_out();
                        is_signed_in = false;
                        waiting_for_game_update = false;
                        login_ban_until = None;
                        last_sync_finished = None;
                        scheduled_sync = None;
                        on_event(PsynetEvent::AuthChanged(AuthStatus::SignedOut));
                    }
                    PsynetCommand::SyncNow => {
                        if !is_signed_in {
                            on_event(PsynetEvent::SyncFinished {
                                downloaded: 0,
                                skipped: 0,
                                errors: vec!["Sign in with Epic first.".into()],
                            });
                            continue;
                        }
                        let now = Instant::now();
                        if let Some(until) = login_ban_until {
                            if now < until {
                                let mins = (until - now).as_secs().div_ceil(60).max(1);
                                on_event(PsynetEvent::SyncFinished {
                                    downloaded: 0,
                                    skipped: 0,
                                    errors: vec![format!(
                                        "PsyNet login cooldown active — try again in about {mins} min."
                                    )],
                                });
                                continue;
                            }
                            login_ban_until = None;
                        }
                        if let Some(last) = last_sync_finished
                            && now.saturating_duration_since(last) < MIN_MANUAL_SYNC_GAP
                        {
                            on_event(PsynetEvent::SyncFinished {
                                downloaded: 0,
                                skipped: 0,
                                errors: vec![
                                    "Just synced — wait a few seconds before syncing again.".into(),
                                ],
                            });
                            continue;
                        }

                        scheduled_sync = None;
                        execute_sync(
                            &client,
                            known_documents.as_deref(),
                            &folders,
                            &destinations,
                            &save_filter,
                            &scrim,
                            local_utc_offset_secs,
                            &mut index,
                            &mut has_pending_matches,
                            &mut waiting_for_game_update,
                            &mut login_ban_until,
                            &mut scheduled_sync,
                            &*on_event,
                        )
                        .await;
                        last_sync_finished = Some(Instant::now());
                    }
                }
            }
            _ = async {
                match scheduled_sync {
                    Some(deadline) => tokio::time::sleep_until(deadline).await,
                    None => std::future::pending::<()>().await,
                }
            } => {
                scheduled_sync = None;
                if is_signed_in {
                    let now = Instant::now();
                    if let Some(until) = login_ban_until {
                        if now < until {
                            scheduled_sync = Some(until);
                            continue;
                        }
                        login_ban_until = None;
                    }
                    execute_sync(
                        &client,
                        known_documents.as_deref(),
                        &folders,
                        &destinations,
                        &save_filter,
                        &scrim,
                        local_utc_offset_secs,
                        &mut index,
                        &mut has_pending_matches,
                        &mut waiting_for_game_update,
                        &mut login_ban_until,
                        &mut scheduled_sync,
                        &*on_event,
                    )
                    .await;
                    last_sync_finished = Some(Instant::now());
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_sync(
    client: &reqwest::Client,
    known_documents: Option<&Path>,
    folders: &ReplayFolders,
    destinations: &ReplayDestinations,
    save_filter: &AutoSaveFilter,
    scrim: &ScrimSettings,
    local_utc_offset_secs: i64,
    index: &mut ReplayIndex,
    has_pending_matches: &mut bool,
    waiting_for_game_update: &mut bool,
    login_ban_until: &mut Option<Instant>,
    scheduled_sync: &mut Option<Instant>,
    on_event: &(dyn Fn(PsynetEvent) + Send + Sync),
) {
    on_event(PsynetEvent::SyncStarted);

    let targets = folders.active_targets(destinations);
    let scrim_base = resolve_scrim_base_dir(folders, scrim);
    match epic::fetch_recent_matches(client, known_documents).await {
        Ok(matches) => {
            *waiting_for_game_update = false;
            *login_ban_until = None;
            let session_results: Vec<_> = matches
                .iter()
                .filter_map(|m| m.session_result.clone())
                .collect();
            if !session_results.is_empty() {
                on_event(PsynetEvent::SessionMatchesObserved(session_results));
            }
            let summary = sync_replays(
                client,
                &matches,
                &targets,
                save_filter,
                scrim,
                scrim_base.as_deref(),
                local_utc_offset_secs,
                index,
            )
            .await;
            if summary.failed.is_empty() {
                *has_pending_matches = false;
            }
            on_event(PsynetEvent::RecentReplaysUpdated(
                index.recent_replays().to_vec(),
            ));
            let errors = summary
                .failed
                .into_iter()
                .map(|(id, msg)| format!("{id}: {msg}"))
                .collect();
            on_event(PsynetEvent::SyncFinished {
                downloaded: summary.downloaded,
                skipped: summary.skipped_existing,
                errors,
            });
        }
        Err(err) => {
            if err.is_build_not_found() {
                *waiting_for_game_update = true;
            } else if err.is_login_banned() {
                let until = Instant::now() + LOGIN_BAN_COOLDOWN;
                *login_ban_until = Some(until);
                if *has_pending_matches {
                    *scheduled_sync = Some(until);
                }
            }
            on_event(PsynetEvent::SyncFinished {
                downloaded: 0,
                skipped: 0,
                errors: vec![err.user_message()],
            });
        }
    }
}
