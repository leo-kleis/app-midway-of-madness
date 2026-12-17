use std::collections::BTreeMap;
use crate::i18n::tr;
use crate::trf;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use log::{debug, error};
use serde_json::Value;
use tiny_http::{Response, Server};

use crate::history::MatchRecorder;

pub const DEFAULT_GSI_BIND: &str = "127.0.0.1:3000";
const MAX_PAYLOAD_BYTES: u64 = 4 * 1024 * 1024;
// Identificador de Dota 2 en Steam; viene en el bloque "provider" de cada paquete
const DOTA_APP_ID: u64 = 570;
// Dos heartbeats (15 s en el .cfg) mas margen
const GSI_STALE_AFTER: Duration = Duration::from_secs(35);
const RECORDER_TICK: Duration = Duration::from_secs(5);
const IGNORED_UTILITY_ITEMS: &[&str] = &["empty", "item_dark_carnival_souvenir_activator"];

#[derive(Debug, Clone, Default)]
pub struct GsiState {
    pub revision: u64,
    pub connected: bool,
    pub total_packets: u64,
    pub last_packet_at: Option<Instant>,
    pub in_match: bool,
    pub is_midway_mode: bool,
    pub map_name: String,
    pub custom_game_name: String,
    pub game_state: String,
    pub hero_internal_name: Option<String>,
    pub hero_level: Option<u32>,
    pub gold: Option<u32>,
    pub disarmed: bool,
    pub owned_items: BTreeMap<String, usize>,
    pub inventory_order: Vec<String>,
    pub bind_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GsiStatusKind {
    Error,
    Waiting,
    Connected,
    InMatch,
}

impl GsiState {
    pub fn status_kind(&self) -> GsiStatusKind {
        if self.bind_error.is_some() {
            GsiStatusKind::Error
        } else if !self.connected {
            GsiStatusKind::Waiting
        } else if self.in_match {
            GsiStatusKind::InMatch
        } else {
            GsiStatusKind::Connected
        }
    }

    pub fn status_summary(&self, bind_addr: &str) -> String {
        if let Some(err) = &self.bind_error {
            return trf!(
                "Sin conexión con Dota 2: no se pudo abrir {}. ¿Hay otra instancia abierta?",
                "No connection to Dota 2: {} could not be opened. Is another instance running?",
                err
            );
        }
        if !self.connected {
            return trf!("Esperando a Dota 2 en {}", "Waiting for Dota 2 on {}", bind_addr);
        }
        if !self.in_match {
            return tr("Dota 2 conectado, en el menú principal", "Dota 2 connected, in the main menu").to_string();
        }
        let mode = if self.is_midway_mode {
            "Midway of Madness"
        } else {
            tr("Partida de Dota 2", "Dota 2 match")
        };
        let phase = match self.game_state.as_str() {
            "DOTA_GAMERULES_STATE_WAIT_FOR_PLAYERS_TO_LOAD" => tr("cargando jugadores", "loading players"),
            "DOTA_GAMERULES_STATE_CUSTOM_GAME_SETUP" => tr("configurando partida", "setting up the match"),
            "DOTA_GAMERULES_STATE_HERO_SELECTION" => tr("selección de héroe", "hero selection"),
            "DOTA_GAMERULES_STATE_STRATEGY_TIME" => tr("estrategia", "strategy time"),
            "DOTA_GAMERULES_STATE_PRE_GAME" => tr("prepartida", "pre-game"),
            "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS" => tr("en curso", "in progress"),
            "DOTA_GAMERULES_STATE_POST_GAME" => tr("fin de partida", "post-game"),
            other if !other.is_empty() => other,
            _ => tr("activa", "active"),
        };
        format!("{mode}, {phase}")
    }

    // Tiempo restante antes de considerar perdida la señal (None si no aplica)
    pub fn time_until_stale(&self, now: Instant) -> Option<Duration> {
        let last = self.last_packet_at?;
        if !self.connected {
            return None;
        }
        Some(GSI_STALE_AFTER.saturating_sub(now.saturating_duration_since(last)))
    }

    // Dota envia heartbeat cada 15 s; sin paquetes por mas tiempo, el juego se cerro o se colgo
    pub fn mark_disconnected(&mut self) {
        *self = GsiState {
            revision: self.revision,
            total_packets: self.total_packets,
            ..GsiState::default()
        };
    }
}

// El grabador de partidas recibe cada paquete en este mismo hilo (incluidos los heartbeats)
pub fn spawn_gsi_listener<F>(
    bind_addr: String,
    shared: Arc<Mutex<GsiState>>,
    mut recorder: Option<MatchRecorder>,
    on_change: F,
) where
    F: Fn() + Send + Sync + 'static,
{
    thread::spawn(move || {
        let server = match Server::http(&bind_addr) {
            Ok(s) => s,
            Err(err) => {
                error!("No se pudo abrir el listener GSI en {bind_addr}: {err}");
                if let Ok(mut guard) = shared.lock() {
                    guard.bind_error = Some(format!("{bind_addr} ({err})"));
                    // La UI solo copia el estado cuando cambia la revision
                    guard.revision = guard.revision.saturating_add(1);
                }
                on_change();
                return;
            }
        };

        loop {
            // Con timeout para que el grabador pueda cerrar una partida si Dota deja de enviar
            let mut request = match server.recv_timeout(RECORDER_TICK) {
                Ok(Some(request)) => request,
                Ok(None) => {
                    if let Some(recorder) = recorder.as_mut() {
                        recorder.tick();
                    }
                    continue;
                }
                Err(err) => {
                    error!("El listener GSI se detuvo: {err}");
                    // Sin este aviso la UI seguiria "esperando a Dota 2" sin decir por que
                    if let Ok(mut guard) = shared.lock() {
                        guard.bind_error = Some(format!("{bind_addr} ({err})"));
                        guard.revision = guard.revision.saturating_add(1);
                    }
                    on_change();
                    break;
                }
            };
            let mut body = String::new();
            let read_result = request
                .as_reader()
                .take(MAX_PAYLOAD_BYTES)
                .read_to_string(&mut body);
            if let Err(err) = request.respond(Response::from_string("ok")) {
                debug!("No se pudo responder a Dota 2: {err}");
            }

            if let Err(err) = read_result {
                debug!("Cuerpo GSI ilegible: {err}");
                continue;
            }
            if body.trim().is_empty() {
                continue;
            }

            let payload = match serde_json::from_str::<Value>(&body) {
                Ok(payload) => payload,
                Err(err) => {
                    debug!("Payload GSI no es JSON valido: {err}");
                    continue;
                }
            };

            // El puerto lo puede usar cualquier programa o pagina web de este equipo: un JSON
            // ajeno se leeria como "Dota fuera de partida", cerraria la partida que se esta
            // grabando y ocultaria el overlay
            if payload.pointer("/provider/appid").and_then(Value::as_u64) != Some(DOTA_APP_ID) {
                debug!("Paquete descartado: no viene de Dota 2");
                continue;
            }

            if let Some(recorder) = recorder.as_mut() {
                recorder.ingest(&payload);
                recorder.tick();
            }
            let updated = parse_payload(&payload);
            let should_repaint = {
                if let Ok(mut guard) = shared.lock() {
                    let changed = guard.connected != updated.connected
                        || guard.in_match != updated.in_match
                        || guard.is_midway_mode != updated.is_midway_mode
                        || guard.game_state != updated.game_state
                        || guard.hero_internal_name != updated.hero_internal_name
                        || guard.hero_level != updated.hero_level
                        || guard.gold != updated.gold
                        || guard.disarmed != updated.disarmed
                        || guard.owned_items != updated.owned_items
                        || guard.inventory_order != updated.inventory_order
                        // Tras un silencio largo la UI dio a Dota por cerrado: el primer paquete
                        // le avisa aunque sea igual al ultimo que llego
                        || guard.last_packet_at.is_none_or(|at| at.elapsed() >= GSI_STALE_AFTER);

                    let packets = guard.total_packets.saturating_add(1);
                    let next_revision = if changed || packets == 1 {
                        guard.revision.saturating_add(1)
                    } else {
                        guard.revision
                    };
                    *guard = updated;
                    guard.total_packets = packets;
                    guard.revision = next_revision;
                    changed || packets == 1
                } else {
                    false
                }
            };

            if should_repaint {
                on_change();
            }
        }
    });
}

fn parse_payload(v: &Value) -> GsiState {
    let map = v.get("map").and_then(Value::as_object);
    let game_state = map
        .and_then(|m| m.get("game_state"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let map_name = map
        .and_then(|m| m.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let custom_game_name = map
        .and_then(|m| m.get("customgamename"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let in_match = !game_state.is_empty() && game_state != "DOTA_GAMERULES_STATE_DISCONNECT";
    let is_midway_mode = in_match
        && (custom_game_name
            .to_ascii_lowercase()
            .contains("dark_carnival")
            || map_name.eq_ignore_ascii_case("camp"));

    let hero = v.get("hero").and_then(Value::as_object);
    let hero_internal_name = hero
        .and_then(|h| h.get("name"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let hero_level = hero
        .and_then(|h| h.get("level"))
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());
    let disarmed = hero
        .and_then(|h| h.get("disarmed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let gold = v
        .get("player")
        .and_then(|p| p.get("gold"))
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());

    let mut owned_items: BTreeMap<String, usize> = BTreeMap::new();
    let mut inventory_order = Vec::new();
    if let Some(items_obj) = v.get("items").and_then(Value::as_object) {
        let mut slot_keys: Vec<&String> = items_obj
            .keys()
            .filter(|k| k.starts_with("slot") || k.starts_with("stash"))
            .collect();
        slot_keys.sort();

        for slot in slot_keys {
            if let Some(name) = items_obj
                .get(slot)
                .and_then(|entry| entry.get("name"))
                .and_then(Value::as_str)
                && !name.is_empty()
                && !IGNORED_UTILITY_ITEMS.contains(&name)
            {
                *owned_items.entry(name.to_string()).or_insert(0) += 1;
                inventory_order.push(name.to_string());
            }
        }
    }

    GsiState {
        revision: 0,
        connected: true,
        total_packets: 0,
        last_packet_at: Some(Instant::now()),
        in_match,
        is_midway_mode,
        map_name,
        custom_game_name,
        game_state,
        hero_internal_name,
        hero_level,
        gold,
        disarmed,
        owned_items,
        inventory_order,
        bind_error: None,
    }
}
