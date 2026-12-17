//! Historial de partidas: el grabador recibe cada paquete GSI y arma un resumen por partida
//! (items en orden, oro ganado, efectos del heroe, eventos). Guarda en <datos>/history.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use log::{info, warn};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const HISTORY_DIR: &str = "history";
// Versiones anteriores guardaban aqui cada paquete de Dota para diagnostico
const OBSOLETE_RAW_DIR: &str = "raw";
// Sin id de partida, una sin terminar se retoma solo si los paquetes vuelven dentro de este plazo
const RESUME_WITHIN_SECS: i64 = 30 * 60;
// El chat (incluidos comandos como -gold) se guarda aparte de los eventos de la partida
const CHAT_EVENT_TYPE: &str = "chat_message";
// Hora del evento en el reloj de la partida, agregada al guardarlo (los eventos traen game_time)
pub const EVENT_CLOCK_KEY: &str = "clock";
// Avisos del sistema que no dicen nada de la partida (pausas, consejos, bienvenida)
const IGNORED_EVENT_TYPES: [&str; 1] = ["tip"];
const IGNORED_SYSTEM_MESSAGES: [&str; 5] = [
    "CHAT_MESSAGE_PAUSE_COUNTDOWN",
    "CHAT_MESSAGE_UNPAUSE_COUNTDOWN",
    "CHAT_MESSAGE_YOUPAUSED",
    "CHAT_MESSAGE_UNPAUSED",
    "CHAT_MESSAGE_NEW_PLAYER_REMINDER",
];
// Sin paquetes por mas tiempo (Dota manda heartbeat cada 15 s), la partida se da por cerrada
const MATCH_STALE_AFTER: Duration = Duration::from_secs(60);
const AUTOSAVE_EVERY: Duration = Duration::from_secs(30);
const GAME_MATCH_ID_UNKNOWN: &str = "0";
// Inventario de Dota: 6 casillas principales y 3 de mochila
pub const HERO_SLOT_COUNT: usize = 9;
// Los numeros de jugador de Dire van despues de los 5 de Radiant
const PLAYERS_PER_TEAM: i64 = 5;
const EMPTY_SLOT: &str = "empty";
const SOUVENIR_ACTIVATOR: &str = "item_dark_carnival_souvenir_activator";
// El Huevo fragil no se vende ni se usa: se entrega en la sala de espera, antes de una fase, a
// cambio de oro que llega de golpe, o se pierde
pub const FRAGILE_EGG: &str = "item_dark_carnival_fragile_egg";
const EGG_REWARDS: [u32; 2] = [500, 1000];
// El huevo y el oro pueden cambiar en paquetes distintos, separados por un instante
const EGG_REWARD_WINDOW: Duration = Duration::from_secs(3);
// Ranuras que forman el inventario; teleport0 queda fuera (los pergaminos son consumibles)
const INVENTORY_SLOT_PREFIXES: [&str; 3] = ["slot", "stash", "neutral"];
// Desglose oficial del oro ganado: vender items no suma en ninguno de estos
const GOLD_EARNED_FIELDS: [&str; 5] = [
    "gold_from_creep_kills",
    "gold_from_hero_kills",
    "gold_from_income",
    "gold_from_shared",
    "gold_from_summon_kills",
];
// Midway pasa por la presentacion de equipos y la carga del mapa entre la estrategia y la partida:
// si no se cuentan, la grabacion se corta y empieza otra
const ACTIVE_STATES: [&str; 6] = [
    "DOTA_GAMERULES_STATE_STRATEGY_TIME",
    "DOTA_GAMERULES_STATE_TEAM_SHOWCASE",
    "DOTA_GAMERULES_STATE_WAIT_FOR_MAP_TO_LOAD",
    "DOTA_GAMERULES_STATE_PRE_GAME",
    "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS",
    "DOTA_GAMERULES_STATE_POST_GAME",
];
const POST_GAME_STATE: &str = "DOTA_GAMERULES_STATE_POST_GAME";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchResult {
    Win,
    Loss,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemEventKind {
    // Aparece sin que desaparezca nada: compra o recogida
    Acquired,
    // Aparece mientras desaparecen otros en el mismo paquete: armado con componentes
    Crafted,
    // Desaparece: vendido, consumido o usado como componente
    Removed,
    // El Huevo fragil se entrego a cambio de oro
    Delivered,
    // El Huevo fragil desaparecio sin dar oro
    Lost,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemEvent {
    pub clock: i64,
    pub item: String,
    pub kind: ItemEventKind,
    // Oro recibido al entregar el Huevo fragil
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reward_gold: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModifierEvent {
    pub clock: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub clock: i64,
    pub player_id: i64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchRecord {
    pub id: String,
    // Id de la partida en Dota (map.matchid). Identifica la partida al reconectar. En partidas
    // locales de prueba Dota manda "0": se guarda solo si trae uno real
    pub game_match_id: Option<String>,
    pub started_at: i64,
    pub ended_at: i64,
    pub finished: bool,
    pub duration_secs: i64,
    pub hero: String,
    pub hero_level: u32,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub last_hits: u32,
    pub denies: u32,
    pub gold_earned: u32,
    pub gpm: u32,
    pub xpm: u32,
    pub team: String,
    pub result: MatchResult,
    pub radiant_score: u32,
    pub dire_score: u32,
    pub items: Vec<ItemEvent>,
    pub final_items: Vec<String>,
    // Contenido de slot0..slot8 al final ("" = vacia), en el orden en que Dota los muestra
    #[serde(default)]
    pub final_slots: Vec<String>,
    // Tu nombre y PlayerID: Dota solo informa los del jugador local
    #[serde(default)]
    pub player_name: String,
    // Tu numero de jugador en los eventos y el chat. Las partidas guardadas antes lo tomaban de
    // otro campo de Dota (player_slot) que no calza con los eventos: ahi queda vacio
    #[serde(default)]
    pub local_player_id: Option<i64>,
    // Efectos nuevos del heroe (permanent_buffs): aqui aparecerian los Recuerdos si Dota los envia
    pub modifiers: Vec<ModifierEvent>,
    pub events: Vec<Value>,
    #[serde(default)]
    pub chat: Vec<ChatMessage>,
}

// Avisa a la UI que hay partidas nuevas o actualizadas para recargar la lista
#[derive(Debug, Clone, Default)]
pub struct HistorySignal(Arc<AtomicU64>);

impl HistorySignal {
    pub fn revision(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn bump(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

struct ActiveMatch {
    record: MatchRecord,
    inventory: BTreeMap<String, usize>,
    modifiers: BTreeSet<String>,
    events: HashSet<String>,
    // Oro del paquete anterior y la ultima vez que subio de golpe (cuando y cuanto)
    gold: Option<u32>,
    gold_jump: Option<(Instant, u32)>,
    // Huevo que desaparecio sin oro a la vista todavia: indice de su evento y cuando fue
    egg_pending: Option<(usize, Instant)>,
    last_packet: Instant,
    last_save: Instant,
}

pub struct MatchRecorder {
    dir: PathBuf,
    signal: HistorySignal,
    active: Option<ActiveMatch>,
    // Ya se reviso que la ultima partida guardada no se puede retomar (evita releer el historial
    // con cada paquete mientras Dota sigue en la pantalla final)
    resume_ruled_out: bool,
}

impl MatchRecorder {
    pub fn new(data_root: &Path, signal: HistorySignal) -> Self {
        let dir = data_root.join(HISTORY_DIR);
        if let Err(err) = fs::create_dir_all(&dir) {
            warn!("No se pudo crear {}: {err}", dir.display());
        }
        remove_obsolete_raw(&dir);
        Self { dir, signal, active: None, resume_ruled_out: false }
    }

    pub fn ingest(&mut self, payload: &Value) {
        let map = payload.get("map");
        let state = map.and_then(|m| m.get("game_state")).and_then(Value::as_str).unwrap_or_default();
        let custom = map.and_then(|m| m.get("customgamename")).and_then(Value::as_str).unwrap_or_default();
        let map_name = map.and_then(|m| m.get("name")).and_then(Value::as_str).unwrap_or_default();
        let is_midway = custom.to_ascii_lowercase().contains("dark_carnival") || map_name.eq_ignore_ascii_case("camp");
        let has_hero = payload.pointer("/hero/name").and_then(Value::as_str).is_some_and(|n| !n.is_empty());
        let in_match = is_midway && has_hero && ACTIVE_STATES.contains(&state);

        if !in_match {
            // Salir sin que haya ganador (abandono, desconexion) deja la partida incompleta
            let has_result = self.active.as_ref().map(|a| a.record.result != MatchResult::Unknown);
            if let Some(has_result) = has_result {
                self.finish(has_result);
            }
            self.resume_ruled_out = false;
            return;
        }
        if self.active.is_none() && !self.resume_ruled_out {
            self.active = self.resume(payload, state != POST_GAME_STATE);
            self.resume_ruled_out = self.active.is_none();
        }
        if self.active.is_none() {
            // Tras guardar la partida, Dota sigue enviando paquetes en POST_GAME: no son otra partida
            if state == POST_GAME_STATE {
                return;
            }
            self.start(payload);
        }
        self.update(payload);
        if state == POST_GAME_STATE {
            self.finish(true);
        }
    }

    // Se llama periodicamente: cierra la partida si Dota dejo de enviar datos
    pub fn tick(&mut self) {
        if self.active.as_ref().is_some_and(|a| a.last_packet.elapsed() > MATCH_STALE_AFTER) {
            info!("Sin datos de Dota 2: la partida se guarda como incompleta");
            self.finish(false);
        }
    }

    // Al reconectarse a una partida, reiniciar la app o si Dota deja de enviar datos un rato, los
    // paquetes que siguen son de la misma partida: se continua su registro en el historial en
    // vez de abrir otro, que tomaria todo el inventario como recien comprado
    // `still_playing`: el paquete es de una partida en juego, no de su pantalla final
    fn resume(&self, payload: &Value, still_playing: bool) -> Option<ActiveMatch> {
        let match_id = payload
            .pointer("/map/matchid")
            .and_then(Value::as_str)
            .filter(|id| *id != GAME_MATCH_ID_UNKNOWN);
        let mut records = read_records(&self.dir).into_iter();
        let mut record = match match_id {
            // Dota identifica la partida: con el mismo id es la misma, pase el tiempo que pase.
            // Una ya cerrada se reabre si sigue en juego, para no tener dos registros de la misma;
            // en la pantalla final no, porque Dota repite ahi los paquetes de una partida terminada
            Some(id) => {
                records.find(|r| r.game_match_id.as_deref() == Some(id) && (still_playing || !r.finished))?
            }
            // Sin id (partida local de prueba) se deduce: la ultima sin terminar, con el mismo
            // heroe, el reloj mas adelante y hace poco
            None => {
                let hero = payload.pointer("/hero/name").and_then(Value::as_str).unwrap_or_default();
                let clock = payload.pointer("/map/clock_time").and_then(Value::as_i64).unwrap_or(0);
                let now = payload
                    .pointer("/provider/timestamp")
                    .and_then(Value::as_i64)
                    .unwrap_or_else(|| Timestamp::now().as_second());
                records.filter(|r| !r.finished).max_by_key(|r| r.started_at).filter(|r| {
                    r.game_match_id.is_none()
                        && r.hero == hero
                        && clock >= r.duration_secs
                        && (0..=RESUME_WITHIN_SECS).contains(&(now - r.ended_at))
                })?
            }
        };
        info!("Partida retomada: {}", record.id);
        record.finished = false;
        let mut inventory: BTreeMap<String, usize> = BTreeMap::new();
        for item in &record.final_items {
            *inventory.entry(item.clone()).or_insert(0) += 1;
        }
        let modifiers: BTreeSet<String> = record.modifiers.iter().map(|m| m.name.clone()).collect();
        // Los eventos se guardaron con su hora agregada: sin ella son el texto que Dota repite
        let events: HashSet<String> = record
            .events
            .iter()
            .map(|event| {
                let mut original = event.clone();
                if let Some(fields) = original.as_object_mut() {
                    fields.remove(EVENT_CLOCK_KEY);
                }
                original.to_string()
            })
            .collect();
        Some(ActiveMatch {
            record,
            inventory,
            modifiers,
            events,
            gold: None,
            gold_jump: None,
            egg_pending: None,
            last_packet: Instant::now(),
            last_save: Instant::now(),
        })
    }

    fn start(&mut self, payload: &Value) {
        let now = Timestamp::now().as_second();
        let started_at = payload.pointer("/provider/timestamp").and_then(Value::as_i64).unwrap_or(now);
        let id = match_id_from_time(started_at);
        info!("Partida iniciada: {id}");
        let record = MatchRecord {
            id,
            game_match_id: None,
            started_at,
            ended_at: started_at,
            finished: false,
            duration_secs: 0,
            hero: String::new(),
            hero_level: 0,
            kills: 0,
            deaths: 0,
            assists: 0,
            last_hits: 0,
            denies: 0,
            gold_earned: 0,
            gpm: 0,
            xpm: 0,
            team: String::new(),
            result: MatchResult::Unknown,
            radiant_score: 0,
            dire_score: 0,
            items: Vec::new(),
            final_items: Vec::new(),
            final_slots: Vec::new(),
            player_name: String::new(),
            local_player_id: None,
            modifiers: Vec::new(),
            events: Vec::new(),
            chat: Vec::new(),
        };
        self.active = Some(ActiveMatch {
            record,
            inventory: BTreeMap::new(),
            modifiers: BTreeSet::new(),
            events: HashSet::new(),
            gold: None,
            gold_jump: None,
            egg_pending: None,
            last_packet: Instant::now(),
            last_save: Instant::now(),
        });
    }

    fn update(&mut self, payload: &Value) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        active.last_packet = Instant::now();
        let clock = payload.pointer("/map/clock_time").and_then(Value::as_i64).unwrap_or(0);
        // Los eventos traen game_time, que corre adelantado al reloj de la partida (clock_time)
        // por un desfase propio de cada partida
        let clock_offset = payload.pointer("/map/game_time").and_then(Value::as_i64).map_or(0, |game_time| game_time - clock);
        let mut changed = false;
        let rec = &mut active.record;

        if let Some(id) = payload.pointer("/map/matchid").and_then(Value::as_str)
            && id != GAME_MATCH_ID_UNKNOWN
        {
            rec.game_match_id = Some(id.to_owned());
        }
        if let Some(ts) = payload.pointer("/provider/timestamp").and_then(Value::as_i64) {
            rec.ended_at = ts;
        }
        rec.duration_secs = rec.duration_secs.max(clock);
        if let Some(hero) = payload.pointer("/hero/name").and_then(Value::as_str) {
            rec.hero = hero.to_owned();
        }
        let num = |path: &str| payload.pointer(path).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
        rec.hero_level = rec.hero_level.max(num("/hero/level").unwrap_or(0));
        for (field, path) in [
            (&mut rec.kills, "/player/kills"),
            (&mut rec.deaths, "/player/deaths"),
            (&mut rec.assists, "/player/assists"),
            (&mut rec.last_hits, "/player/last_hits"),
            (&mut rec.denies, "/player/denies"),
            (&mut rec.gpm, "/player/gpm"),
            (&mut rec.xpm, "/player/xpm"),
            (&mut rec.radiant_score, "/map/radiant_score"),
            (&mut rec.dire_score, "/map/dire_score"),
        ] {
            if let Some(value) = num(path) {
                *field = value;
            }
        }
        let earned: u32 = GOLD_EARNED_FIELDS
            .iter()
            .filter_map(|f| num(&format!("/player/{f}")))
            .fold(0, u32::saturating_add);
        rec.gold_earned = rec.gold_earned.max(earned);
        if let Some(name) = payload.pointer("/player/name").and_then(Value::as_str)
            && !name.is_empty()
        {
            rec.player_name = name.to_owned();
        }
        // Los eventos y el chat numeran a los jugadores por su lugar en el equipo (team_slot);
        // player_slot es otra numeracion (comprobado contra los datos publicos de las partidas)
        if let Some(slot) = payload.pointer("/player/team_slot").and_then(Value::as_i64) {
            let dire = payload
                .pointer("/player/team_name")
                .and_then(Value::as_str)
                .is_some_and(|team| team.eq_ignore_ascii_case("dire"));
            rec.local_player_id = Some(if dire { slot + PLAYERS_PER_TEAM } else { slot });
        }
        let slots = read_hero_slots(payload);
        if !slots.is_empty() && slots != rec.final_slots {
            rec.final_slots = slots;
            changed = true;
        }
        if let Some(team) = payload.pointer("/player/team_name").and_then(Value::as_str) {
            rec.team = team.to_owned();
        }
        if let Some(winner) = payload.pointer("/map/win_team").and_then(Value::as_str)
            && winner != "none"
        {
            rec.result = if winner.eq_ignore_ascii_case(&rec.team) { MatchResult::Win } else { MatchResult::Loss };
        }

        // Oro que sube de golpe entre dos paquetes: asi se reconoce la entrega del huevo
        let gold = num("/player/gold");
        if let (Some(before), Some(now)) = (active.gold, gold)
            && now >= before.saturating_add(EGG_REWARDS[0])
        {
            active.gold_jump = Some((Instant::now(), now - before));
        }
        if gold.is_some() {
            active.gold = gold;
        }

        // Inventario: lo que aparece y desaparece entre paquetes
        let inventory = read_inventory(payload);
        let added = multiset_diff(&inventory, &active.inventory);
        let removed = multiset_diff(&active.inventory, &inventory);
        if !added.is_empty() || !removed.is_empty() {
            let kind = if removed.is_empty() { ItemEventKind::Acquired } else { ItemEventKind::Crafted };
            for item in removed {
                let (gone, reward_gold) = if item == FRAGILE_EGG {
                    match active.gold_jump.take_if(|(at, _)| at.elapsed() <= EGG_REWARD_WINDOW) {
                        Some((_, gained)) => (ItemEventKind::Delivered, Some(egg_reward(gained))),
                        None => {
                            // Puede que el oro llegue en el paquete siguiente
                            active.egg_pending = Some((rec.items.len(), Instant::now()));
                            (ItemEventKind::Lost, None)
                        }
                    }
                } else {
                    (ItemEventKind::Removed, None)
                };
                rec.items.push(ItemEvent { clock, item, kind: gone, reward_gold });
            }
            for item in added {
                rec.items.push(ItemEvent { clock, item, kind, reward_gold: None });
            }
            rec.final_items = inventory.iter().flat_map(|(k, n)| std::iter::repeat_n(k.clone(), *n)).collect();
            active.inventory = inventory;
            changed = true;
        }

        if let Some((index, lost_at)) = active.egg_pending {
            if let Some((_, gained)) = active.gold_jump.take_if(|(at, _)| *at >= lost_at) {
                if let Some(event) = rec.items.get_mut(index) {
                    event.kind = ItemEventKind::Delivered;
                    event.reward_gold = Some(egg_reward(gained));
                }
                active.egg_pending = None;
                changed = true;
            } else if lost_at.elapsed() > EGG_REWARD_WINDOW {
                active.egg_pending = None;
            }
        }

        if let Some(buffs) = payload.pointer("/hero/permanent_buffs").and_then(Value::as_object) {
            for name in buffs.keys() {
                if active.modifiers.insert(name.clone()) {
                    rec.modifiers.push(ModifierEvent { clock, name: name.clone() });
                    changed = true;
                }
            }
        }
        if let Some(events) = payload.get("events").and_then(Value::as_array) {
            for event in events {
                // Dota repite los eventos recientes en varios paquetes: se guardan una vez
                if !active.events.insert(event.to_string()) {
                    continue;
                }
                if is_ignored_event(event) {
                    continue;
                }
                changed = true;
                let event_clock = event.get("game_time").and_then(Value::as_i64).map_or(clock, |at| at - clock_offset);
                if event.get("event_type").and_then(Value::as_str) == Some(CHAT_EVENT_TYPE) {
                    rec.chat.push(ChatMessage {
                        clock: event_clock,
                        player_id: event.get("player_id").and_then(Value::as_i64).unwrap_or(-1),
                        message: event.get("message").and_then(Value::as_str).unwrap_or_default().to_owned(),
                    });
                } else {
                    let mut saved = event.clone();
                    if let Some(fields) = saved.as_object_mut() {
                        fields.insert(EVENT_CLOCK_KEY.to_owned(), Value::from(event_clock));
                    }
                    rec.events.push(saved);
                }
            }
        }

        if changed || active.last_save.elapsed() > AUTOSAVE_EVERY {
            active.last_save = Instant::now();
            save_record(&self.dir, rec);
            self.signal.bump();
        }
    }

    fn finish(&mut self, finished: bool) {
        // Cerrada o no, lo que llegue despues puede ser la misma partida que vuelve
        self.resume_ruled_out = false;
        if let Some(mut active) = self.active.take() {
            active.record.finished = finished;
            save_record(&self.dir, &active.record);
            info!("Partida guardada: {}", active.record.id);
            self.signal.bump();
        }
    }
}

// Mensaje de sistema de un "generic_event" (viene como JSON dentro de un texto): su tipo y los
// jugadores que nombra
pub fn system_message(event: &Value) -> Option<Value> {
    match event.get("data")? {
        Value::String(text) => serde_json::from_str(text).ok(),
        other => Some(other.clone()),
    }
}

pub fn system_message_type(event: &Value) -> Option<String> {
    system_message(event)?.get("type").and_then(Value::as_str).map(str::to_owned)
}

fn is_ignored_event(event: &Value) -> bool {
    let kind = event.get("event_type").and_then(Value::as_str).unwrap_or_default();
    IGNORED_EVENT_TYPES.contains(&kind)
        || system_message_type(event).is_some_and(|t| IGNORED_SYSTEM_MESSAGES.contains(&t.as_str()))
}

fn read_hero_slots(payload: &Value) -> Vec<String> {
    let Some(items) = payload.get("items").and_then(Value::as_object) else {
        return Vec::new();
    };
    (0..HERO_SLOT_COUNT)
        .map(|i| {
            items
                .get(&format!("slot{i}"))
                .and_then(|entry| entry.get("name"))
                .and_then(Value::as_str)
                .filter(|name| *name != EMPTY_SLOT)
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

fn read_inventory(payload: &Value) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let Some(items) = payload.get("items").and_then(Value::as_object) else {
        return out;
    };
    for (slot, entry) in items {
        if !INVENTORY_SLOT_PREFIXES.iter().any(|p| slot.starts_with(p)) || slot.starts_with("preserved") {
            continue;
        }
        if let Some(name) = entry.get("name").and_then(Value::as_str)
            && name != EMPTY_SLOT
            && name != SOUVENIR_ACTIVATOR
        {
            *out.entry(name.to_owned()).or_insert(0) += 1;
        }
    }
    out
}

// La recompensa del huevo que calza con el oro ganado de golpe (que puede traer algo de ingreso)
fn egg_reward(gained: u32) -> u32 {
    EGG_REWARDS.iter().copied().filter(|reward| *reward <= gained).max().unwrap_or(EGG_REWARDS[0])
}

// Elementos de `a` que sobran respecto de `b`, contando repetidos
fn multiset_diff(a: &BTreeMap<String, usize>, b: &BTreeMap<String, usize>) -> Vec<String> {
    a.iter()
        .flat_map(|(item, &count)| {
            let extra = count.saturating_sub(b.get(item).copied().unwrap_or(0));
            std::iter::repeat_n(item.clone(), extra)
        })
        .collect()
}

// Versiones anteriores guardaban cada paquete de Dota en history/raw para diagnostico (unos 8 MB
// por dia de juego) y nada los leia: se borra lo que haya quedado
fn remove_obsolete_raw(dir: &Path) {
    let raw = dir.join(OBSOLETE_RAW_DIR);
    if !raw.is_dir() {
        return;
    }
    match fs::remove_dir_all(&raw) {
        Ok(()) => info!("Diagnostico antiguo borrado: {}", raw.display()),
        Err(err) => warn!("No se pudo borrar {}: {err}", raw.display()),
    }
}

fn save_record(dir: &Path, record: &MatchRecord) {
    let path = dir.join(format!("{}.json", record.id));
    let tmp = path.with_extension("tmp");
    let result = serde_json::to_vec_pretty(record)
        .map_err(std::io::Error::other)
        .and_then(|bytes| fs::write(&tmp, bytes))
        .and_then(|()| fs::rename(&tmp, &path));
    if let Err(err) = result {
        warn!("No se pudo guardar la partida {}: {err}", path.display());
    }
}

// Carpeta del historial dentro de la carpeta de datos de la app
pub fn history_dir(data_root: &Path) -> PathBuf {
    data_root.join(HISTORY_DIR)
}

pub fn list_matches(data_root: &Path) -> Vec<MatchRecord> {
    let mut records = read_records(&history_dir(data_root));
    records.sort_by_key(|r| std::cmp::Reverse(r.started_at));
    records
}

fn read_records(dir: &Path) -> Vec<MatchRecord> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|p| {
            fs::read_to_string(&p)
                .ok()
                .and_then(|raw| serde_json::from_str(&raw).inspect_err(|err| warn!("Partida ilegible {}: {err}", p.display())).ok())
        })
        .collect()
}

fn match_id_from_time(unix: i64) -> String {
    match local_parts(unix) {
        Some(p) => format!("{:04}{:02}{:02}-{:02}{:02}{:02}", p.year, p.month, p.day, p.hour, p.minute, p.second),
        None => format!("partida-{unix}"),
    }
}

pub struct LocalTime {
    pub year: i16,
    pub month: i8,
    pub day: i8,
    pub hour: i8,
    pub minute: i8,
    pub second: i8,
}

pub fn local_parts(unix: i64) -> Option<LocalTime> {
    let zoned = Timestamp::from_second(unix).ok()?.to_zoned_datetime(TimeZone::system());
    Some(LocalTime {
        year: zoned.year(),
        month: zoned.month(),
        day: zoned.day(),
        hour: zoned.hour(),
        minute: zoned.minute(),
        second: zoned.second(),
    })
}
