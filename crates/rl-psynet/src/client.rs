use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName as ReqHeaderName, HeaderValue, USER_AGENT};
use rlru::psynet::MatchEntry;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use sha2::Sha256;
use tokio::time::timeout;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{
    HeaderName as WsHeaderName, HeaderValue as WsHeaderValue, USER_AGENT as WS_USER_AGENT,
};

const BASE_URL: &str = "https://api.rlpp.psynet.gg/rpc";
const PSY_SIG_KEY: &str = "c338bd36fb8c42b1a431d30add939fc7";
const FALLBACK_GAME_VERSION: &str = "261031.63733.533021";
const FALLBACK_FEATURE_SET: &str = "PrimeUpdate60_1";
const WS_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameBuildInfo {
    pub game_version: String,
    pub feature_set: String,
    pub build_id: i32,
}

impl Default for GameBuildInfo {
    fn default() -> Self {
        Self {
            game_version: FALLBACK_GAME_VERSION.to_string(),
            feature_set: FALLBACK_FEATURE_SET.to_string(),
            build_id: decode_build_id(FALLBACK_GAME_VERSION),
        }
    }
}

impl GameBuildInfo {
    /// Reads live build info from Rocket League's Launch.log so game patches
    /// automatically stay in sync without updating the binary.
    pub fn discover() -> Self {
        let Some(path) = discover_launch_log() else {
            return Self::default();
        };
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        let text = String::from_utf8_lossy(&bytes);
        Self::parse_launch_log(&text)
    }

    pub fn parse_launch_log(log_text: &str) -> Self {
        let mut game_version: Option<String> = None;
        let mut feature_set: Option<String> = None;
        let mut parsed_build_id: Option<i32> = None;

        for line in log_text.lines() {
            if let Some(rest) = line.split("GPsyonixBuildID ").nth(1) {
                if let Some(tok) = rest.split_whitespace().next() {
                    if !tok.is_empty() {
                        game_version = Some(tok.to_string());
                    }
                }
            }
            if let Some(rest) = line.split("Using feature set ").nth(1) {
                if let Some(tok) = rest.split_whitespace().next() {
                    if !tok.is_empty() {
                        feature_set = Some(tok.to_string());
                    }
                }
            }
            if line.contains("from GPsyonixBuildID") {
                if let Some(rest) = line.split("BuildID:").nth(1) {
                    if let Some(tok) = rest.split_whitespace().next() {
                        if let Ok(id) = tok.parse::<i32>() {
                            parsed_build_id = Some(id);
                        }
                    }
                }
            }
        }

        let version = game_version.unwrap_or_else(|| FALLBACK_GAME_VERSION.to_string());
        let build_id = parsed_build_id.unwrap_or_else(|| decode_build_id(&version));

        Self {
            game_version: version,
            feature_set: feature_set.unwrap_or_else(|| FALLBACK_FEATURE_SET.to_string()),
            build_id,
        }
    }
}

fn discover_launch_log() -> Option<PathBuf> {
    let profile = PathBuf::from(std::env::var_os("USERPROFILE")?);
    let candidates = [
        profile.join(r"Documents\My Games\Rocket League\TAGame\Logs\Launch.log"),
        profile.join(r"OneDrive\Documents\My Games\Rocket League\TAGame\Logs\Launch.log"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

#[derive(Serialize)]
struct AuthPlayerRequest<'a> {
    #[serde(rename = "Platform")]
    platform: &'a str,
    #[serde(rename = "PlayerName")]
    player_name: &'a str,
    #[serde(rename = "PlayerID")]
    player_id: &'a str,
    #[serde(rename = "Language")]
    language: &'a str,
    #[serde(rename = "AuthTicket")]
    auth_ticket: &'a str,
    #[serde(rename = "BuildRegion")]
    build_region: &'a str,
    #[serde(rename = "FeatureSet")]
    feature_set: &'a str,
    #[serde(rename = "Device")]
    device: &'a str,
    #[serde(rename = "LocalFirstPlayerID")]
    local_first_player_id: &'a str,
    #[serde(rename = "bSkipAuth")]
    skip_auth: bool,
    #[serde(rename = "bSetAsPrimaryAccount")]
    set_as_primary_account: bool,
    #[serde(rename = "EpicAuthTicket")]
    epic_auth_ticket: &'a str,
    #[serde(rename = "EpicAccountID")]
    epic_account_id: &'a str,
}

#[derive(Deserialize)]
struct AuthPlayerResponse {
    #[serde(rename = "PerConURLv2")]
    per_con_url_v2: String,
    #[serde(rename = "PsyToken")]
    psy_token: String,
    #[serde(rename = "SessionID")]
    session_id: String,
}

#[derive(Deserialize)]
struct PsyErrorPayload {
    #[serde(rename = "Type")]
    kind: String,
    #[serde(rename = "Message")]
    message: String,
}

#[derive(Deserialize)]
struct PsyEnvelope {
    #[serde(rename = "Result")]
    result: Option<Box<RawValue>>,
    #[serde(rename = "Error")]
    error: Option<PsyErrorPayload>,
}

#[derive(Serialize)]
struct GetMatchHistoryRequest<'a> {
    #[serde(rename = "PlayerID")]
    player_id: &'a str,
}

#[derive(Deserialize)]
struct GetMatchHistoryResponse {
    #[serde(rename = "Matches", default)]
    matches: Vec<MatchEntry>,
}

pub async fn fetch_match_history(
    http: &reqwest::Client,
    account_id: &str,
    access_token: &str,
) -> Result<Vec<MatchEntry>, String> {
    let build = GameBuildInfo::discover();
    let local_player_id = format!("Epic|{account_id}|0");

    let auth_req = AuthPlayerRequest {
        platform: "Epic",
        player_name: "",
        player_id: account_id,
        language: "INT",
        auth_ticket: access_token,
        build_region: "",
        feature_set: &build.feature_set,
        device: "PC",
        local_first_player_id: &local_player_id,
        skip_auth: false,
        set_as_primary_account: true,
        epic_auth_ticket: access_token,
        epic_account_id: account_id,
    };

    let auth: AuthPlayerResponse = post_auth(http, &build, &auth_req).await?;
    query_match_history_ws(&build, &auth, &local_player_id).await
}

async fn post_auth(
    http: &reqwest::Client,
    build: &GameBuildInfo,
    req: &AuthPlayerRequest<'_>,
) -> Result<AuthPlayerResponse, String> {
    let url = format!("{BASE_URL}/Auth/AuthPlayer/v2");
    let body = serde_json::to_vec(req).map_err(|e| format!("serialize auth failed: {e}"))?;
    let build_id_str = build.build_id.to_string();

    let mut headers = HeaderMap::new();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/x-www-form-urlencoded"),
    );
    headers.insert(
        USER_AGENT,
        HeaderValue::from_str(&format!(
            "RL Win/{} gzip (x86_64-pc-win32) curl-7.67.0 Schannel",
            build.game_version
        ))
        .map_err(|e| format!("invalid user-agent: {e}"))?,
    );
    headers.insert(
        ReqHeaderName::from_static("psybuildid"),
        HeaderValue::from_str(&build_id_str).map_err(|e| format!("invalid build id: {e}"))?,
    );
    headers.insert(
        ReqHeaderName::from_static("psyenvironment"),
        HeaderValue::from_static("Prod"),
    );
    headers.insert(
        ReqHeaderName::from_static("psyrequestid"),
        HeaderValue::from_static("PsyNetMessage_X_0"),
    );
    headers.insert(
        ReqHeaderName::from_static("psysig"),
        HeaderValue::from_str(&generate_psy_sig(&body))
            .map_err(|e| format!("invalid psysig: {e}"))?,
    );

    let resp = http
        .post(&url)
        .headers(headers)
        .body(body)
        .send()
        .await
        .map_err(|e| format!("PsyNet auth HTTP request failed: {e}"))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("PsyNet auth HTTP {status}: {text}"));
    }

    let env: PsyEnvelope =
        serde_json::from_str(&text).map_err(|e| format!("invalid PsyNet auth JSON: {e}"))?;
    if let Some(err) = env.error {
        return Err(format!(
            "PsyNet error {} ({}): {}",
            err.kind, build.feature_set, err.message
        ));
    }
    let result = env.result.ok_or("PsyNet auth response missing Result")?;
    serde_json::from_str(result.get()).map_err(|e| format!("invalid AuthPlayer Result: {e}"))
}

async fn query_match_history_ws(
    build: &GameBuildInfo,
    auth: &AuthPlayerResponse,
    local_player_id: &str,
) -> Result<Vec<MatchEntry>, String> {
    let mut request = auth
        .per_con_url_v2
        .as_str()
        .into_client_request()
        .map_err(|e| format!("invalid PsyNet WS URL: {e}"))?;

    let headers = request.headers_mut();
    headers.insert(
        WsHeaderName::from_static("psybuildid"),
        WsHeaderValue::from_str(&build.build_id.to_string())
            .map_err(|e| format!("invalid ws build id: {e}"))?,
    );
    headers.insert(
        WS_USER_AGENT,
        WsHeaderValue::from_str(&format!("RL Win/{} gzip", build.game_version))
            .map_err(|e| format!("invalid ws user-agent: {e}"))?,
    );
    headers.insert(
        WsHeaderName::from_static("psyenvironment"),
        WsHeaderValue::from_static("Prod"),
    );
    headers.insert(
        WsHeaderName::from_static("psytoken"),
        WsHeaderValue::from_str(&auth.psy_token).map_err(|e| format!("invalid psytoken: {e}"))?,
    );
    headers.insert(
        WsHeaderName::from_static("psysessionid"),
        WsHeaderValue::from_str(&auth.session_id)
            .map_err(|e| format!("invalid psysessionid: {e}"))?,
    );

    let (mut ws, _) = timeout(WS_TIMEOUT, connect_async(request))
        .await
        .map_err(|_| "timed out connecting to PsyNet WebSocket".to_string())?
        .map_err(|e| format!("PsyNet WebSocket connect failed: {e}"))?;

    let req_id = "PsyNetMessage_X_1";
    let payload = build_ws_message(
        "Matches/GetMatchHistory v1",
        req_id,
        &GetMatchHistoryRequest {
            player_id: local_player_id,
        },
    )?;

    ws.send(Message::Text(payload.into()))
        .await
        .map_err(|e| format!("failed to send GetMatchHistory: {e}"))?;

    let result = timeout(WS_TIMEOUT, async {
        while let Some(msg) = ws.next().await {
            match msg {
                Ok(Message::Text(text)) => {
                    if text.starts_with("PsyPong:") {
                        continue;
                    }
                    if let Some(resp) = parse_ws_message(&text) {
                        if resp.response_id == req_id {
                            return Ok(resp.envelope);
                        }
                    }
                }
                Ok(Message::Close(_)) => {
                    return Err("PsyNet WebSocket closed before responding".to_string());
                }
                Ok(_) => {}
                Err(e) => return Err(format!("PsyNet WebSocket read error: {e}")),
            }
        }
        Err("PsyNet WebSocket stream ended unexpectedly".to_string())
    })
    .await
    .map_err(|_| "timed out waiting for GetMatchHistory response".to_string())?;

    let _ = ws.send(Message::Close(None)).await;

    let env = result?;
    if let Some(err) = env.error {
        return Err(format!("PsyNet RPC error {}: {}", err.kind, err.message));
    }
    let raw = env.result.ok_or("GetMatchHistory response missing Result")?;
    let parsed: GetMatchHistoryResponse = serde_json::from_str(raw.get())
        .map_err(|e| format!("failed to parse match history: {e}"))?;
    Ok(parsed.matches)
}

struct WsResponse {
    response_id: String,
    envelope: PsyEnvelope,
}

fn build_ws_message(
    service: &str,
    request_id: &str,
    body: &impl Serialize,
) -> Result<String, String> {
    let body_bytes = serde_json::to_vec(body).map_err(|e| format!("serialize body failed: {e}"))?;
    let body_str = std::str::from_utf8(&body_bytes).map_err(|e| format!("non-UTF8 body: {e}"))?;

    let mut headers = BTreeMap::new();
    headers.insert("PsyRequestID", request_id.to_string());
    headers.insert("PsyService", service.to_string());
    headers.insert("PsySig", generate_psy_sig(&body_bytes));

    let mut out = String::new();
    for (k, v) in headers {
        out.push_str(k);
        out.push_str(": ");
        out.push_str(&v);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    out.push_str(body_str);
    Ok(out)
}

fn parse_ws_message(message: &str) -> Option<WsResponse> {
    let (headers, payload) = message.split_once("\r\n\r\n")?;
    let mut response_id = String::new();
    for line in headers.split("\r\n") {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim() == "PsyResponseID" {
                response_id = v.trim().to_string();
            }
        }
    }
    let envelope: PsyEnvelope = serde_json::from_str(payload).ok()?;
    Some(WsResponse {
        response_id,
        envelope,
    })
}

fn generate_psy_sig(body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(PSY_SIG_KEY.as_bytes())
        .expect("HMAC accepts keys of any size");
    mac.update(b"-");
    mac.update(body);
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

pub fn decode_build_id(version: &str) -> i32 {
    let mut data = Vec::with_capacity(version.len() * 2);
    for code_unit in version.encode_utf16() {
        data.push(code_unit as u8);
        data.push((code_unit >> 8) as u8);
    }
    const POLY: u32 = 0x04C11DB7;
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= (byte as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ POLY
            } else {
                crc << 1
            };
        }
    }
    (crc ^ 0xFFFF_FFFF) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_launch_log_and_matches_build_id_crc() {
        let sample = "\
Log: GPsyonixBuildID 261031.63733.533021
[0000.62] Log: Using feature set PrimeUpdate60_1
[0008.06] Log: BuildID: -242096153 from GPsyonixBuildID
";
        let info = GameBuildInfo::parse_launch_log(sample);
        assert_eq!(info.game_version, "261031.63733.533021");
        assert_eq!(info.feature_set, "PrimeUpdate60_1");
        assert_eq!(info.build_id, -242096153);
        assert_eq!(decode_build_id("261031.63733.533021"), -242096153);
    }
}