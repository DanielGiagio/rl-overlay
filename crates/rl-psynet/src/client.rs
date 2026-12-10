use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use reqwest::header::{
    CONTENT_TYPE, HeaderMap, HeaderName as ReqHeaderName, HeaderValue, USER_AGENT,
};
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
const FALLBACK_BUILD_SECRET: &str =
    "eba094a6fd9abbdf913dcbadf18ab59682671cdcc7cebc4902b81113273f5fa3";
const REMOTE_BUILD_PIN_URL: &str = "https://raw.githubusercontent.com/dank/rlapi/master/psynet.go";
const REMOTE_PIN_TIMEOUT: Duration = Duration::from_secs(8);
const WS_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_LOG_CANDIDATES_TO_SCAN: usize = 6;
const MAX_LOG_READ_BYTES: u64 = 4 * 1024 * 1024;
const MAX_REMOTE_PIN_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameBuildInfo {
    pub game_version: String,
    pub feature_set: String,
    pub build_id: i32,
    #[serde(default)]
    pub build_secret: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildSource {
    LaunchLog(PathBuf),
    Cached,
    RemotePin,
    Fallback,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredBuild {
    pub info: GameBuildInfo,
    pub source: BuildSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PsynetError {
    BuildNotFound {
        feature_set: String,
        game_version: String,
        source: BuildSource,
    },
    LoginBanned(String),
    Other(String),
}

impl PsynetError {
    pub fn is_build_not_found(&self) -> bool {
        matches!(self, Self::BuildNotFound { .. })
    }

    pub fn is_login_banned(&self) -> bool {
        matches!(self, Self::LoginBanned(_))
    }

    pub fn user_message(&self) -> String {
        match self {
            Self::BuildNotFound {
                feature_set,
                source: BuildSource::LaunchLog(_),
                ..
            } => format!(
                "PsyNet rejected build {feature_set} (Rocket League may have just patched). Launch Rocket League once and try again shortly."
            ),
            Self::BuildNotFound {
                feature_set,
                source: BuildSource::Cached | BuildSource::RemotePin,
                ..
            } => format!(
                "PsyNet rejected build {feature_set} (Rocket League may have just patched). Try syncing again shortly."
            ),
            Self::BuildNotFound {
                feature_set,
                source: BuildSource::Fallback,
                ..
            } => format!(
                "Could not match Rocket League's live build ({feature_set}). Launch Rocket League once, then sync again."
            ),
            Self::LoginBanned(_) => {
                "PsyNet temporarily rate-limited logins (LoginBanned). Pausing sync for 10 minutes to cool down."
                    .to_string()
            }
            Self::Other(msg) => msg.clone(),
        }
    }
}

impl fmt::Display for PsynetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl Default for GameBuildInfo {
    fn default() -> Self {
        Self {
            game_version: FALLBACK_GAME_VERSION.to_string(),
            feature_set: FALLBACK_FEATURE_SET.to_string(),
            build_id: decode_build_id(FALLBACK_GAME_VERSION),
            build_secret: Some(FALLBACK_BUILD_SECRET.to_string()),
        }
    }
}

impl GameBuildInfo {
    /// Reads live build info from Rocket League's Launch logs so game patches
    /// automatically stay in sync without updating the binary.
    pub fn discover() -> Self {
        Self::discover_detailed(None).info
    }

    pub fn discover_with_documents(known_documents: Option<&Path>) -> Self {
        Self::discover_detailed(known_documents).info
    }

    pub fn discover_detailed(known_documents: Option<&Path>) -> DiscoveredBuild {
        let log_files = discover_launch_log_files(known_documents);
        discover_first_from_logs(&log_files, Some(&build_cache_path()))
    }

    pub fn parse_launch_log(log_text: &str) -> Self {
        Self::try_parse_launch_log(log_text).unwrap_or_default()
    }

    /// Parses a complete `(game_version, feature_set, build_id)` tuple from a Launch log.
    /// Returns `None` if either `GPsyonixBuildID` or `Using feature set` is missing so
    /// partial startup logs never mix a new version with a stale fallback feature set.
    pub fn try_parse_launch_log(log_text: &str) -> Option<Self> {
        let mut game_version: Option<String> = None;
        let mut feature_set: Option<String> = None;
        let mut parsed_build_id: Option<i32> = None;

        for line in log_text.lines() {
            if let Some(ver) = extract_psyonix_build_id(line) {
                game_version = Some(ver);
            }
            if let Some(fs_name) = extract_feature_set(line) {
                feature_set = Some(fs_name);
            }
            if line.contains("from GPsyonixBuildID")
                && let Some(rest) = line.split("BuildID:").nth(1)
                && let Some(tok) = rest.split_whitespace().next()
                && let Ok(id) = tok.parse::<i32>()
            {
                parsed_build_id = Some(id);
            }
        }

        let version = game_version?;
        let feature_set = feature_set?;
        let build_id = parsed_build_id.unwrap_or_else(|| decode_build_id(&version));
        let build_secret = known_build_secret_for(&version);

        Some(Self {
            game_version: version,
            feature_set,
            build_id,
            build_secret,
        })
    }
}

fn known_build_secret_for(game_version: &str) -> Option<String> {
    if game_version == FALLBACK_GAME_VERSION {
        Some(FALLBACK_BUILD_SECRET.to_string())
    } else {
        None
    }
}

fn extract_psyonix_build_id(line: &str) -> Option<String> {
    let rest = line.split("GPsyonixBuildID").nth(1)?;
    let trimmed = rest.trim_start_matches([':', '=', ' ', '\t']);
    let tok = trimmed
        .split_whitespace()
        .next()?
        .trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';'));
    if tok.contains('.') && tok.chars().any(|c| c.is_ascii_digit()) {
        Some(tok.to_string())
    } else {
        None
    }
}

fn extract_feature_set(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let needle = "using feature set";
    let idx = lower.find(needle)?;
    let rest = &line[idx + needle.len()..];
    let trimmed = rest.trim_start_matches([':', '=', ' ', '\t']);
    let tok = trimmed
        .split_whitespace()
        .next()?
        .trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | '.'));
    (!tok.is_empty()).then(|| tok.to_string())
}

fn decode_log_bytes(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16_le(rest);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }

    // Heuristic for BOM-less UTF-16LE logs (many null bytes on odd offsets).
    let sample_len = bytes.len().min(64) & !1;
    if sample_len >= 16 {
        let pairs = sample_len / 2;
        let odd_nulls = bytes[..sample_len]
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|c| c[0] != 0 && c[1] == 0)
            .count();
        if odd_nulls * 2 >= pairs {
            return decode_utf16_le(bytes);
        }
    }

    String::from_utf8_lossy(bytes).into_owned()
}

fn decode_utf16_le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
}

fn build_cache_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("rl-overlay").join("build_cache.json")
}

fn load_cached_build(path: &Path) -> Option<GameBuildInfo> {
    let text = fs::read_to_string(path).ok()?;
    let info: GameBuildInfo = serde_json::from_str(&text).ok()?;
    is_valid_build_info(&info).then_some(info)
}

fn is_valid_build_info(info: &GameBuildInfo) -> bool {
    let ver_ok = !info.game_version.is_empty()
        && info.game_version.len() <= 32
        && info.game_version.contains('.')
        && info
            .game_version
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.');
    let fs_ok = !info.feature_set.is_empty()
        && info.feature_set.len() <= 80
        && info
            .feature_set
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let secret_ok = match info.build_secret.as_deref() {
        None => true,
        Some(s) => s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()),
    };
    ver_ok && fs_ok && secret_ok
}

fn read_log_bounded(path: &Path) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(MAX_LOG_READ_BYTES).read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn save_cached_build(path: &Path, info: &GameBuildInfo) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(info) {
        let part = path.with_extension("part");
        if fs::write(&part, json.as_bytes()).is_ok() {
            let _ = fs::rename(&part, path);
        }
    }
}

fn discover_launch_log_files(known_documents: Option<&Path>) -> Vec<PathBuf> {
    let mut entries: Vec<(Option<SystemTime>, bool, PathBuf)> = Vec::new();
    let mut seen = HashSet::new();

    for tagame in rl_core::rocket_league_tagame_candidates(known_documents) {
        let logs_dir = tagame.join("Logs");
        let Ok(read_dir) = fs::read_dir(&logs_dir) else {
            continue;
        };

        for entry in read_dir.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if !lower.starts_with("launch") || !lower.ends_with(".log") {
                continue;
            }
            let key = path.to_string_lossy().to_ascii_lowercase();
            if !seen.insert(key) {
                continue;
            }
            let mtime = entry.metadata().and_then(|m| m.modified()).ok();
            let is_primary = lower == "launch.log";
            entries.push((mtime, is_primary, path));
        }
    }

    // Newest log first; prefer Launch.log over backups when timestamps tie.
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    entries.into_iter().map(|(_, _, p)| p).collect()
}

fn read_build_from_log_file(path: &Path) -> Option<GameBuildInfo> {
    let bytes = read_log_bounded(path)?;
    let text = decode_log_bytes(&bytes);
    GameBuildInfo::try_parse_launch_log(&text)
}

/// Discovers the player's active PsyNet primary ID (e.g., `Steam|76561198...|0` or `Epic|...|0`)
/// from Rocket League's most recent `Launch*.log` so Steam players linked to Epic can be matched
/// in PsyNet match history without manual configuration.
pub fn discover_primary_player_id(known_documents: Option<&Path>) -> Option<String> {
    let log_files = discover_launch_log_files(known_documents);
    for path in log_files.iter().take(MAX_LOG_CANDIDATES_TO_SCAN) {
        let Some(bytes) = read_log_bounded(path) else {
            continue;
        };
        let text = decode_log_bytes(&bytes);
        if let Some(id) = parse_primary_player_id(&text) {
            return Some(id);
        }
    }
    None
}

pub fn parse_primary_player_id(log_text: &str) -> Option<String> {
    let mut found = None;
    for line in log_text.lines() {
        let Some(rest) = line.split("Primary player ID?").nth(1) else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(inner) = rest.strip_prefix('\'') else {
            continue;
        };
        if let Some(end) = inner.find('\'') {
            let candidate = inner[..end].trim();
            if candidate.contains('|') && !candidate.starts_with("Unknown|") {
                found = Some(candidate.to_string());
            }
        }
    }
    found
}

fn discover_first_from_logs(log_files: &[PathBuf], cache_path: Option<&Path>) -> DiscoveredBuild {
    let cached = cache_path.and_then(load_cached_build);

    for path in log_files.iter().take(MAX_LOG_CANDIDATES_TO_SCAN) {
        if let Some(mut info) = read_build_from_log_file(path) {
            // Rocket League redacts PsyBuildSecret in Launch.log, so enrich matching
            // local builds with the cached secret when available.
            if let Some(ref c) = cached
                && c.game_version == info.game_version
                && c.build_secret.is_some()
            {
                info.build_secret = c.build_secret.clone();
            }
            return DiscoveredBuild {
                info,
                source: BuildSource::LaunchLog(path.clone()),
            };
        }
    }

    if let Some(cached) = cached {
        return DiscoveredBuild {
            info: cached,
            source: BuildSource::Cached,
        };
    }

    DiscoveredBuild {
        info: GameBuildInfo::default(),
        source: BuildSource::Fallback,
    }
}

fn build_dedup_key(info: &GameBuildInfo) -> (String, String, Option<String>) {
    (
        info.game_version.clone(),
        info.feature_set.clone(),
        info.build_secret.clone(),
    )
}

fn collect_retry_candidates(
    log_files: &[PathBuf],
    cache_path: Option<&Path>,
    already_tried: &GameBuildInfo,
) -> Vec<DiscoveredBuild> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(build_dedup_key(already_tried));

    let cached = cache_path.and_then(load_cached_build);

    for path in log_files.iter().take(MAX_LOG_CANDIDATES_TO_SCAN) {
        if let Some(mut info) = read_build_from_log_file(path) {
            if let Some(ref c) = cached
                && c.game_version == info.game_version
                && c.build_secret.is_some()
            {
                info.build_secret = c.build_secret.clone();
            }
            if seen.insert(build_dedup_key(&info)) {
                out.push(DiscoveredBuild {
                    info,
                    source: BuildSource::LaunchLog(path.clone()),
                });
            }
        }
    }

    if let Some(cached) = cached
        && seen.insert(build_dedup_key(&cached))
    {
        out.push(DiscoveredBuild {
            info: cached,
            source: BuildSource::Cached,
        });
    }

    out
}

/// Fetches the latest live Rocket League build pin (including the redacted `PsyBuildSecret`
/// required by PsyNet since PrimeUpdate60) only when local build auth fails with `BuildNotFound`.
async fn fetch_remote_build_pin(http: &reqwest::Client) -> Option<DiscoveredBuild> {
    let resp = timeout(REMOTE_PIN_TIMEOUT, http.get(REMOTE_BUILD_PIN_URL).send())
        .await
        .ok()?
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_REMOTE_PIN_BYTES as u64)
    {
        return None;
    }
    let body = timeout(REMOTE_PIN_TIMEOUT, resp.text()).await.ok()?.ok()?;
    if body.len() > MAX_REMOTE_PIN_BYTES {
        return None;
    }
    let info = parse_rlapi_psynet_go(&body)?;
    if !is_valid_build_info(&info) {
        return None;
    }
    Some(DiscoveredBuild {
        info,
        source: BuildSource::RemotePin,
    })
}

fn parse_rlapi_psynet_go(source: &str) -> Option<GameBuildInfo> {
    let game_version = extract_go_const_string(source, "gameVersion")?;
    let feature_set = extract_go_const_string(source, "featureSet")?;
    let build_secret = extract_go_const_string(source, "buildSecret")?;
    let build_id = decode_build_id(&game_version);
    Some(GameBuildInfo {
        game_version,
        feature_set,
        build_id,
        build_secret: Some(build_secret),
    })
}

fn extract_go_const_string(source: &str, name: &str) -> Option<String> {
    for line in source.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix(name) else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(inner) = rest.strip_prefix('"') else {
            continue;
        };
        let end = inner.find('"')?;
        let val = &inner[..end];
        if !val.is_empty() {
            return Some(val.to_string());
        }
    }
    None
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
    known_documents: Option<&Path>,
) -> Result<Vec<MatchEntry>, PsynetError> {
    let cache_path = build_cache_path();
    let log_files = discover_launch_log_files(known_documents);
    let primary = discover_first_from_logs(&log_files, Some(&cache_path));
    let local_player_id = format!("Epic|{account_id}|0");

    let (active_build, auth) =
        match authenticate_with_build(http, &primary, account_id, access_token, &local_player_id)
            .await
        {
            Ok(auth) => (primary, auth),
            Err(first_err) if first_err.is_build_not_found() => {
                log_build_not_found(&primary);
                let mut resolved = None;
                for candidate in
                    collect_retry_candidates(&log_files, Some(&cache_path), &primary.info)
                {
                    match authenticate_with_build(
                        http,
                        &candidate,
                        account_id,
                        access_token,
                        &local_player_id,
                    )
                    .await
                    {
                        Ok(auth) => {
                            resolved = Some((candidate, auth));
                            break;
                        }
                        Err(err) if err.is_build_not_found() => {
                            log_build_not_found(&candidate);
                        }
                        Err(err) => return Err(err),
                    }
                }

                // If every local candidate was rejected (e.g. a new RL patch rotated
                // PsyBuildSecret, which Launch.log redacts), self-heal by fetching the
                // live build pin once and caching it locally.
                if resolved.is_none()
                    && let Some(remote) = fetch_remote_build_pin(http).await
                    && build_dedup_key(&remote.info) != build_dedup_key(&primary.info)
                {
                    match authenticate_with_build(
                        http,
                        &remote,
                        account_id,
                        access_token,
                        &local_player_id,
                    )
                    .await
                    {
                        Ok(auth) => {
                            resolved = Some((remote, auth));
                        }
                        Err(err) if err.is_build_not_found() => {
                            log_build_not_found(&remote);
                        }
                        Err(err) => return Err(err),
                    }
                }

                resolved.ok_or(first_err)?
            }
            Err(err) => return Err(err),
        };

    save_cached_build(&cache_path, &active_build.info);

    query_match_history_ws(&active_build.info, &auth, &local_player_id)
        .await
        .map_err(PsynetError::Other)
}

fn log_build_not_found(build: &DiscoveredBuild) {
    eprintln!(
        "[rl-psynet] BuildNotFound for {} (version {}, build_id {}) from {:?}",
        build.info.feature_set, build.info.game_version, build.info.build_id, build.source
    );
}

async fn authenticate_with_build(
    http: &reqwest::Client,
    discovered: &DiscoveredBuild,
    account_id: &str,
    access_token: &str,
    local_player_id: &str,
) -> Result<AuthPlayerResponse, PsynetError> {
    let auth_req = AuthPlayerRequest {
        platform: "Epic",
        player_name: "",
        player_id: account_id,
        language: "INT",
        auth_ticket: access_token,
        build_region: "",
        feature_set: &discovered.info.feature_set,
        device: "PC",
        local_first_player_id: local_player_id,
        skip_auth: false,
        set_as_primary_account: true,
        epic_auth_ticket: access_token,
        epic_account_id: account_id,
    };

    post_auth(http, discovered, &auth_req).await
}

async fn post_auth(
    http: &reqwest::Client,
    discovered: &DiscoveredBuild,
    req: &AuthPlayerRequest<'_>,
) -> Result<AuthPlayerResponse, PsynetError> {
    let build = &discovered.info;
    let url = format!("{BASE_URL}/Auth/AuthPlayer/v2");
    let body = serde_json::to_vec(req)
        .map_err(|e| PsynetError::Other(format!("serialize auth failed: {e}")))?;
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
        .map_err(|e| PsynetError::Other(format!("invalid user-agent: {e}")))?,
    );
    headers.insert(
        ReqHeaderName::from_static("psybuildid"),
        HeaderValue::from_str(&build_id_str)
            .map_err(|e| PsynetError::Other(format!("invalid build id: {e}")))?,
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
            .map_err(|e| PsynetError::Other(format!("invalid psysig: {e}")))?,
    );
    if let Some(secret) = build.build_secret.as_deref().filter(|s| !s.is_empty()) {
        headers.insert(
            ReqHeaderName::from_static("psybuildsecret"),
            HeaderValue::from_str(secret)
                .map_err(|e| PsynetError::Other(format!("invalid psybuildsecret: {e}")))?,
        );
    }

    let resp = http
        .post(&url)
        .headers(headers)
        .body(body)
        .send()
        .await
        .map_err(|e| PsynetError::Other(format!("PsyNet auth HTTP request failed: {e}")))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let snippet: String = text.chars().take(240).collect();
        return Err(PsynetError::Other(format!(
            "PsyNet auth HTTP {status}: {snippet}"
        )));
    }

    let env: PsyEnvelope = serde_json::from_str(&text)
        .map_err(|e| PsynetError::Other(format!("invalid PsyNet auth JSON: {e}")))?;
    if let Some(err) = env.error {
        if err.kind.eq_ignore_ascii_case("BuildNotFound") {
            return Err(PsynetError::BuildNotFound {
                feature_set: build.feature_set.clone(),
                game_version: build.game_version.clone(),
                source: discovered.source.clone(),
            });
        }
        if err.kind.eq_ignore_ascii_case("LoginBanned") || err.message.contains("LoginBanned") {
            return Err(PsynetError::LoginBanned(err.message));
        }
        return Err(PsynetError::Other(format!(
            "PsyNet error {} ({}): {}",
            err.kind, build.feature_set, err.message
        )));
    }
    let result = env
        .result
        .ok_or_else(|| PsynetError::Other("PsyNet auth response missing Result".into()))?;
    serde_json::from_str(result.get())
        .map_err(|e| PsynetError::Other(format!("invalid AuthPlayer Result: {e}")))
}

fn is_valid_psynet_ws_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("wss://") else {
        return false;
    };
    if rest.is_empty()
        || url.len() > 2048
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    host == "psynet.gg" || host.ends_with(".psynet.gg")
}

async fn query_match_history_ws(
    build: &GameBuildInfo,
    auth: &AuthPlayerResponse,
    local_player_id: &str,
) -> Result<Vec<MatchEntry>, String> {
    if !is_valid_psynet_ws_url(&auth.per_con_url_v2) {
        return Err("refused non-TLS or non-PsyNet PerCon WebSocket URL".to_string());
    }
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
                    if let Some(resp) = parse_ws_message(&text)
                        && resp.response_id == req_id
                    {
                        return Ok(resp.envelope);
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
    let raw = env
        .result
        .ok_or("GetMatchHistory response missing Result")?;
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
        if let Some((k, v)) = line.split_once(':')
            && k.trim() == "PsyResponseID"
        {
            response_id = v.trim().to_string();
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

    #[test]
    fn decodes_utf16le_launch_log() {
        let sample = "Log: GPsyonixBuildID 261209.70001.540000\r\n[0000.50] Log: Using feature set PrimeUpdate61\r\n";
        let mut utf16_bytes = vec![0xFFu8, 0xFEu8];
        for unit in sample.encode_utf16() {
            utf16_bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let decoded = decode_log_bytes(&utf16_bytes);
        let parsed = GameBuildInfo::try_parse_launch_log(&decoded).expect("should parse UTF-16LE");
        assert_eq!(parsed.game_version, "261209.70001.540000");
        assert_eq!(parsed.feature_set, "PrimeUpdate61");
        assert_eq!(parsed.build_id, decode_build_id("261209.70001.540000"));
    }

    #[test]
    fn skips_partial_launch_log_and_uses_backup_or_cache() {
        let root =
            std::env::temp_dir().join(format!("rl_overlay_logs_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let partial = root.join("Launch.log");
        let backup = root.join("Launch-backup-2026.12.10.log");
        let cache = root.join("build_cache.json");

        // Partial log has version but has not flushed feature set yet.
        fs::write(&partial, "Log: GPsyonixBuildID 261210.10000.550000\n").unwrap();
        fs::write(
            &backup,
            "Log: GPsyonixBuildID 261209.70001.540000\n[0000.40] Log: Using feature set PrimeUpdate61\n",
        )
        .unwrap();

        let discovered = discover_first_from_logs(&[partial.clone(), backup.clone()], Some(&cache));
        assert_eq!(discovered.info.feature_set, "PrimeUpdate61");
        assert_eq!(discovered.source, BuildSource::LaunchLog(backup));

        // Verify cache save/load when no valid log exists.
        save_cached_build(&cache, &discovered.info);
        let from_cache = discover_first_from_logs(&[partial], Some(&cache));
        assert_eq!(from_cache.info, discovered.info);
        assert_eq!(from_cache.source, BuildSource::Cached);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_remote_rlapi_build_pin() {
        let sample = r#"
const (
	baseURL      = "https://api.rlpp.psynet.gg/rpc"
	gameVersion  = "261031.63733.533021"
	featureSet   = "PrimeUpdate60_FFE7A62B41040BB67F8829FD67F2EE8A"
	buildSecret  = "eba094a6fd9abbdf913dcbadf18ab59682671cdcc7cebc4902b81113273f5fa3"
	psySigKey    = "c338bd36fb8c42b1a431d30add939fc7"
)
"#;
        let info = parse_rlapi_psynet_go(sample).expect("should parse rlapi constants");
        assert_eq!(info.game_version, "261031.63733.533021");
        assert_eq!(
            info.feature_set,
            "PrimeUpdate60_FFE7A62B41040BB67F8829FD67F2EE8A"
        );
        assert_eq!(
            info.build_secret.as_deref(),
            Some("eba094a6fd9abbdf913dcbadf18ab59682671cdcc7cebc4902b81113273f5fa3")
        );
        assert_eq!(info.build_id, -242096153);
    }

    #[test]
    fn parses_primary_player_id_from_launch_log() {
        let sample = "\
[0015.95] AuthPsyNetVerbose: Primary player ID? 'Unknown|0|0'
[0018.37] AuthPsyNetCritical: Primary player ID? 'Steam|76561198000000001|0' Logging In PlayerID '76561198000000001'
";
        assert_eq!(
            parse_primary_player_id(sample).as_deref(),
            Some("Steam|76561198000000001|0")
        );
    }

    #[test]
    fn validates_psynet_ws_urls_and_build_pins() {
        assert!(is_valid_psynet_ws_url(
            "wss://ws-us-east.rlpp.psynet.gg/ws/PerCon"
        ));
        assert!(!is_valid_psynet_ws_url(
            "ws://ws-us-east.rlpp.psynet.gg/ws/PerCon"
        ));
        assert!(!is_valid_psynet_ws_url("wss://evil.example/ws"));
        assert!(!is_valid_psynet_ws_url("wss://psynet.gg@evil.example/ws"));

        let good = GameBuildInfo::default();
        assert!(is_valid_build_info(&good));

        let bad_secret = GameBuildInfo {
            build_secret: Some("not-hex!".into()),
            ..GameBuildInfo::default()
        };
        assert!(!is_valid_build_info(&bad_secret));

        let bad_version = GameBuildInfo {
            game_version: "261031\r\nX-Evil: 1".into(),
            ..GameBuildInfo::default()
        };
        assert!(!is_valid_build_info(&bad_version));
    }
}
