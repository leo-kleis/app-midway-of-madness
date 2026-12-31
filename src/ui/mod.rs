pub mod builds;
pub mod craft_tree;
pub mod detail;
pub mod icons;
pub mod checklist;
pub mod item_list;
pub mod matches;
pub mod main_window;
pub mod overlay_window;
pub mod pinned_window;
pub mod shell;
pub mod shop_window;
pub mod souvenirs;
pub mod theme;
pub mod updates;
pub mod whats_new;
pub mod widgets;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, ViewportId};
use global_hotkey::GlobalHotKeyManager;

use crate::gsi::GsiState;
use crate::i18n;
use crate::models::{DATASET_SCHEMA_VERSION, MidwayDataset, SourceFingerprint};
use crate::history::{HistorySignal, MatchRecord, list_matches};
use crate::shop::{
    PendingIcons, ShopReading, exclude_windows_from_capture, icon_references, remove_window_outline,
    spawn_shop_watcher,
};
use crate::setup::{
    AppConfig, BuildItem, ChecklistPrefs, Language, PinnedPref, UiPrefs, WindowGeometry, install_gsi_config,
    is_gsi_installed,
};
use crate::ui::overlay_window::{OVERLAY_DEFAULT_GEOMETRY, OVERLAY_WINDOW_TITLE};
use crate::ui::pinned_window::PINNED_TITLE_PREFIXES;
use crate::ui::shop_window::{SHOP_WINDOW_TITLE, render_shop_overlay};
use crate::tree::{
    BuildPlan, CraftProgress, evaluate_all_progress, find_hero_by_internal_name, hero_reachable_items,
    items_available_in_event, items_used_in_owned, plan_build,
};
use crate::ui::checklist::UnknownSouvenir;
use crate::ui::icons::IconCache;
use crate::ui::pinned_window::PinnedItemWindow;
use crate::souvenir_scan::CollectionScan;
use crate::ui::updates::{
    AppUpdateState, JobSlot, PlayersState, UpdateState, spawn_app_update_check, spawn_app_update_install,
    spawn_check, spawn_extraction, take,
};
use crate::updater;

const DEFAULT_OVERLAY_OPACITY: f32 = 0.86;
pub const OVERLAY_OPACITY_RANGE: std::ops::RangeInclusive<f32> = 0.35..=0.96;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    ToggleOverlay,
    ToggleClickThrough,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogTab {
    Items,
    Souvenirs,
}

// Vista principal: el catalogo depende del heroe elegido; el historial de partidas no
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainView {
    Catalog,
    Builds,
    Matches,
    Checklist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChecklistTab {
    Heroes,
    Souvenirs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChecklistFilter {
    All,
    Pending,
    Done,
}

// Espera tras el ultimo cambio antes de escribir las preferencias (arrastrar una ventana
// genera un cambio por frame)
const PREFS_SAVE_DELAY: Duration = Duration::from_millis(1000);
// Tiempo minimo entre dos busquedas de actualizaciones al terminar una partida: la senal de
// Dota puede cortarse y volver varias veces en la misma partida
const POST_MATCH_CHECK_INTERVAL: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemListLayout {
    Grid,
    List,
}

// Lo que la app necesita del entorno: donde guarda sus datos y donde esta Dota 2
pub struct AppEnvironment {
    pub data_root: PathBuf,
    pub dota_dir: PathBuf,
    pub config: AppConfig,
}

// Piezas creadas al arrancar que la app recibe cuando sus datos estan listos
pub struct StartParts {
    pub env: AppEnvironment,
    pub gsi_shared: Arc<Mutex<GsiState>>,
    pub gsi_bind: String,
    pub pending_hotkeys: Arc<Mutex<VecDeque<HotkeyAction>>>,
    pub hotkeys: HotkeySetup,
    pub history_signal: HistorySignal,
}

// Aviso para instalar el archivo de Game State Integration en la carpeta de Dota
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GsiNotice {
    Hidden,
    Missing,
    Installed,
    Failed(String),
}

pub struct MidwayApp {
    pub env: AppEnvironment,
    // Historial de partidas (se recarga cuando el grabador guarda algo)
    pub matches: Vec<MatchRecord>,
    pub selected_match_id: Option<String>,
    history_signal: HistorySignal,
    history_seen: Option<u64>,
    // Geometria de ventanas: donde se abre el overlay y donde estan ahora las ventanas
    pub overlay_spawn: WindowGeometry,
    pub overlay_geometry: Option<WindowGeometry>,
    main_geometry: Option<WindowGeometry>,
    saved_prefs: UiPrefs,
    prefs_changed_at: Option<Instant>,
    pub update: UpdateState,
    pub app_update: AppUpdateState,
    pub app_logo: egui::TextureHandle,
    pub whats_new_open: bool,
    pub gsi_notice: GsiNotice,
    pub dataset: MidwayDataset,
    pub icons: IconCache,
    pub gsi_shared: Arc<Mutex<GsiState>>,
    pub gsi_bind: String,
    // Estado efectivo que lee la UI (vacio si la senal de Dota 2 expiro)
    pub gsi_snapshot: GsiState,
    pub pending_hotkeys: Arc<Mutex<VecDeque<HotkeyAction>>>,
    pub hotkey_status: HotkeyStatus,
    _hotkey_manager: Option<GlobalHotKeyManager>,

    // Progreso de crafteo de cada item segun el inventario actual
    pub progress: HashMap<String, CraftProgress>,
    // Componentes que quedaron dentro de los items armados que tienes
    pub used_items: BTreeSet<String>,
    // Build de cada heroe y lo que falta de la del heroe que se esta jugando
    pub builds: BTreeMap<String, Vec<BuildItem>>,
    pub build_plan: BuildPlan,
    build_plan_hero: Option<String>,
    build_plan_stale: bool,

    // Estado de la ventana principal
    pub selected_hero_id: Option<String>,
    pub selected_item_id: Option<String>,
    pub selected_route_index: usize,
    pub hero_search: String,
    pub item_search: String,
    pub build_search: String,
    pub main_list_layout: ItemListLayout,
    pub catalog_tab: CatalogTab,
    pub main_view: MainView,
    pub checklist: ChecklistPrefs,
    pub checklist_tab: ChecklistTab,
    pub checklist_filter: ChecklistFilter,
    pub checklist_search: String,
    // Analisis en curso de una captura de la coleccion de Recuerdos, y el resultado a mostrar
    pub souvenir_import: Option<JobSlot<Result<CollectionScan, String>>>,
    pub souvenir_import_notice: Option<(bool, String)>,
    // Discos de la ultima captura que no se pudieron identificar, para marcarlos a mano
    pub souvenir_unknown: Vec<UnknownSouvenir>,
    pub match_search: String,
    // Jugadores de cada partida vista (datos publicos de OpenDota), por id del registro
    pub match_players: HashMap<String, PlayersState>,
    pub selected_souvenir_id: Option<String>,
    // Filtro por marca de obtenido en el catalogo, aparte del que usa el checklist
    pub souvenir_filter: ChecklistFilter,

    // Estado del overlay sobre el juego
    pub overlay_visible: bool,
    // Lectura de la tienda: el hilo lector solo captura mientras `shop_active` esta encendido
    shop_active: Arc<AtomicBool>,
    shop_reading: Arc<Mutex<Option<ShopReading>>>,
    // Iconos del dataset nuevo para el lector de la tienda, cuando cambia en caliente
    shop_icons: PendingIcons,
    // La ultima pasada de interfaz dibujo alguna ventana sobre el juego
    game_windows_alive: bool,
    // Ventanas sobre el juego del frame anterior: si cambian, hay una nueva que excluir de capturas
    last_game_windows: (bool, usize, bool),
    // El overlay se pinta un frame mas al ocultarse: egui no repinta cuando una ventana se
    // mueve, y ese frame extra es el que trae su posicion real
    overlay_final_frame: bool,
    pub overlay_auto_on_match: bool,
    pub overlay_click_through: bool,
    pub overlay_opacity: f32,
    pub overlay_search: String,
    pub overlay_list_layout: ItemListLayout,
    pub overlay_hero_override: Option<String>,
    pub overlay_selected_item_id: Option<String>,
    pub overlay_selected_route_index: usize,

    // Ventanas independientes fijadas por item (solo arbol transparente)
    pub pinned_items: Vec<PinnedItemWindow>,

    gsi_raw: GsiState,
    gsi_stale: bool,
    was_in_match: bool,
    last_post_match_check: Option<Instant>,
    root_frames_rendered: u64,
    last_gsi_hero: Option<String>,
    last_applied_click_through: bool,
    cached_reachable_main_hero: Option<String>,
    pub cached_reachable_main: BTreeSet<String>,
    cached_reachable_overlay_hero: Option<String>,
    pub cached_reachable_overlay: BTreeSet<String>,
    // Items que algun heroe del evento puede conseguir; el catalogo no lista los demas
    pub available_items: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyStatus {
    Active,
    Unavailable,
    Taken,
}

impl HotkeyStatus {
    pub fn label(self) -> &'static str {
        match self {
            HotkeyStatus::Active => i18n::tr("Atajos activos", "Shortcuts active"),
            HotkeyStatus::Unavailable => i18n::tr("Atajos F6 y F7 no disponibles", "F6 and F7 shortcuts unavailable"),
            HotkeyStatus::Taken => i18n::tr("F6 y F7 ocupados por otra aplicación", "F6 and F7 are taken by another app"),
        }
    }
}

pub struct HotkeySetup {
    pub manager: Option<GlobalHotKeyManager>,
    pub status: HotkeyStatus,
}

// Huella de las fuentes con que se extrajo el dataset. Uno escrito por otra version del extractor
// se usa igual, pero se trata como desactualizado para que se vuelva a extraer en segundo plano
fn saved_fingerprint(dataset: &MidwayDataset) -> Option<SourceFingerprint> {
    dataset
        .source_fingerprint
        .clone()
        .filter(|_| dataset.schema_version == DATASET_SCHEMA_VERSION)
}

impl MidwayApp {
    pub fn new(ctx: &egui::Context, dataset: MidwayDataset, parts: StartParts) -> Self {
        let StartParts {
            env,
            gsi_shared,
            gsi_bind,
            pending_hotkeys,
            hotkeys,
            history_signal,
        } = parts;
        let prefs = env.config.ui.clone();
        let pinned_items: Vec<PinnedItemWindow> = prefs
            .pinned
            .iter()
            .filter(|p| dataset.items.contains_key(&p.item_id))
            .map(|p| PinnedItemWindow::restored(p.item_id.clone(), p.route_index, [p.x, p.y], p.scale))
            .collect();
        let layout_of = |grid: Option<bool>| {
            if grid == Some(false) { ItemListLayout::List } else { ItemListLayout::Grid }
        };
        let mut icons = IconCache::new(env.data_root.clone());
        icons.preload_dataset(ctx, &dataset);
        let update = spawn_check(saved_fingerprint(&dataset), env.dota_dir.clone(), ctx.clone());
        let shop_active = Arc::new(AtomicBool::new(false));
        let shop_reading = Arc::new(Mutex::new(None));
        let shop_icons: PendingIcons = Arc::new(Mutex::new(None));
        let shop_ctx = ctx.clone();
        spawn_shop_watcher(
            icon_references(&dataset, &env.data_root),
            Arc::clone(&shop_icons),
            Arc::clone(&shop_active),
            Arc::clone(&shop_reading),
            move || shop_ctx.request_repaint(),
        );
        let gsi_notice = if is_gsi_installed(&env.dota_dir) {
            GsiNotice::Hidden
        } else {
            GsiNotice::Missing
        };

        // Tras actualizar se abren solas una vez. Las versiones hasta la 0.7.0 no guardaban la suya:
        // solo una instalacion nueva tiene las preferencias sin tocar
        let is_new_install = prefs == UiPrefs::default();
        let whats_new_open = !is_new_install && prefs.last_version.as_deref() != Some(updater::CURRENT_VERSION);

        let first_hero = dataset.heroes.keys().next().cloned();
        let first_item = first_hero
            .as_ref()
            .and_then(|h| dataset.heroes.get(h))
            .and_then(|pool| pool.antiques.first().or_else(|| pool.items.first()).cloned());

        let available_items = items_available_in_event(&dataset);
        let initial_reachable = first_hero
            .as_deref()
            .map(|h| hero_reachable_items(&dataset, h))
            .unwrap_or_default();
        let progress = evaluate_all_progress(&dataset, &Default::default());
        let first_souvenir = first_hero
            .as_ref()
            .and_then(|h| dataset.heroes.get(h))
            .and_then(|pool| pool.souvenirs.first())
            .cloned();

        Self {
            matches: Vec::new(),
            selected_match_id: None,
            history_signal,
            history_seen: None,
            overlay_spawn: prefs.overlay_window.unwrap_or(OVERLAY_DEFAULT_GEOMETRY),
            overlay_geometry: prefs.overlay_window,
            main_geometry: prefs.main_window,
            saved_prefs: prefs.clone(),
            prefs_changed_at: None,
            env,
            update,
            app_update: spawn_app_update_check(ctx.clone(), false),
            app_logo: theme::app_logo_texture(ctx),
            whats_new_open,
            gsi_notice,
            dataset,
            icons,
            gsi_shared,
            gsi_bind,
            gsi_snapshot: GsiState::default(),
            pending_hotkeys,
            hotkey_status: hotkeys.status,
            _hotkey_manager: hotkeys.manager,
            progress,
            used_items: BTreeSet::new(),
            builds: prefs.builds.clone(),
            build_plan: BuildPlan::default(),
            build_plan_hero: None,
            build_plan_stale: true,
            selected_hero_id: first_hero.clone(),
            selected_item_id: first_item.clone(),
            selected_route_index: 0,
            hero_search: String::new(),
            item_search: String::new(),
            build_search: String::new(),
            main_list_layout: layout_of(prefs.main_list_grid),
            catalog_tab: CatalogTab::Items,
            main_view: MainView::Catalog,
            checklist: prefs.checklist.clone(),
            checklist_tab: ChecklistTab::Heroes,
            checklist_filter: ChecklistFilter::All,
            checklist_search: String::new(),
            souvenir_import: None,
            souvenir_import_notice: None,
            souvenir_unknown: Vec::new(),
            match_search: String::new(),
            match_players: HashMap::new(),
            selected_souvenir_id: first_souvenir,
            souvenir_filter: ChecklistFilter::All,
            overlay_visible: false,
            shop_active,
            shop_reading,
            shop_icons,
            game_windows_alive: false,
            last_game_windows: (false, 0, false),
            overlay_final_frame: false,
            overlay_auto_on_match: prefs.overlay_auto_on_match.unwrap_or(true),
            overlay_click_through: false,
            overlay_opacity: prefs
                .overlay_opacity
                .map_or(DEFAULT_OVERLAY_OPACITY, |o| o.clamp(*OVERLAY_OPACITY_RANGE.start(), *OVERLAY_OPACITY_RANGE.end())),
            overlay_search: String::new(),
            overlay_list_layout: layout_of(prefs.overlay_list_grid),
            overlay_hero_override: None,
            overlay_selected_item_id: first_item,
            overlay_selected_route_index: 0,
            pinned_items,
            gsi_raw: GsiState::default(),
            gsi_stale: false,
            was_in_match: false,
            last_post_match_check: None,
            root_frames_rendered: 0,
            last_gsi_hero: None,
            last_applied_click_through: false,
            cached_reachable_main_hero: first_hero.clone(),
            cached_reachable_main: initial_reachable.clone(),
            cached_reachable_overlay_hero: first_hero,
            cached_reachable_overlay: initial_reachable,
            available_items,
        }
    }

    // Al terminar una partida: busca datos nuevos de Dota y una version nueva de la app, sin
    // pisar una busqueda, descarga o aviso que ya este en curso
    fn check_updates_after_match(&mut self, ctx: &egui::Context) {
        if self.last_post_match_check.is_some_and(|at| at.elapsed() < POST_MATCH_CHECK_INTERVAL) {
            return;
        }
        self.last_post_match_check = Some(Instant::now());
        if matches!(self.update, UpdateState::UpToDate | UpdateState::Updated | UpdateState::Failed(_)) {
            self.update = spawn_check(saved_fingerprint(&self.dataset), self.env.dota_dir.clone(), ctx.clone());
        }
        if matches!(
            self.app_update,
            AppUpdateState::UpToDate | AppUpdateState::Latest | AppUpdateState::CheckFailed(_)
        ) {
            self.app_update = spawn_app_update_check(ctx.clone(), false);
        }
    }

    pub fn start_update(&mut self, ctx: &egui::Context) {
        let slot = spawn_extraction(self.env.data_root.clone(), self.env.dota_dir.clone(), ctx.clone());
        self.update = UpdateState::Updating(slot);
    }

    // Busqueda de version nueva pedida por el usuario; no interrumpe una busqueda o instalacion
    pub fn check_app_update(&mut self, ctx: &egui::Context) {
        if !self.app_update.is_busy() {
            self.app_update = spawn_app_update_check(ctx.clone(), true);
        }
    }

    // Descarga e instala la version nueva de la app; al terminar, la app se reinicia sola
    pub fn start_app_update(&mut self, ctx: &egui::Context) {
        let state = std::mem::replace(&mut self.app_update, AppUpdateState::UpToDate);
        self.app_update = match state {
            AppUpdateState::Available(update) | AppUpdateState::Failed(update, _) => {
                spawn_app_update_install(update, ctx.clone())
            }
            other => other,
        };
    }

    fn poll_app_update(&mut self, ctx: &egui::Context) {
        let state = std::mem::replace(&mut self.app_update, AppUpdateState::UpToDate);
        self.app_update = match state {
            AppUpdateState::Checking { slot, manual } => match take(&slot) {
                Some(Ok(Some(update))) => AppUpdateState::Available(update),
                Some(Ok(None)) if manual => AppUpdateState::Latest,
                Some(Err(err)) if manual => AppUpdateState::CheckFailed(err),
                // Al abrir la app, sin red o sin version nueva no hay nada que avisar
                Some(_) => AppUpdateState::UpToDate,
                None => AppUpdateState::Checking { slot, manual },
            },
            AppUpdateState::Installing(update, slot) => match take(&slot) {
                Some(Ok(())) => {
                    // El ejecutable nuevo ya esta en su lugar: se guarda lo pendiente, arranca
                    // la version nueva y esta instancia se cierra
                    self.save_prefs_now();
                    match updater::restart() {
                        Ok(()) => {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            AppUpdateState::UpToDate
                        }
                        Err(err) => AppUpdateState::Failed(update, err.to_string()),
                    }
                }
                Some(Err(err)) => AppUpdateState::Failed(update, err),
                None => AppUpdateState::Installing(update, slot),
            },
            other => other,
        };
    }

    fn poll_update(&mut self, ctx: &egui::Context) {
        match &self.update {
            UpdateState::Checking(slot) => {
                if let Some(changed) = take(slot) {
                    self.update = if changed { UpdateState::Available } else { UpdateState::UpToDate };
                }
            }
            UpdateState::Updating(slot) => match take(slot) {
                Some(Ok(dataset)) => {
                    self.replace_dataset(ctx, dataset);
                    self.update = UpdateState::Updated;
                }
                Some(Err(err)) => self.update = UpdateState::Failed(err),
                None => {}
            },
            _ => {}
        }
        // Datos nuevos: se extraen solos. En partida se espera a que termine, porque la extraccion
        // ocupa la CPU unos 20 s y cambia el catalogo en uso
        if matches!(self.update, UpdateState::Available) && !self.gsi_snapshot.in_match {
            self.start_update(ctx);
        }
    }

    // Cambia el dataset en caliente: iconos, caches y selecciones que ya no existan
    fn replace_dataset(&mut self, ctx: &egui::Context, dataset: MidwayDataset) {
        let mut icons = IconCache::new(self.env.data_root.clone());
        icons.preload_dataset(ctx, &dataset);
        self.icons = icons;
        self.dataset = dataset;
        if let Ok(mut pending) = self.shop_icons.lock() {
            *pending = Some(icon_references(&self.dataset, &self.env.data_root));
        }

        if self.selected_hero_id.as_ref().is_some_and(|h| !self.dataset.heroes.contains_key(h)) {
            self.selected_hero_id = self.dataset.heroes.keys().next().cloned();
        }
        let items = &self.dataset.items;
        if self.selected_item_id.as_ref().is_some_and(|i| !items.contains_key(i)) {
            self.selected_item_id = None;
        }
        if self.overlay_selected_item_id.as_ref().is_some_and(|i| !items.contains_key(i)) {
            self.overlay_selected_item_id = None;
        }
        let souvenirs = &self.dataset.souvenirs;
        if self.selected_souvenir_id.as_ref().is_some_and(|s| !souvenirs.contains_key(s)) {
            self.selected_souvenir_id = None;
        }
        self.pinned_items.retain(|p| items.contains_key(&p.item_id));

        self.progress = evaluate_all_progress(&self.dataset, &self.gsi_snapshot.owned_items);
        self.used_items = items_used_in_owned(&self.dataset, &self.gsi_snapshot.owned_items);
        // Las builds pierden lo que el dataset nuevo ya no trae
        let dataset = &self.dataset;
        self.builds.retain(|hero_id, build| {
            build.retain(|entry| dataset.items.contains_key(&entry.item_id));
            dataset.heroes.contains_key(hero_id) && !build.is_empty()
        });
        self.build_plan_stale = true;
        self.available_items = items_available_in_event(&self.dataset);
        self.cached_reachable_main = self
            .selected_hero_id
            .as_deref()
            .map(|h| hero_reachable_items(&self.dataset, h))
            .unwrap_or_default();
        self.cached_reachable_main_hero = self.selected_hero_id.clone();
        let overlay_hero = self.effective_overlay_hero_id().map(str::to_owned);
        self.cached_reachable_overlay = overlay_hero
            .as_deref()
            .map(|h| hero_reachable_items(&self.dataset, h))
            .unwrap_or_default();
        self.cached_reachable_overlay_hero = overlay_hero;
    }

    fn current_prefs(&self) -> UiPrefs {
        UiPrefs {
            main_window: self.main_geometry,
            overlay_window: self.overlay_geometry,
            overlay_opacity: Some(self.overlay_opacity),
            overlay_auto_on_match: Some(self.overlay_auto_on_match),
            main_list_grid: Some(self.main_list_layout == ItemListLayout::Grid),
            overlay_list_grid: Some(self.overlay_list_layout == ItemListLayout::Grid),
            pinned: self
                .pinned_items
                .iter()
                .map(|p| PinnedPref {
                    item_id: p.item_id.clone(),
                    route_index: p.route_index,
                    x: p.current_pos[0],
                    y: p.current_pos[1],
                    scale: p.scale,
                })
                .collect(),
            checklist: self.checklist.clone(),
            builds: self.builds.clone(),
            last_version: Some(updater::CURRENT_VERSION.to_owned()),
        }
    }

    pub fn build_of(&self, hero_id: &str) -> &[BuildItem] {
        self.builds.get(hero_id).map_or(&[], Vec::as_slice)
    }

    pub fn add_to_build(&mut self, hero_id: &str, item_id: String, route_index: usize) {
        self.builds
            .entry(hero_id.to_owned())
            .or_default()
            .push(BuildItem { item_id, route_index });
        self.build_plan_stale = true;
    }

    // Aplica un cambio a la build de un heroe; una build vacia no se guarda
    pub fn edit_build(&mut self, hero_id: &str, edit: impl FnOnce(&mut Vec<BuildItem>)) {
        if let Some(build) = self.builds.get_mut(hero_id) {
            edit(build);
            if build.is_empty() {
                self.builds.remove(hero_id);
            }
            self.build_plan_stale = true;
        }
    }

    // Lo que falta de la build del heroe del overlay: se recalcula cuando cambia el heroe, la
    // build o el inventario
    fn refresh_build_plan(&mut self) {
        let hero = self.effective_overlay_hero_id().map(str::to_owned);
        if !self.build_plan_stale && hero == self.build_plan_hero {
            return;
        }
        let build = hero.as_deref().map_or(&[][..], |id| self.build_of(id));
        self.build_plan = plan_build(
            &self.dataset,
            build.iter().map(|entry| (entry.item_id.as_str(), entry.route_index)),
            &self.gsi_snapshot.owned_items,
            &self.used_items,
        );
        self.build_plan_hero = hero;
        self.build_plan_stale = false;
    }

    // Guarda las preferencias un momento despues del ultimo cambio
    fn persist_prefs(&mut self, ctx: &egui::Context) {
        let prefs = self.current_prefs();
        if prefs == self.saved_prefs {
            self.prefs_changed_at = None;
            return;
        }
        let changed_at = *self.prefs_changed_at.get_or_insert_with(Instant::now);
        let waited = changed_at.elapsed();
        if waited < PREFS_SAVE_DELAY {
            ctx.request_repaint_after(PREFS_SAVE_DELAY - waited);
            return;
        }
        self.write_prefs(prefs);
    }

    pub fn save_prefs_now(&mut self) {
        let prefs = self.current_prefs();
        if prefs != self.saved_prefs {
            self.write_prefs(prefs);
        }
    }

    fn write_prefs(&mut self, prefs: UiPrefs) {
        self.env.config.ui = prefs.clone();
        match self.env.config.save(&self.env.data_root) {
            Ok(()) => log::debug!("Preferencias guardadas"),
            Err(err) => log::warn!("No se pudieron guardar las preferencias: {err}"),
        }
        self.saved_prefs = prefs;
        self.prefs_changed_at = None;
    }

    fn refresh_matches(&mut self) {
        let revision = self.history_signal.revision();
        if self.history_seen == Some(revision) {
            return;
        }
        self.history_seen = Some(revision);
        self.matches = list_matches(&self.env.data_root);
        if self.selected_match_id.as_ref().is_none_or(|id| !self.matches.iter().any(|m| &m.id == id)) {
            self.selected_match_id = self.matches.first().map(|m| m.id.clone());
        }
    }

    pub fn install_gsi(&mut self) {
        self.gsi_notice = match install_gsi_config(&self.env.dota_dir) {
            Ok(_) => GsiNotice::Installed,
            Err(err) => GsiNotice::Failed(err.to_string()),
        };
    }

    pub fn set_language(&mut self, language: Language) {
        i18n::set_language(language);
        self.env.config.language = language;
        if let Err(err) = self.env.config.save(&self.env.data_root) {
            log::warn!("No se pudo guardar el idioma: {err}");
        }
    }

    pub fn overlay_viewport_id() -> ViewportId {
        ViewportId::from_hash_of("midway_game_overlay_viewport")
    }

    pub fn active_gsi_hero_id(&self) -> Option<&str> {
        let internal = self.gsi_snapshot.hero_internal_name.as_deref()?;
        find_hero_by_internal_name(&self.dataset, internal).map(|h| h.id.as_str())
    }

    pub fn effective_overlay_hero_id(&self) -> Option<&str> {
        self.overlay_hero_override
            .as_deref()
            .or_else(|| self.active_gsi_hero_id())
            .or(self.selected_hero_id.as_deref())
    }

    pub fn current_gold(&self) -> Option<u32> {
        self.gsi_snapshot.gold.filter(|_| self.gsi_snapshot.in_match)
    }

    pub fn select_main_item(&mut self, item_id: String) {
        self.selected_route_index = self.best_route_for(&item_id);
        self.selected_item_id = Some(item_id);
    }

    pub fn select_overlay_item(&mut self, item_id: String) {
        self.overlay_selected_route_index = self.best_route_for(&item_id);
        self.overlay_selected_item_id = Some(item_id);
    }

    // Al abrir un item se muestra la ruta mas barata segun lo que ya tienes
    fn best_route_for(&self, item_id: &str) -> usize {
        self.progress.get(item_id).map_or(0, |p| p.best_route_index)
    }

    // Las ventanas sobre el juego no deben verse en la captura de la tienda. Una ventana nueva
    // existe recien despues de su primer frame, asi que se marca en el frame siguiente
    fn exclude_game_windows_from_capture(&mut self, ctx: &egui::Context, shop_shown: bool) {
        let current = (self.overlay_visible, self.pinned_items.len(), shop_shown);
        if current == self.last_game_windows {
            return;
        }
        let mut prefixes = vec![OVERLAY_WINDOW_TITLE, SHOP_WINDOW_TITLE];
        prefixes.extend(PINNED_TITLE_PREFIXES);
        exclude_windows_from_capture(&prefixes);
        // La ventana de la tienda es transparente y casi siempre esta vacia: sin esto se ve su borde
        remove_window_outline(SHOP_WINDOW_TITLE);
        self.last_game_windows = current;
        ctx.request_repaint();
    }

    pub fn toggle_overlay(&mut self) {
        self.overlay_visible = !self.overlay_visible;
        if self.overlay_visible && !self.gsi_snapshot.in_match {
            self.overlay_click_through = false;
        }
    }

    pub fn toggle_pin_item(&mut self, item_id: String, route_index: usize) {
        if let Some(pos) = self.pinned_items.iter().position(|p| p.item_id == item_id) {
            self.pinned_items.remove(pos);
        } else {
            let slot = self.pinned_items.len();
            self.pinned_items
                .push(PinnedItemWindow::new(item_id, route_index, slot));
        }
    }

    pub fn is_pinned(&self, item_id: Option<&str>) -> bool {
        item_id.is_some_and(|id| self.pinned_items.iter().any(|p| p.item_id == id))
    }

    fn ensure_reachable_caches(&mut self) {
        if self.cached_reachable_main_hero != self.selected_hero_id {
            self.cached_reachable_main = self
                .selected_hero_id
                .as_deref()
                .map(|h| hero_reachable_items(&self.dataset, h))
                .unwrap_or_default();
            self.cached_reachable_main_hero = self.selected_hero_id.clone();
        }

        let overlay_hero = self.effective_overlay_hero_id().map(str::to_string);
        if self.cached_reachable_overlay_hero != overlay_hero {
            self.cached_reachable_overlay = overlay_hero
                .as_deref()
                .map(|h| hero_reachable_items(&self.dataset, h))
                .unwrap_or_default();
            self.cached_reachable_overlay_hero = overlay_hero;
        }
    }

    fn sync_gsi(&mut self, ctx: &egui::Context) {
        let mut raw_changed = false;
        if let Ok(guard) = self.gsi_shared.lock() {
            if guard.revision != self.gsi_raw.revision {
                self.gsi_raw = guard.clone();
                raw_changed = true;
            } else {
                // Los heartbeats no suben la revision, pero si renuevan la marca de tiempo
                self.gsi_raw.last_packet_at = guard.last_packet_at;
            }
        }

        let remaining = self.gsi_raw.time_until_stale(Instant::now());
        let stale = remaining.is_some_and(|r| r.is_zero());
        if let Some(wait) = remaining.filter(|r| !r.is_zero()) {
            ctx.request_repaint_after(wait);
        }

        if raw_changed || stale != self.gsi_stale {
            let previous_owned = std::mem::take(&mut self.gsi_snapshot.owned_items);
            self.gsi_snapshot = self.gsi_raw.clone();
            if stale {
                log::info!("Sin paquetes GSI recientes: se considera que Dota 2 se cerro");
                self.gsi_snapshot.mark_disconnected();
            }
            self.gsi_stale = stale;
            if previous_owned != self.gsi_snapshot.owned_items {
                self.progress = evaluate_all_progress(&self.dataset, &self.gsi_snapshot.owned_items);
                self.used_items = items_used_in_owned(&self.dataset, &self.gsi_snapshot.owned_items);
                self.build_plan_stale = true;
            }
        }

        let in_midway_now = self.gsi_snapshot.in_match && self.gsi_snapshot.is_midway_mode;
        if self.overlay_auto_on_match {
            if in_midway_now && !self.was_in_match {
                self.overlay_visible = true;
                // Sin F7 no habria como volver a usar el overlay con el mouse durante la partida
                self.overlay_click_through = self.hotkey_status == HotkeyStatus::Active;
            } else if !in_midway_now && self.was_in_match {
                self.overlay_visible = false;
                self.overlay_click_through = false;
                self.overlay_hero_override = None;
            }
        }
        if !in_midway_now && self.was_in_match {
            self.check_updates_after_match(ctx);
        }
        self.was_in_match = in_midway_now;

        let detected_hero = self.active_gsi_hero_id().map(str::to_string);
        if detected_hero != self.last_gsi_hero {
            // Solo el overlay sigue al heroe en partida; la ventana principal queda como la dejaste
            if let Some(hero_id) = &detected_hero {
                self.overlay_hero_override = None;
                if let Some(first_antique) = self
                    .dataset
                    .heroes
                    .get(hero_id)
                    .and_then(|pool| pool.antiques.first())
                    .cloned()
                {
                    self.select_overlay_item(first_antique);
                }
            }
            self.last_gsi_hero = detected_hero;
        }
    }

    // Lo que no depende de dibujar. eframe lo llama antes de cada pasada de interfaz y tambien
    // con la ventana principal minimizada, cuando no hay pasada: sin esto F6, F7 y el inicio de
    // una partida no harian nada hasta restaurar la ventana
    pub fn logic(&mut self, ctx: &egui::Context) {
        self.poll_update(ctx);
        self.poll_app_update(ctx);
        self.refresh_matches();
        self.sync_gsi(ctx);
        self.shop_active.store(
            self.gsi_snapshot.in_match && self.gsi_snapshot.is_midway_mode,
            Ordering::Relaxed,
        );
        self.apply_hotkeys(ctx);
        self.ensure_reachable_caches();
        self.refresh_build_plan();
        self.persist_prefs(ctx);

        // El overlay, los arboles fijados y la tienda nacen en la pasada de interfaz. Minimizada
        // y sin ninguna de esas ventanas viva, eframe no la corre: se pide una para crearlas
        // (despues las mantiene vivas la propia ventana hija)
        let hidden = ctx.input(|i| i.viewport().visible()) == Some(false);
        if hidden && self.wants_game_windows() && !self.game_windows_alive {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    // Hay alguna ventana que dibujar sobre el juego (o que terminar de cerrar)
    fn wants_game_windows(&self) -> bool {
        self.overlay_visible
            || self.overlay_final_frame
            || !self.pinned_items.is_empty()
            || (self.gsi_snapshot.in_match && self.gsi_snapshot.is_midway_mode)
    }

    fn apply_hotkeys(&mut self, ctx: &egui::Context) {
        let actions: Vec<HotkeyAction> = self
            .pending_hotkeys
            .lock()
            .map(|mut queue| queue.drain(..).collect())
            .unwrap_or_default();

        for action in actions {
            match action {
                HotkeyAction::ToggleOverlay => self.toggle_overlay(),
                HotkeyAction::ToggleClickThrough => {
                    if self.overlay_visible || !self.pinned_items.is_empty() {
                        self.overlay_click_through = !self.overlay_click_through;
                    }
                }
            }
        }

        if self.overlay_click_through != self.last_applied_click_through {
            let passthrough = self.overlay_click_through;
            if self.overlay_visible {
                ctx.send_viewport_cmd_to(
                    Self::overlay_viewport_id(),
                    egui::ViewportCommand::MousePassthrough(passthrough),
                );
            }
            for pinned in &self.pinned_items {
                ctx.send_viewport_cmd_to(
                    pinned.viewport_id(),
                    egui::ViewportCommand::MousePassthrough(passthrough),
                );
            }
            self.last_applied_click_through = passthrough;
        }
    }
}

impl eframe::App for MidwayApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some((outer, inner)) = ctx.input(|i| {
            let vp = i.viewport();
            vp.outer_rect.zip(vp.inner_rect)
        }) {
            self.main_geometry = Some(WindowGeometry {
                x: outer.min.x,
                y: outer.min.y,
                width: inner.width(),
                height: inner.height(),
            });
        }

        main_window::render_main_window(self, ui);

        // Esperar a que el viewport raiz haya completado al menos 2 frames y subido a wgpu
        // el font atlas y todas las texturas precargadas antes de abrir viewports inmediatos.
        if self.root_frames_rendered < 2 {
            self.root_frames_rendered += 1;
            if self.overlay_visible || !self.pinned_items.is_empty() {
                ctx.request_repaint();
            }
            self.game_windows_alive = false;
            return;
        }
        self.game_windows_alive = self.wants_game_windows();

        if self.overlay_visible {
            overlay_window::render_overlay_viewport(self, &ctx);
            self.overlay_final_frame = true;
        } else if self.overlay_final_frame {
            overlay_window::render_overlay_viewport(self, &ctx);
            self.overlay_final_frame = false;
            ctx.request_repaint();
        } else if let Some(last) = self.overlay_geometry {
            // Cerrado: la proxima apertura parte donde quedo, no donde se abrio al iniciar
            self.overlay_spawn = last;
        }

        if !self.pinned_items.is_empty() {
            pinned_window::render_pinned_windows(self, &ctx);
        }

        // La ventana de la tienda vive toda la partida de Midway; solo dibuja cuando hay lectura
        let shop_window_alive = self.gsi_snapshot.in_match && self.gsi_snapshot.is_midway_mode;
        if shop_window_alive {
            let shop = self.shop_reading.lock().ok().and_then(|guard| guard.clone());
            render_shop_overlay(self, &ctx, shop.as_ref());
        }
        self.exclude_game_windows_from_capture(&ctx, shop_window_alive);
    }
}
