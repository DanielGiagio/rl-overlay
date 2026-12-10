pub mod config;
pub mod parser;

use std::time::Duration;

use rl_core::{MatchSnapshot, StatsEvent};
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;

use crate::parser::{JsonStreamSplitter, parse_frame_with_player};

pub async fn run_stats_listener(
    port: u16,
    resolve_player_id: impl Fn() -> Option<String> + Send + Sync + 'static,
    on_event: impl Fn(StatsEvent) + Send + Sync + 'static,
) {
    let addr = format!("127.0.0.1:{port}");
    let mut read_buf = vec![0u8; 8192];

    loop {
        if let Ok(mut stream) = TcpStream::connect(&addr).await {
            on_event(StatsEvent::Connected);
            // Re-discover the player's PrimaryId on each RL connection so launching the
            // overlay before Rocket League's first run still resolves my_team cleanly.
            let mut local_player_id = resolve_player_id();
            let mut splitter = JsonStreamSplitter::default();
            let mut last_snapshot: Option<MatchSnapshot> = None;

            loop {
                match stream.read(&mut read_buf).await {
                    Ok(0) | Err(_) => {
                        on_event(StatsEvent::Disconnected);
                        break;
                    }
                    Ok(n) => {
                        for frame in splitter.push(&read_buf[..n]) {
                            if local_player_id.is_none() {
                                local_player_id = resolve_player_id();
                            }
                            let Some(ev) =
                                parse_frame_with_player(&frame, local_player_id.as_deref())
                            else {
                                continue;
                            };
                            match &ev {
                                StatsEvent::MatchStateUpdated(snap) => {
                                    if last_snapshot.as_ref() == Some(snap) {
                                        continue;
                                    }
                                    last_snapshot = Some(snap.clone());
                                }
                                StatsEvent::MatchCreated { .. }
                                | StatsEvent::MatchEnded { .. }
                                | StatsEvent::MatchDestroyed { .. } => {
                                    last_snapshot = None;
                                }
                                _ => {}
                            }
                            on_event(ev);
                        }
                    }
                }
            }
        }

        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}
