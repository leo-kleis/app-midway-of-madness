//! Huella de las fuentes de datos: si cambia respecto de la guardada en el dataset, hay
//! datos nuevos que extraer (Steam actualizo Dota o GameTracking publico un cambio).

use std::fs;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use log::warn;
use ureq::Agent;

use crate::models::SourceFingerprint;

pub const GAMETRACKING_RAW_BASE: &str =
    "https://raw.githubusercontent.com/SteamDatabase/GameTracking-Dota2/master";
pub const ITEM_POOL_REPO_PATH: &str = "game/dota/pak01_dir/scripts/dark_carnival_game_mode_item_pool.vdata";
const HTTP_BODY_LIMIT_BYTES: u64 = 8 * 1024 * 1024;
pub const USER_AGENT: &str = concat!("midway-overlay/", env!("CARGO_PKG_VERSION"));
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
pub const NO_DOTA_FINGERPRINT: &str = "sin-dota";

// Archivos de la instalacion de Dota que lee el extractor
const WATCHED_FILES: [&str; 4] = [
    "game/dota/pak01_dir.vpk",
    "game/dota_addons/dark_carnival/resource/addon_spanish.txt",
    "game/dota_addons/dark_carnival/resource/addon_latam.txt",
    "game/dota_addons/dark_carnival/resource/addon_english.txt",
];
const WATCHED_DIRS: [&str; 1] = ["game/dota_addons/dark_carnival/scripts/npc"];

pub fn http_agent() -> Agent {
    Agent::config_builder()
        .timeout_global(Some(HTTP_TIMEOUT))
        .build()
        .new_agent()
}

pub fn current_fingerprint(dota_dir: Option<&Path>, agent: &Agent) -> SourceFingerprint {
    SourceFingerprint {
        local: dota_dir.map_or_else(|| NO_DOTA_FINGERPRINT.to_owned(), local_fingerprint),
        remote: remote_fingerprint(agent),
    }
}

// Tamano y fecha de modificacion de cada archivo vigilado, resumidos en un hash FNV-1a
pub fn local_fingerprint(dota_dir: &Path) -> String {
    let mut entries: Vec<String> = Vec::new();
    for rel in WATCHED_FILES {
        entries.push(describe_file(&dota_dir.join(rel), rel));
    }
    for rel in WATCHED_DIRS {
        let Ok(read) = fs::read_dir(dota_dir.join(rel)) else {
            entries.push(format!("{rel}:ausente"));
            continue;
        };
        let mut files: Vec<_> = read.filter_map(Result::ok).map(|e| e.path()).collect();
        files.sort();
        for file in files {
            let label = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            entries.push(describe_file(&file, &label));
        }
    }
    format!("{:016x}", fnv1a(entries.join("\n").as_bytes()))
}

fn describe_file(path: &Path, label: &str) -> String {
    match fs::metadata(path) {
        Ok(meta) => {
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            format!("{label}:{}:{modified}", meta.len())
        }
        Err(_) => format!("{label}:ausente"),
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    bytes
        .iter()
        .fold(OFFSET, |hash, b| (hash ^ u64::from(*b)).wrapping_mul(PRIME))
}

// Hash del pool de items y Recuerdos publicado en GameTracking. Se descarga el archivo crudo
// (raw.githubusercontent.com no tiene el limite de consultas de la API de GitHub)
pub fn remote_fingerprint(agent: &Agent) -> Option<String> {
    let url = format!("{GAMETRACKING_RAW_BASE}/{ITEM_POOL_REPO_PATH}");
    let body = agent
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .call()
        .inspect_err(|err| warn!("No se pudo consultar GameTracking: {err}"))
        .ok()?
        .body_mut()
        .with_config()
        .limit(HTTP_BODY_LIMIT_BYTES)
        .read_to_string()
        .ok()?;
    Some(content_fingerprint(&body))
}

pub fn content_fingerprint(text: &str) -> String {
    format!("{:016x}", fnv1a(text.as_bytes()))
}

// Hay datos nuevos si cambio algo que se pudo medir; si no hay red, solo cuenta lo local
pub fn has_changes(saved: Option<&SourceFingerprint>, current: &SourceFingerprint) -> bool {
    let Some(saved) = saved else {
        return true;
    };
    let remote_changed = match (&saved.remote, &current.remote) {
        (Some(a), Some(b)) => a != b,
        _ => false,
    };
    saved.local != current.local || remote_changed
}
