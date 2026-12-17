//! Trabajos en segundo plano sobre los datos: revisar si hay datos nuevos y volver a extraerlos.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use eframe::egui;
use log::{info, warn};

use crate::extractor::{ExtractOptions, run};
use crate::freshness::{current_fingerprint, has_changes, http_agent};
use crate::models::{MidwayDataset, SourceFingerprint};
use crate::opendota::{FetchError, MatchPlayers, fetch_match_players, save_cached};
use crate::setup::load_dataset;
use crate::updater::{AvailableUpdate, check_latest, install};

// Resultado que un hilo deja listo para que la UI lo recoja en el proximo frame
pub type JobSlot<T> = Arc<Mutex<Option<T>>>;
pub type ExtractionResult = Result<MidwayDataset, String>;

pub enum UpdateState {
    Checking(JobSlot<bool>),
    UpToDate,
    Available,
    Updating(JobSlot<ExtractionResult>),
    Updated,
    Failed(String),
}

// Version nueva de la app publicada en GitHub: se avisa y se instala cuando el usuario lo pide
pub enum AppUpdateState {
    // `manual`: la pidio el usuario, asi que su resultado se muestra aunque no haya version nueva
    Checking { slot: JobSlot<Result<Option<AvailableUpdate>, String>>, manual: bool },
    UpToDate,
    // Respuestas a una busqueda manual
    Latest,
    CheckFailed(String),
    Available(AvailableUpdate),
    Installing(AvailableUpdate, JobSlot<Result<(), String>>),
    Failed(AvailableUpdate, String),
}

impl AppUpdateState {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Checking { .. } | Self::Installing(..))
    }
}

pub fn spawn_app_update_check(ctx: egui::Context, manual: bool) -> AppUpdateState {
    let slot: JobSlot<Result<Option<AvailableUpdate>, String>> = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    thread::spawn(move || {
        let latest = check_latest(&http_agent())
            .inspect_err(|err| warn!("No se pudo revisar si hay una version nueva de la app: {err}"));
        if let Ok(Some(update)) = &latest {
            info!("Hay una version nueva de la app: {}", update.version);
        }
        if let Ok(mut guard) = out.lock() {
            *guard = Some(latest);
        }
        ctx.request_repaint();
    });
    AppUpdateState::Checking { slot, manual }
}

pub fn spawn_app_update_install(update: AvailableUpdate, ctx: egui::Context) -> AppUpdateState {
    let slot: JobSlot<Result<(), String>> = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    let wanted = update.clone();
    thread::spawn(move || {
        let result = install(&http_agent(), &wanted)
            .inspect_err(|err| warn!("No se pudo instalar la version {}: {err}", wanted.version));
        if let Ok(mut guard) = out.lock() {
            *guard = Some(result);
        }
        ctx.request_repaint();
    });
    AppUpdateState::Installing(update, slot)
}

// Jugadores de una partida segun los datos publicos de OpenDota
pub enum PlayersState {
    Loading(JobSlot<Result<MatchPlayers, FetchError>>),
    Ready(MatchPlayers),
    Failed(FetchError),
}

// Consulta a OpenDota los jugadores de una partida y deja la respuesta guardada con el historial
pub fn spawn_players_fetch(
    data_root: PathBuf,
    record_id: String,
    match_id: String,
    ctx: egui::Context,
) -> JobSlot<Result<MatchPlayers, FetchError>> {
    let slot: JobSlot<Result<MatchPlayers, FetchError>> = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    thread::spawn(move || {
        let result = fetch_match_players(&http_agent(), &match_id);
        match &result {
            Ok(players) => {
                info!("OpenDota entrego {} jugadores de la partida {record_id}", players.players.len());
                if let Err(err) = save_cached(&data_root, &record_id, players) {
                    warn!("No se pudieron guardar los jugadores de la partida {record_id}: {err}");
                }
            }
            Err(err) => warn!("OpenDota no entrego la partida {record_id}: {err:?}"),
        }
        if let Ok(mut guard) = out.lock() {
            *guard = Some(result);
        }
        ctx.request_repaint();
    });
    slot
}

pub fn take<T>(slot: &JobSlot<T>) -> Option<T> {
    slot.lock().ok().and_then(|mut guard| guard.take())
}

pub fn spawn_check(saved: Option<SourceFingerprint>, dota_dir: PathBuf, ctx: egui::Context) -> UpdateState {
    let slot: JobSlot<bool> = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    thread::spawn(move || {
        let current = current_fingerprint(Some(&dota_dir), &http_agent());
        let changed = has_changes(saved.as_ref(), &current);
        info!("Revision de datos: {}", if changed { "hay cambios" } else { "al dia" });
        if let Ok(mut guard) = out.lock() {
            *guard = Some(changed);
        }
        ctx.request_repaint();
    });
    UpdateState::Checking(slot)
}

pub fn spawn_extraction(root: PathBuf, dota_dir: PathBuf, ctx: egui::Context) -> JobSlot<ExtractionResult> {
    let slot: JobSlot<ExtractionResult> = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    thread::spawn(move || {
        let options = ExtractOptions {
            root: root.clone(),
            dota_dir: Some(dota_dir),
            skip_icons: false,
        };
        let result = run(&options).and_then(|summary| {
            info!("Extraccion terminada: {} items, {} Recuerdos", summary.items, summary.souvenirs);
            load_dataset(&root)
        });
        if let Err(err) = &result {
            warn!("La extraccion fallo: {err}");
        }
        if let Ok(mut guard) = out.lock() {
            *guard = Some(result);
        }
        ctx.request_repaint();
    });
    slot
}
