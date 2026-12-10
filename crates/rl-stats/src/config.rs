use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const SECTION_HEADER: &str = "[TAGame.MatchStatsExporter_TA]";
pub const DEFAULT_PORT: u16 = 49123;
pub const DEFAULT_SEND_RATE: u32 = 1;

#[derive(Debug, Clone)]
pub struct StatsApiConfigStatus {
    pub ini_path: PathBuf,
    pub enabled: bool,
    pub port: u16,
    pub packet_send_rate: u32,
}

pub fn discover_config_dir() -> Option<PathBuf> {
    discover_config_dir_with_documents(None)
}

pub fn discover_config_dir_with_documents(known_documents: Option<&Path>) -> Option<PathBuf> {
    let tagame = rl_core::discover_tagame_dir(known_documents)?;
    let cfg = tagame.join("Config");
    cfg.exists().then_some(cfg)
}

pub fn inspect_config() -> Option<StatsApiConfigStatus> {
    inspect_config_with_documents(None)
}

pub fn inspect_config_with_documents(
    known_documents: Option<&Path>,
) -> Option<StatsApiConfigStatus> {
    let dir = discover_config_dir_with_documents(known_documents)?;
    let ta_ini = dir.join("TAStatsAPI.ini");
    let default_ini = dir.join("DefaultStatsAPI.ini");

    // Rocket League reads TAStatsAPI.ini first and only falls back to DefaultStatsAPI.ini if missing.
    let active_file = if ta_ini.exists() {
        &ta_ini
    } else if default_ini.exists() {
        &default_ini
    } else {
        return Some(StatsApiConfigStatus {
            ini_path: ta_ini,
            enabled: false,
            port: DEFAULT_PORT,
            packet_send_rate: 0,
        });
    };

    let contents = fs::read_to_string(active_file).unwrap_or_default();
    let (port, rate) = parse_exporter_section(&contents);

    Some(StatsApiConfigStatus {
        ini_path: ta_ini,
        enabled: rate > 0,
        port,
        packet_send_rate: rate,
    })
}

/// Creates or updates TAStatsAPI.ini while preserving existing keys and any non-zero PacketSendRate.
pub fn enable_stats_api() -> io::Result<StatsApiConfigStatus> {
    enable_stats_api_with_documents(None)
}

/// Creates or updates TAStatsAPI.ini using an optional Windows Known Folder `Documents` path.
pub fn enable_stats_api_with_documents(
    known_documents: Option<&Path>,
) -> io::Result<StatsApiConfigStatus> {
    let dir = discover_config_dir_with_documents(known_documents).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "Could not find Rocket League TAGame\\Config folder in Documents",
        )
    })?;

    let ta_ini = dir.join("TAStatsAPI.ini");
    let existing = if ta_ini.exists() {
        fs::read_to_string(&ta_ini)?
    } else {
        String::new()
    };

    let (current_port, current_rate) = parse_exporter_section(&existing);
    let target_port = if current_port == 0 {
        DEFAULT_PORT
    } else {
        current_port
    };
    let target_rate = if current_rate > 0 {
        current_rate
    } else {
        DEFAULT_SEND_RATE
    };

    let updated = upsert_exporter_section(&existing, target_port, target_rate);
    write_file(&ta_ini, &updated)?;

    Ok(StatsApiConfigStatus {
        ini_path: ta_ini,
        enabled: true,
        port: target_port,
        packet_send_rate: target_rate,
    })
}

fn write_file(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)
}

fn parse_exporter_section(contents: &str) -> (u16, u32) {
    let mut in_section = false;
    let mut port = DEFAULT_PORT;
    let mut rate = 0u32;

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line.eq_ignore_ascii_case(SECTION_HEADER);
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some((key, val)) = line.split_once('=') {
            let key = key.trim();
            let val = val.trim();
            if key.eq_ignore_ascii_case("Port") {
                if let Ok(p) = val.parse::<u16>() {
                    port = p;
                }
            } else if key.eq_ignore_ascii_case("PacketSendRate")
                && let Ok(r) = val.parse::<u32>()
            {
                rate = r;
            }
        }
    }

    (port, rate)
}

fn upsert_exporter_section(contents: &str, port: u16, rate: u32) -> String {
    let mut out = Vec::new();
    let mut found_section = false;
    let mut in_section = false;
    let mut wrote_port = false;
    let mut wrote_rate = false;

    for raw_line in contents.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_section {
                if !wrote_port {
                    out.push(format!("Port={port}"));
                }
                if !wrote_rate {
                    out.push(format!("PacketSendRate={rate}"));
                }
            }
            in_section = trimmed.eq_ignore_ascii_case(SECTION_HEADER);
            if in_section {
                found_section = true;
            }
            out.push(raw_line.to_string());
            continue;
        }

        if in_section && let Some((key, _)) = trimmed.split_once('=') {
            let key = key.trim();
            if key.eq_ignore_ascii_case("Port") {
                out.push(format!("Port={port}"));
                wrote_port = true;
                continue;
            }
            if key.eq_ignore_ascii_case("PacketSendRate") {
                out.push(format!("PacketSendRate={rate}"));
                wrote_rate = true;
                continue;
            }
        }

        out.push(raw_line.to_string());
    }

    if in_section {
        if !wrote_port {
            out.push(format!("Port={port}"));
        }
        if !wrote_rate {
            out.push(format!("PacketSendRate={rate}"));
        }
    } else if !found_section {
        if !out.is_empty() && !out.last().is_some_and(|l| l.is_empty()) {
            out.push(String::new());
        }
        out.push(SECTION_HEADER.to_string());
        out.push(format!("Port={port}"));
        out.push(format!("PacketSendRate={rate}"));
    }

    format!("{}\r\n", out.join("\r\n"))
}
