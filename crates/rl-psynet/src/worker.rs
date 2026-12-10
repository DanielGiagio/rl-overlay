use std::time::Duration;

use rl_core::{AuthStatus, PsynetCommand, PsynetEvent, ReplayDestinations, SyncMode};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

use crate::storage::{ReplayFolders, ReplayIndex};
use crate::{build_http_client, epic, sync_replays};

const AFTER_MATCH_DELAY: Duration = Duration::from_secs(15);
const GAME_EXIT_DELAY: Duration = Duration::from_secs(3);

pub async fn run_psynet_worker(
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

    let folders = ReplayFolders::discover();
    let mut index = ReplayIndex::load_or_default(ReplayIndex::default_path());
    let mut destinations = ReplayDestinations::default();
    let mut sync_mode = SyncMode::default();
    let mut has_pending_matches = false;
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
                    PsynetCommand::NotifyGameExited => {
                        if is_signed_in && has_pending_matches {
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
                            &folders,
                            &destinations,
                            &mut index,
                            &mut has_pending_matches,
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
                        &folders,
                        &destinations,
                        &mut index,
                        &mut has_pending_matches,
                        &*on_event,
                    )
                    .await;
                }
            }
        }
    }
}

async fn execute_sync(
    client: &reqwest::Client,
    folders: &ReplayFolders,
    destinations: &ReplayDestinations,
    index: &mut ReplayIndex,
    has_pending_matches: &mut bool,
    on_event: &(dyn Fn(PsynetEvent) + Send + Sync),
) {
    on_event(PsynetEvent::SyncStarted);

    let targets = folders.active_targets(destinations);
    match epic::fetch_recent_matches(client).await {
        Ok(matches) => {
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
            on_event(PsynetEvent::SyncFinished {
                downloaded: 0,
                skipped: 0,
                errors: vec![err],
            });
        }
    }
}