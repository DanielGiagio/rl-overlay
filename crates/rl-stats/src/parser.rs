use rl_core::{MatchSnapshot, StatsEvent};
use serde_json::Value;

const MAX_BUFFER_BYTES: usize = 2 * 1024 * 1024;

/// Splits a raw TCP byte stream of concatenated JSON objects (`{...}{...}`) into complete frames.
#[derive(Default)]
pub struct JsonStreamSplitter {
    buf: Vec<u8>,
}

impl JsonStreamSplitter {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(chunk);

        let mut frames = Vec::new();
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        let mut start: Option<usize> = None;
        let mut consumed = 0usize;

        for (i, &byte) in self.buf.iter().enumerate() {
            if start.is_none() {
                if byte == b'{' {
                    start = Some(i);
                    depth = 1;
                }
                continue;
            }

            if in_string {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    in_string = false;
                }
                continue;
            }

            match byte {
                b'"' => in_string = true,
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0
                        && let Some(s) = start.take()
                    {
                        frames.push(self.buf[s..=i].to_vec());
                        consumed = i + 1;
                    }
                }
                _ => {}
            }
        }

        if consumed > 0 {
            self.buf.drain(..consumed);
        } else if self.buf.len() > MAX_BUFFER_BYTES {
            self.buf.clear();
        }

        frames
    }
}

pub fn parse_frame(frame: &[u8]) -> Option<StatsEvent> {
    parse_frame_with_player(frame, None)
}

pub fn parse_frame_with_player(frame: &[u8], local_player_id: Option<&str>) -> Option<StatsEvent> {
    let root: Value = serde_json::from_slice(frame).ok()?;
    let event_name = root.get("Event")?.as_str()?;

    match event_name {
        "UpdateState" | "MatchCreated" | "MatchInitialized" | "MatchEnded" | "MatchDestroyed"
        | "ReplayCreated" => {}
        _ => return None,
    }

    let data = match root.get("Data") {
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    };

    let match_guid = data
        .get("MatchGuid")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    match event_name {
        "UpdateState" => {
            let game = data.get("Game")?;
            let playlist_id = game
                .get("PlaylistId")
                .and_then(Value::as_i64)
                .map(|v| v as i32);
            let is_replay = game
                .get("bReplay")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let arena = game
                .get("Arena")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            let mut blue_score = 0i32;
            let mut orange_score = 0i32;
            let teams = game
                .get("Teams")
                .or_else(|| data.get("Teams"))
                .and_then(Value::as_array);
            if let Some(teams) = teams {
                for team in teams {
                    let team_num = team
                        .get("TeamNum")
                        .or_else(|| team.get("Team"))
                        .and_then(Value::as_i64)
                        .unwrap_or(-1);
                    let score = team.get("Score").and_then(Value::as_i64).unwrap_or(0) as i32;
                    match team_num {
                        0 => blue_score = score,
                        1 => orange_score = score,
                        _ => {}
                    }
                }
            }

            let my_team = detect_my_team(&data, game, is_replay, local_player_id);

            Some(StatsEvent::MatchStateUpdated(MatchSnapshot {
                match_guid,
                playlist_id,
                arena,
                score: (blue_score, orange_score),
                my_team,
                is_replay,
            }))
        }
        "MatchCreated" | "MatchInitialized" => {
            if match_guid.is_empty() {
                None
            } else {
                Some(StatsEvent::MatchCreated { match_guid })
            }
        }
        "MatchEnded" => {
            let winner_team = data
                .get("WinnerTeamNum")
                .or_else(|| data.get("WinnerTeam"))
                .or_else(|| data.get("WinningTeam"))
                .and_then(Value::as_i64)
                .unwrap_or(-1) as i32;
            Some(StatsEvent::MatchEnded {
                match_guid,
                winner_team,
            })
        }
        "MatchDestroyed" => Some(StatsEvent::MatchDestroyed { match_guid }),
        "ReplayCreated" => {
            let file_name = data
                .get("FileName")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            Some(StatsEvent::ReplaySavedLocally {
                match_guid,
                file_name,
            })
        }
        _ => None,
    }
}

fn detect_my_team(
    data: &Value,
    game: &Value,
    is_replay: bool,
    local_player_id: Option<&str>,
) -> Option<i32> {
    let players_val = data.get("Players").or_else(|| game.get("Players"))?;
    let players: Vec<&Value> = match players_val {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(map) => map.values().collect(),
        _ => return None,
    };

    let core_id = local_player_id.and_then(|id| {
        let mut parts = id.split('|');
        let _platform = parts.next()?;
        parts.next().filter(|s| !s.is_empty())
    });

    // 1. Explicit local-player flag if exported by the Stats API.
    for p in &players {
        let is_local = p
            .get("bLocalPlayer")
            .or_else(|| p.get("bIsLocalPlayer"))
            .or_else(|| p.get("IsLocalPlayer"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if is_local && let Some(team) = extract_player_team(p) {
            return Some(team);
        }
    }

    // 2. Match against the player's PrimaryId discovered from Launch.log.
    if let Some(local_id) = local_player_id {
        for p in &players {
            if player_matches_id(p, local_id, core_id)
                && let Some(team) = extract_player_team(p)
            {
                return Some(team);
            }
        }
    }

    // 3. Fallback: match active camera target when in live gameplay.
    if !is_replay
        && let Some(target) = game
            .get("Target")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    {
        for p in &players {
            let matches_target = ["Id", "PrimaryId", "Name"]
                .iter()
                .filter_map(|k| p.get(*k).and_then(Value::as_str))
                .any(|v| v.eq_ignore_ascii_case(target));
            if matches_target && let Some(team) = extract_player_team(p) {
                return Some(team);
            }
        }
    }

    None
}

fn extract_player_team(player: &Value) -> Option<i32> {
    let t = player
        .get("TeamNum")
        .or_else(|| player.get("Team"))
        .and_then(Value::as_i64)? as i32;
    matches!(t, 0 | 1).then_some(t)
}

fn player_matches_id(player: &Value, full_id: &str, core_id: Option<&str>) -> bool {
    let core_lower = core_id
        .filter(|s| s.len() >= 6)
        .map(str::to_ascii_lowercase);
    for key in ["PrimaryId", "Id", "UniqueId", "OnlineId", "PlatformId"] {
        let Some(val) = player.get(key).and_then(Value::as_str) else {
            continue;
        };
        if val.eq_ignore_ascii_case(full_id) {
            return true;
        }
        if let Some(ref core) = core_lower
            && val.to_ascii_lowercase().contains(core.as_str())
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_concatenated_and_stringified_frames() {
        let mut splitter = JsonStreamSplitter::default();
        let stream = br#"{"Event":"MatchCreated","Data":{"MatchGuid":"GUID-123"}}{"Event":"MatchEnded","Data":"{\"MatchGuid\":\"GUID-123\",\"WinnerTeamNum\":1}"}"#;

        let part1 = splitter.push(&stream[..30]);
        assert!(part1.is_empty());

        let part2 = splitter.push(&stream[30..]);
        assert_eq!(part2.len(), 2);

        assert_eq!(
            parse_frame(&part2[0]),
            Some(StatsEvent::MatchCreated {
                match_guid: "GUID-123".into()
            })
        );
        assert_eq!(
            parse_frame(&part2[1]),
            Some(StatsEvent::MatchEnded {
                match_guid: "GUID-123".into(),
                winner_team: 1
            })
        );
    }

    #[test]
    fn parses_update_state_metadata_and_replay_flag() {
        let frame = br#"{
            "Event": "UpdateState",
            "Data": {
                "MatchGuid": "PRIV-999",
                "Game": {
                    "PlaylistId": 6,
                    "bReplay": false,
                    "Arena": "Mannfield",
                    "Teams": [
                        {"TeamNum": 0, "Score": 3},
                        {"TeamNum": 1, "Score": 2}
                    ]
                }
            }
        }"#;

        assert_eq!(
            parse_frame(frame),
            Some(StatsEvent::MatchStateUpdated(MatchSnapshot {
                match_guid: "PRIV-999".into(),
                playlist_id: Some(6),
                arena: Some("Mannfield".into()),
                score: (3, 2),
                my_team: None,
                is_replay: false,
            }))
        );
    }

    #[test]
    fn detects_local_player_team_from_primary_id() {
        let frame = br#"{
            "Event": "UpdateState",
            "Data": {
                "MatchGuid": "RANK-1",
                "Game": {
                    "PlaylistId": 10,
                    "bReplay": false,
                    "Arena": "DFHStadium",
                    "Teams": [
                        {"TeamNum": 0, "Score": 1},
                        {"TeamNum": 1, "Score": 4}
                    ]
                },
                "Players": [
                    {"Name": "Opponent", "PrimaryId": "Epic|other0000000|0", "TeamNum": 0},
                    {"Name": "PlayerOne", "PrimaryId": "Steam|76561198000000001|0", "TeamNum": 1}
                ]
            }
        }"#;

        assert_eq!(
            parse_frame_with_player(frame, Some("Steam|76561198000000001|0")),
            Some(StatsEvent::MatchStateUpdated(MatchSnapshot {
                match_guid: "RANK-1".into(),
                playlist_id: Some(10),
                arena: Some("DFHStadium".into()),
                score: (1, 4),
                my_team: Some(1),
                is_replay: false,
            }))
        );

        // Case-insensitive Epic hex ID matching should also resolve the local player's team.
        assert_eq!(
            parse_frame_with_player(frame, Some("Epic|OTHER0000000|0")),
            Some(StatsEvent::MatchStateUpdated(MatchSnapshot {
                match_guid: "RANK-1".into(),
                playlist_id: Some(10),
                arena: Some("DFHStadium".into()),
                score: (1, 4),
                my_team: Some(0),
                is_replay: false,
            }))
        );
    }
}
