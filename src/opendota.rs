//! Datos publicos de una partida en OpenDota (https://docs.opendota.com): los jugadores con su
//! heroe, sus items finales y sus numeros. Dota solo le informa a la app los datos del jugador
//! local; esto completa el historial con los demas. Cada partida se consulta una vez y la
//! respuesta queda guardada junto al historial.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ureq::Agent;

use crate::freshness::USER_AGENT;
use crate::history::history_dir;

const API_MATCHES: &str = "https://api.opendota.com/api/matches";
const BODY_LIMIT_BYTES: u64 = 4 * 1024 * 1024;
const CACHE_DIR: &str = "opendota";
const HTTP_NOT_FOUND: u16 = 404;
const HTTP_TOO_MANY_REQUESTS: u16 = 429;
// OpenDota numera los lugares de Dire desde 128; en los eventos y el chat de la partida van
// despues de los 5 de Radiant
const DIRE_SLOT_BASE: i64 = 128;
const PLAYERS_PER_TEAM: i64 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchPlayers {
    pub players: Vec<PublicPlayer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicPlayer {
    // Numero del jugador en los eventos y el chat de la partida
    pub player_id: i64,
    // Nombre publico; vacio si el jugador no comparte sus partidas
    pub name: Option<String>,
    // Id numerico del heroe en Dota
    pub hero_id: u32,
    pub level: u32,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub net_worth: u32,
    // Ids numericos de los items en cada casilla (0 = vacia)
    pub items: Vec<u32>,
    pub backpack: Vec<u32>,
}

#[derive(Debug)]
pub enum FetchError {
    // OpenDota todavia no tiene la partida (tarda un poco despues de terminar)
    NotAvailable,
    RateLimited,
    Other(String),
}

// Solo los campos que usa la app; la respuesta trae muchos mas
#[derive(Deserialize)]
struct ApiMatch {
    #[serde(default)]
    players: Vec<ApiPlayer>,
}

#[derive(Deserialize)]
struct ApiPlayer {
    player_slot: i64,
    #[serde(default)]
    personaname: Option<String>,
    #[serde(default)]
    hero_id: Option<i64>,
    #[serde(default)]
    level: Option<i64>,
    #[serde(default)]
    kills: Option<i64>,
    #[serde(default)]
    deaths: Option<i64>,
    #[serde(default)]
    assists: Option<i64>,
    #[serde(default)]
    net_worth: Option<i64>,
    #[serde(default)]
    item_0: Option<i64>,
    #[serde(default)]
    item_1: Option<i64>,
    #[serde(default)]
    item_2: Option<i64>,
    #[serde(default)]
    item_3: Option<i64>,
    #[serde(default)]
    item_4: Option<i64>,
    #[serde(default)]
    item_5: Option<i64>,
    #[serde(default)]
    backpack_0: Option<i64>,
    #[serde(default)]
    backpack_1: Option<i64>,
    #[serde(default)]
    backpack_2: Option<i64>,
}

// Los numeros llegan como enteros que pueden faltar o venir nulos
fn count(value: Option<i64>) -> u32 {
    value.and_then(|v| u32::try_from(v).ok()).unwrap_or(0)
}

impl From<ApiPlayer> for PublicPlayer {
    fn from(api: ApiPlayer) -> Self {
        let player_id = if api.player_slot >= DIRE_SLOT_BASE {
            api.player_slot - DIRE_SLOT_BASE + PLAYERS_PER_TEAM
        } else {
            api.player_slot
        };
        Self {
            player_id,
            name: api.personaname.filter(|name| !name.trim().is_empty()),
            hero_id: count(api.hero_id),
            level: count(api.level),
            kills: count(api.kills),
            deaths: count(api.deaths),
            assists: count(api.assists),
            net_worth: count(api.net_worth),
            items: [api.item_0, api.item_1, api.item_2, api.item_3, api.item_4, api.item_5].map(count).to_vec(),
            backpack: [api.backpack_0, api.backpack_1, api.backpack_2].map(count).to_vec(),
        }
    }
}

// `match_id` es el id de la partida en Dota (map.matchid)
pub fn fetch_match_players(agent: &Agent, match_id: &str) -> Result<MatchPlayers, FetchError> {
    // El id viaja en la direccion: solo se aceptan digitos
    if match_id.is_empty() || !match_id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(FetchError::NotAvailable);
    }
    let mut response = agent
        .get(format!("{API_MATCHES}/{match_id}"))
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|err| match err {
            ureq::Error::StatusCode(HTTP_NOT_FOUND) => FetchError::NotAvailable,
            ureq::Error::StatusCode(HTTP_TOO_MANY_REQUESTS) => FetchError::RateLimited,
            other => FetchError::Other(other.to_string()),
        })?;
    let body = response
        .body_mut()
        .with_config()
        .limit(BODY_LIMIT_BYTES)
        .read_to_string()
        .map_err(|err| FetchError::Other(err.to_string()))?;
    let parsed: ApiMatch = serde_json::from_str(&body).map_err(|err| FetchError::Other(err.to_string()))?;
    if parsed.players.is_empty() {
        return Err(FetchError::NotAvailable);
    }
    Ok(MatchPlayers { players: parsed.players.into_iter().map(PublicPlayer::from).collect() })
}

fn cache_path(data_root: &Path, record_id: &str) -> PathBuf {
    history_dir(data_root).join(CACHE_DIR).join(format!("{record_id}.json"))
}

pub fn load_cached(data_root: &Path, record_id: &str) -> Option<MatchPlayers> {
    let raw = fs::read_to_string(cache_path(data_root, record_id)).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_cached(data_root: &Path, record_id: &str, players: &MatchPlayers) -> io::Result<()> {
    let path = cache_path(data_root, record_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(players).map_err(io::Error::other)?)?;
    fs::rename(&tmp, &path)
}
