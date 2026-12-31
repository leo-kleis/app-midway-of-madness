//! Instalacion local de la app: carpeta de datos, configuracion guardada, deteccion de Dota 2
//! y el archivo de Game State Integration que Dota necesita para enviar datos a la app.

use std::env;
use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use log::{debug, info, warn};
use serde::{Deserialize, Serialize};

use crate::kv1::{Kv1Value, parse_kv1};
use crate::models::MidwayDataset;
use crate::vpk::decode_valve_text;

const APP_DIR_NAME: &str = "MidwayOfMadness";
const CONFIG_FILE_NAME: &str = "midway_config.json";
const CONFIG_TMP_FILE_NAME: &str = "midway_config.json.tmp";
const CONFIG_UNREADABLE_FILE_NAME: &str = "midway_config.ilegible.json";
pub const DATASET_RELATIVE_PATH: &str = "data/midway_data.json";

const DOTA_DIR_IN_LIBRARY: &str = "steamapps/common/dota 2 beta";
const DOTA_VPK_RELATIVE: &str = "game/dota/pak01_dir.vpk";
const DEFAULT_STEAM_ROOTS: [&str; 2] = [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"];
const STEAM_REGISTRY_KEY: &str = r"HKCU\Software\Valve\Steam";
const STEAM_REGISTRY_VALUE: &str = "SteamPath";
// Bandera de creacion de procesos de Windows: sin ella `reg` abre una consola un instante en la
// version publicada, que no tiene consola propia
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const GSI_CONFIG_FILE_NAME: &str = "gamestate_integration_midway_overlay.cfg";
const GSI_CONFIG_DIR: &str = "game/dota/cfg/gamestate_integration";
const GSI_CONFIG_CONTENT: &str = include_str!("../config/gamestate_integration_midway_overlay.cfg");

// %LOCALAPPDATA%\MidwayOfMadness: dataset, iconos, configuracion y log
pub fn app_data_dir() -> Result<PathBuf, String> {
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("No se encontró la variable LOCALAPPDATA de Windows.")?;
    let dir = base.join(APP_DIR_NAME);
    fs::create_dir_all(&dir).map_err(|e| format!("No se pudo crear {}: {e}", dir.display()))?;
    Ok(dir)
}

pub fn dataset_path(root: &Path) -> PathBuf {
    root.join(DATASET_RELATIVE_PATH)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    Spanish,
    English,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub dota_dir: Option<PathBuf>,
    #[serde(default)]
    pub language: Language,
    #[serde(default)]
    pub ui: UiPrefs,
}

// Posicion (esquina superior izquierda de la ventana) y tamano interior, en puntos
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PinnedPref {
    pub item_id: String,
    pub route_index: usize,
    pub x: f32,
    pub y: f32,
    // Tamano del arbol respecto del original (1.0)
    #[serde(default = "default_pin_scale")]
    pub scale: f32,
}

fn default_pin_scale() -> f32 {
    1.0
}

// Marcas que el usuario cambio a mano en el checklist (pisan lo detectado con las victorias)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChecklistPrefs {
    #[serde(default)]
    pub heroes: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    pub souvenirs: std::collections::BTreeMap<String, bool>,
}

// Un item de la build de un heroe, con la ruta elegida cuando tiene varias
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildItem {
    pub item_id: String,
    #[serde(default)]
    pub route_index: usize,
}

// Lo que el usuario deja acomodado entre sesiones
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UiPrefs {
    #[serde(default)]
    pub main_window: Option<WindowGeometry>,
    #[serde(default)]
    pub overlay_window: Option<WindowGeometry>,
    #[serde(default)]
    pub overlay_opacity: Option<f32>,
    #[serde(default)]
    pub overlay_auto_on_match: Option<bool>,
    #[serde(default)]
    pub main_list_grid: Option<bool>,
    #[serde(default)]
    pub overlay_list_grid: Option<bool>,
    #[serde(default)]
    pub pinned: Vec<PinnedPref>,
    #[serde(default)]
    pub checklist: ChecklistPrefs,
    // Build de cada heroe (por id de heroe): items en el orden en que se quieren conseguir
    #[serde(default)]
    pub builds: std::collections::BTreeMap<String, Vec<BuildItem>>,
    // Version de la app que se abrio por ultima vez, para mostrar las novedades al actualizar
    #[serde(default)]
    pub last_version: Option<String>,
}

impl AppConfig {
    pub fn load(root: &Path) -> Self {
        let path = root.join(CONFIG_FILE_NAME);
        match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_else(|err| {
                warn!("Configuracion ilegible en {}: {err}; se usan valores por defecto", path.display());
                // El proximo guardado pisa el archivo: se deja una copia, que trae las marcas del
                // checklist y las ventanas fijadas
                let copy = root.join(CONFIG_UNREADABLE_FILE_NAME);
                match fs::copy(&path, &copy) {
                    Ok(_) => warn!("La configuracion ilegible quedo copiada en {}", copy.display()),
                    Err(err) => warn!("No se pudo copiar la configuracion ilegible: {err}"),
                }
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, root: &Path) -> io::Result<()> {
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        // Archivo temporal y renombre: un corte a medio escribir no deja la configuracion truncada
        let tmp = root.join(CONFIG_TMP_FILE_NAME);
        fs::write(&tmp, json)?;
        fs::rename(&tmp, root.join(CONFIG_FILE_NAME))
    }
}

pub fn is_valid_dota_dir(dir: &Path) -> bool {
    dir.join(DOTA_VPK_RELATIVE).is_file()
}

// Orden: ruta guardada, DOTA2_DIR, bibliotecas de Steam (registro y rutas por defecto)
pub fn find_dota_dir(config: &AppConfig) -> Option<PathBuf> {
    let saved = config.dota_dir.clone().into_iter();
    let from_env = env::var_os("DOTA2_DIR").map(PathBuf::from).into_iter();
    // Las bibliotecas de Steam se consultan solo si la ruta guardada y DOTA2_DIR no sirven
    let found = saved
        .chain(from_env)
        .chain(std::iter::once_with(steam_library_candidates).flatten())
        .find(|dir| is_valid_dota_dir(dir));
    match &found {
        Some(dir) => info!("Dota 2 encontrado en {}", dir.display()),
        None => warn!("No se encontró Dota 2 en las rutas conocidas"),
    }
    found
}

fn steam_library_candidates() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = steam_root_from_registry().into_iter().collect();
    roots.extend(DEFAULT_STEAM_ROOTS.iter().map(PathBuf::from));
    roots.dedup();

    let mut libraries = Vec::new();
    for root in &roots {
        libraries.push(root.clone());
        libraries.extend(library_folders(root));
    }
    libraries.dedup();
    libraries.into_iter().map(|lib| lib.join(DOTA_DIR_IN_LIBRARY)).collect()
}

// `reg query` evita una dependencia solo para leer una clave del registro
fn steam_root_from_registry() -> Option<PathBuf> {
    let output = Command::new("reg")
        .args(["query", STEAM_REGISTRY_KEY, "/v", STEAM_REGISTRY_VALUE])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .inspect_err(|err| debug!("No se pudo consultar el registro de Steam: {err}"))
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .find(|line| line.trim_start().starts_with(STEAM_REGISTRY_VALUE))
        .and_then(|line| line.split("REG_SZ").nth(1))
        .map(|value| PathBuf::from(value.trim()))
}

// steamapps/libraryfolders.vdf lista las demas bibliotecas de Steam (otros discos)
fn library_folders(steam_root: &Path) -> Vec<PathBuf> {
    let vdf = steam_root.join("steamapps").join("libraryfolders.vdf");
    let Ok(bytes) = fs::read(&vdf) else {
        return Vec::new();
    };
    let Ok(root) = parse_kv1(&decode_valve_text(&bytes)) else {
        warn!("No se pudo leer {}", vdf.display());
        return Vec::new();
    };
    root.get("libraryfolders")
        .and_then(Kv1Value::as_map)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|(_, entry)| entry.get_str("path"))
                .map(|path| PathBuf::from(path.replace("\\\\", "\\")))
                .collect()
        })
        .unwrap_or_default()
}

pub fn load_dataset(root: &Path) -> Result<MidwayDataset, String> {
    let path = dataset_path(root);
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("No se pudo leer {}: {e}", path.display()))?;
    let mut dataset: MidwayDataset = serde_json::from_str(&raw)
        .map_err(|e| format!("{} está dañado o es de otra versión ({e})", path.display()))?;
    dataset.prepare();
    info!(
        "Dataset cargado desde {}: {} héroes, {} items, {} Recuerdos",
        path.display(),
        dataset.heroes.len(),
        dataset.items.len(),
        dataset.souvenirs.len()
    );
    Ok(dataset)
}

pub fn gsi_config_path(dota_dir: &Path) -> PathBuf {
    dota_dir.join(GSI_CONFIG_DIR).join(GSI_CONFIG_FILE_NAME)
}

pub fn is_gsi_installed(dota_dir: &Path) -> bool {
    gsi_config_path(dota_dir).is_file()
}

pub fn install_gsi_config(dota_dir: &Path) -> io::Result<PathBuf> {
    let path = gsi_config_path(dota_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, GSI_CONFIG_CONTENT)?;
    info!("Archivo GSI instalado en {}", path.display());
    Ok(path)
}
