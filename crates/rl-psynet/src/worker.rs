use std::path::{Path, PathBuf};
use std::time::Duration;

use rl_core::{AuthStatus, PsynetCommand, PsynetEvent, ReplayDestinations, SyncMode};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

use crate::storage::{ReplayFolders, ReplayIndex};
use crate::{build_http_client, epic, sync_replays};

const AFTER_MATCH_DELAY: Duration = Duration::from_secs(15);
const GAME_EXIT_DELAY: Duration = Duration::from_secs(3);
const GAME_LAUNCH_RETRY_DELAY: Duration = Duration::from_secs(5);

pub async fn run_psynet_worker(
    known_documents: Option<PathBuf>,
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
    let mut destinations = ReplayDestinations::default();
    let mut sync_mode = SyncMode::default();
    let mut has_pending_matches = false;
    let mut waiting_for_game_update = false;
    let mut scheduled_sync: Option<Instant> = None;

    let initial_auth = epic::check_saved_login();
    let mut is_signed_in = matches!(initial_auth, AuthStatus::SignedIn { .. });
    on_event(PsynetEvent::AuthChanged(initial_auth));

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
                    PsynetCommand::NotifyMatchQueued => {
                        has_pending_matches = true;
                        if is_signed_in && sync_mode == SyncMode::AfterMatch {
                            scheduled_sync = Some(Instant::now() + AFTER_MATCH_DELAY);
                        }
                    }
                    PsynetCommand::NotifyGameLaunched => {
                        folders = ReplayFolders::discover_with_documents(known_documents.as_deref());
                        if is_signed_in && waiting_for_game_update {
                            scheduled_sync = Some(Instant::now() + GAME_LAUNCH_RETRY_DELAY);
                        }
                    }
                    PsynetCommand::NotifyGameExited => {
                        if is_signed_in && (has_pending_matches || waiting_for_game_update) {
                            scheduled_sync = Some(Instant::now() + GAME_EXIT_DELAY);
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
                        scheduled_sync = None;
                        execute_sync(
                            &client,
                            known_documents.as_deref(),
                            &folders,
                            &destinations,
                            &mut index,
                            &mut has_pending_matches,
                            &mut waiting_for_game_update,
                            &*on_event,
                        )
                        .await;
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
                    execute_sync(
                        &client,
                        known_documents.as_deref(),
                        &folders,
                        &destinations,
                        &mut index,
                        &mut has_pending_matches,
                        &mut waiting_for_game_update,
                        &*on_event,
                    )
                    .await;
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
    index: &mut ReplayIndex,
    has_pending_matches: &mut bool,
    waiting_for_game_update: &mut bool,
    on_event: &(dyn Fn(PsynetEvent) + Send + Sync),
) {
    on_event(PsynetEvent::SyncStarted);

    let targets = folders.active_targets(destinations);
    match epic::fetch_recent_matches(client, known_documents).await {
        Ok(matches) => {
            *waiting_for_game_update = false;
            let summary = sync_replays(client, &matches, &targets, index).await;
            if summary.failed.is_empty() {
                *has_pending_matches = false;
            }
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
            }
            on_event(PsynetEvent::SyncFinished {
                downloaded: 0,
                skipped: 0,
                errors: vec![err.user_message()],
            });
        }
    }
}