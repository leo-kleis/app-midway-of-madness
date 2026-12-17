//! Extraccion del dataset: lee la instalacion local de Dota 2 (VPK y archivos del modo) y el
//! repositorio GameTracking-Dota2, y escribe el dataset y los iconos bajo una carpeta raiz.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::error::Error;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use log::{info, warn};

use crate::kv1::{Kv1Value, parse_kv1, parse_localization_tokens};
use crate::kv3::parse_kv3;
use crate::tree::{Attribute, route_attribute};
use crate::models::{
    AffixStat, DATASET_SCHEMA_VERSION, EventItem, HeroPool, ItemBonus, ItemCategory, ItemEntry,
    MidwayDataset, RecipeRoute, SouvenirAffix, SouvenirEntry, SourceFingerprint,
};
use crate::vpk::{VpkArchive, decode_valve_text};
use crate::vtex::decode_vtex_to_png;
use crate::freshness::{
    GAMETRACKING_RAW_BASE, ITEM_POOL_REPO_PATH, NO_DOTA_FINGERPRINT, content_fingerprint,
    local_fingerprint,
};
use crate::setup::DATASET_RELATIVE_PATH;
use serde::Deserialize;
use ureq::Agent;
use ureq::tls::{Certificate, PemItem, RootCerts, TlsConfig, parse_pem};

const VALVE_CDN_BASE: &str =
    "https://cdn.cloudflare.steamstatic.com/apps/dota2/images/dota_react";
const HTTP_BODY_LIMIT_BYTES: u64 = 50 * 1024 * 1024;
const ICON_BODY_LIMIT_BYTES: u64 = 4 * 1024 * 1024;
const ICON_DOWNLOAD_THREADS: usize = 8;
const OVERRIDES_ES_PATH: &str = "data/overrides_es.json";
const ICONS_ROOT_DIR: &str = "data/icons";
const DARK_CARNIVAL_RELIC_PREFIX: &str = "item_dark_carnival_relic_";
const DARK_CARNIVAL_ITEM_PREFIX: &str = "item_dark_carnival_";
// Definiciones del evento que no son objetos de inventario (afijos de los Recuerdos)
const DARK_CARNIVAL_AFFIX_MARKER: &str = "_affix_";
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const USER_AGENT: &str = concat!("midway-overlay-extract/", env!("CARGO_PKG_VERSION"));
const PNG_SIGNATURE: [u8; 4] = [0x89, b'P', b'N', b'G'];

#[derive(Debug, Default, Deserialize)]
struct ItemTextOverride {
    display_name: Option<String>,
    description: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct RawItemDef {
    cost: u32,
    texture_name: Option<String>,
    is_recipe: bool,
    is_obsolete: bool,
    is_antique_flag: bool,
    item_result: Option<String>,
    requirements: Vec<Vec<String>>,
    values: BTreeMap<String, String>,
    // Nivel del item dentro de su cadena de mejoras (Dagon 3 -> 3), si la tiene
    base_level: Option<usize>,
}

struct LocalizationLayers {
    latam: BTreeMap<String, String>,
    spanish: BTreeMap<String, String>,
    english: BTreeMap<String, String>,
}

impl LocalizationLayers {
    fn new() -> Self {
        Self {
            latam: BTreeMap::new(),
            spanish: BTreeMap::new(),
            english: BTreeMap::new(),
        }
    }

    fn merge_layer(target: &mut BTreeMap<String, String>, tokens: BTreeMap<String, String>) {
        for (k, v) in tokens {
            if !v.trim().is_empty() {
                target.insert(k, v);
            }
        }
    }

    fn merge_text(&mut self, layer: &str, source: &str, text: &str) {
        let tokens = match parse_localization_tokens(text) {
            Ok(tokens) => tokens,
            Err(err) => {
                warn!("Localizacion ilegible en {source}: {err}");
                return;
            }
        };
        let target = match layer {
            "latam" => &mut self.latam,
            "es" => &mut self.spanish,
            _ => &mut self.english,
        };
        Self::merge_layer(target, tokens);
    }

    fn lookup_es(&self, key: &str) -> Option<(String, bool)> {
        let lower = key.to_ascii_lowercase();
        if let Some(v) = self.latam.get(&lower) {
            return Some((v.clone(), true));
        }
        if let Some(v) = self.spanish.get(&lower) {
            return Some((v.clone(), true));
        }
        if let Some(v) = self.english.get(&lower) {
            return Some((v.clone(), false));
        }
        None
    }

    fn lookup_en(&self, key: &str) -> Option<String> {
        self.english.get(&key.to_ascii_lowercase()).cloned()
    }

    fn lookup(&self, lang: Lang, key: &str) -> Option<String> {
        match lang {
            Lang::Es => self.lookup_es(key).map(|(s, _)| s),
            Lang::En => self.lookup_en(key),
        }
    }
}

// Idioma en que se arma un texto del dataset
#[derive(Debug, Clone, Copy)]
enum Lang {
    Es,
    En,
}

pub struct ExtractOptions {
    // Carpeta donde se escriben data/midway_data.json y data/icons
    pub root: PathBuf,
    // Instalacion de Dota 2; sin ella se usa solo GameTracking (textos en ingles)
    pub dota_dir: Option<PathBuf>,
    // Reutiliza los iconos ya descargados sin buscar nuevos
    pub skip_icons: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ExtractSummary {
    pub items: usize,
    pub souvenirs: usize,
}

pub fn run(options: &ExtractOptions) -> Result<ExtractSummary, String> {
    run_inner(options).map_err(|err| err.to_string())
}

fn run_inner(options: &ExtractOptions) -> Result<ExtractSummary, Box<dyn Error>> {
    let root = options.root.as_path();
    let skip_icons = options.skip_icons;
    let http_agent = build_http_agent()?;
    let dota_dir = options.dota_dir.clone();
    let dota_local_detected = dota_dir.is_some();
    // Se mide antes de leer: si algo cambia durante la extraccion, la proxima revision lo detecta
    let local_fingerprint = dota_dir
        .as_deref()
        .map_or_else(|| NO_DOTA_FINGERPRINT.to_owned(), local_fingerprint);

    match &dota_dir {
        Some(dir) => info!("Dota 2 local detectado: {}", dir.display()),
        None => info!("Dota 2 local no encontrado; se usara GameTracking-Dota2"),
    }

    let vpk = match &dota_dir {
        Some(dir) => {
            let vpk_path = dir.join("game").join("dota").join("pak01_dir.vpk");
            if vpk_path.exists() {
                info!("Abriendo VPK local: {}", vpk_path.display());
                match VpkArchive::open(&vpk_path) {
                    Ok(archive) => Some(archive),
                    Err(err) => {
                        warn!("No se pudo abrir el VPK local ({err}); se usara GameTracking-Dota2");
                        None
                    }
                }
            } else {
                None
            }
        }
        None => None,
    };

    // 1. Descargar pool de items por heroe (KV3 descompilado en GameTracking-Dota2)
    info!("Descargando dark_carnival_game_mode_item_pool.vdata...");
    let item_pool_text = fetch_gametracking(&http_agent, ITEM_POOL_REPO_PATH)?;
    // La huella remota es el contenido exacto que se uso para extraer
    let fingerprint = SourceFingerprint {
        local: local_fingerprint,
        remote: Some(content_fingerprint(&item_pool_text)),
    };

    // 2. Cargar definiciones de items (base Dota 2 + custom Dark Carnival + reliquias + overrides de nivel)
    let base_items_text = load_vpk_or_remote(
        &http_agent,
        vpk.as_ref(),
        "scripts/npc/items.txt",
        "game/dota/pak01_dir/scripts/npc/items.txt",
    )?;
    let custom_items_text = load_addon_or_remote(
        &http_agent,
        dota_dir.as_deref(),
        "scripts/npc/npc_items_custom.txt",
        "game/dota_addons/dark_carnival/scripts/npc/npc_items_custom.txt",
    )?;
    let relic_items_text = load_addon_or_remote(
        &http_agent,
        dota_dir.as_deref(),
        "scripts/npc/npc_items_relics.txt",
        "game/dota_addons/dark_carnival/scripts/npc/npc_items_relics.txt",
    )?;
    let levels_override_text = load_addon_or_remote(
        &http_agent,
        dota_dir.as_deref(),
        "scripts/npc/npc_items_levels_override.txt",
        "game/dota_addons/dark_carnival/scripts/npc/npc_items_levels_override.txt",
    )?;

    let souvenir_affixes_text = load_addon_or_remote(
        &http_agent,
        dota_dir.as_deref(),
        "scripts/npc/npc_items_souvenir_affixes.txt",
        "game/dota_addons/dark_carnival/scripts/npc/npc_items_souvenir_affixes.txt",
    )?;

    let mut raw_items: BTreeMap<String, RawItemDef> = BTreeMap::new();
    merge_items_kv1(&mut raw_items, &base_items_text)?;
    merge_items_kv1(&mut raw_items, &relic_items_text)?;
    merge_items_kv1(&mut raw_items, &custom_items_text)?;
    apply_item_levels(&mut raw_items);
    let mode_override_ids = parse_mode_item_keys(&levels_override_text, &raw_items)?;
    info!(
        "Definiciones cargadas: {} | Items activos del modo (levels_override): {}",
        raw_items.len(),
        mode_override_ids.len()
    );

    // 3. Cargar capas de localizacion (latam -> spanish -> english)
    let loc = load_localizations(&http_agent, dota_dir.as_deref(), vpk.as_ref())?;
    info!(
        "Tokens de localizacion -> latam: {}, spanish: {}, english: {}",
        loc.latam.len(),
        loc.spanish.len(),
        loc.english.len()
    );

    let overrides_es = load_overrides_es(root)?;

    // 4. Parsear pools de heroes del evento
    let (mut heroes, antique_ids, pool_item_ids) = parse_hero_pools(&item_pool_text, &loc)?;
    info!(
        "Heroes del evento: {}, Antiques unicos: {}, Pool items unicos: {}",
        heroes.len(),
        antique_ids.len(),
        pool_item_ids.len()
    );

    // 5. Indexar recetas activas por ItemResult
    let recipes_by_result = collect_recipes(&raw_items);

    // 6. Construir conjunto cerrado (Antiques + Mercado + Items simples del modo + componentes recursivos)
    let relevant_ids = collect_relevant_items(
        &antique_ids,
        &pool_item_ids,
        &mode_override_ids,
        &recipes_by_result,
    );

    // 7. Calcular costos totales recursivos
    let mut cost_cache: BTreeMap<String, u32> = BTreeMap::new();
    for id in &relevant_ids {
        let mut visiting = BTreeSet::new();
        compute_item_cost(
            id,
            &raw_items,
            &recipes_by_result,
            &mut cost_cache,
            &mut visiting,
        );
    }

    // 8. Mapear disponibilidad por heroe y dependencias inversas (builds_into)
    let mut item_heroes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (hero_id, hero) in &heroes {
        for item_id in hero.items.iter().chain(hero.antiques.iter()) {
            item_heroes
                .entry(item_id.clone())
                .or_default()
                .insert(hero_id.clone());
        }
    }

    let mut builds_into_map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for item_id in &relevant_ids {
        if let Some(routes) = recipes_by_result.get(item_id) {
            for route in routes {
                for comp in &route.components {
                    builds_into_map
                        .entry(comp.clone())
                        .or_default()
                        .insert(item_id.clone());
                }
            }
        }
    }

    // 9. Construir catalogo final de items
    let mut items_out: BTreeMap<String, ItemEntry> = BTreeMap::new();
    let mut translated_count = 0usize;
    let mut fallback_en_count = 0usize;

    for item_id in &relevant_ids {
        let def = raw_items.get(item_id).cloned().unwrap_or_default();
        let category = if antique_ids.contains(item_id) {
            ItemCategory::Antique
        } else if pool_item_ids.contains(item_id) {
            ItemCategory::PoolItem
        } else if item_id.starts_with(DARK_CARNIVAL_RELIC_PREFIX) {
            ItemCategory::Relic
        } else if mode_override_ids.contains(item_id) {
            ItemCategory::SimpleItem
        } else {
            ItemCategory::Component
        };

        let tooltip_key = format!("dota_tooltip_ability_{item_id}");
        let (mut display_name, mut translated_to_es) = loc
            .lookup_es(&tooltip_key)
            .map(|(s, es)| (strip_valve_grammar_tags(&s), es))
            .unwrap_or_else(|| (prettify_item_id(item_id), false));
        let display_name_en = loc
            .lookup_en(&tooltip_key)
            .map(|s| strip_valve_grammar_tags(&s))
            .unwrap_or_else(|| prettify_item_id(item_id));

        let desc_key = format!("dota_tooltip_ability_{item_id}_description");
        let raw_desc = loc
            .lookup_es(&desc_key)
            .map(|(s, _)| s)
            .unwrap_or_default();
        let mut description = clean_and_interpolate_text(&raw_desc, &def.values);

        if let Some(ov) = overrides_es.get(item_id) {
            if let Some(name) = &ov.display_name {
                display_name = name.clone();
                translated_to_es = true;
            }
            if let Some(desc) = &ov.description {
                description = desc.clone();
            }
        }

        if translated_to_es {
            translated_count += 1;
        } else {
            fallback_en_count += 1;
        }

        let lore = loc
            .lookup_es(&format!("dota_tooltip_ability_{item_id}_lore"))
            .map(|(s, _)| clean_html(&s))
            .filter(|s| !s.is_empty());

        let bonuses = build_bonuses(item_id, &def.values, &loc, Lang::Es);
        let bonuses_en = build_bonuses(item_id, &def.values, &loc, Lang::En);
        let description_en = loc
            .lookup_en(&desc_key)
            .map(|s| clean_and_interpolate_text(&s, &def.values))
            .unwrap_or_default();

        let mut recipes = Vec::new();
        if let Some(raw_routes) = recipes_by_result.get(item_id) {
            for r in raw_routes {
                let comps_cost = r
                    .components
                    .iter()
                    .map(|c| *cost_cache.get(c).unwrap_or(&0))
                    .fold(0u32, u32::saturating_add);
                recipes.push(RecipeRoute {
                    recipe_item_id: r.recipe_item_id.clone(),
                    scroll_cost: r.scroll_cost,
                    components: r.components.clone(),
                    total_cost: r.scroll_cost.saturating_add(comps_cost),
                    icon_path: None,
                });
            }
        }

        let computed_total_cost = *cost_cache.get(item_id).unwrap_or(&def.cost);
        let builds_into = builds_into_map
            .remove(item_id)
            .map(|s| s.into_iter().collect())
            .unwrap_or_default();
        let available_for_heroes = item_heroes
            .remove(item_id)
            .map(|s| s.into_iter().collect())
            .unwrap_or_default();

        items_out.insert(
            item_id.clone(),
            ItemEntry {
                id: item_id.clone(),
                display_name,
                display_name_en,
                translated_to_es,
                category,
                is_antique_flag: def.is_antique_flag,
                texture_name: def.texture_name,
                icon_path: None,
                cost: def.cost,
                computed_total_cost,
                description,
                description_en,
                bonuses_en,
                lore,
                bonuses,
                raw_values: def.values,
                recipes,
                builds_into,
                available_for_heroes,
                search_key: String::new(),
                upgrade_level: None,
            },
        );
    }

    for hero in heroes.values_mut() {
        hero.items.sort();
        hero.items.dedup();
        hero.antiques.sort();
        hero.antiques.dedup();
    }

    // 10. Recuerdos (Souvenirs) de cada heroe con sus afijos por nivel
    let mut souvenirs = build_souvenirs(&heroes, &raw_items, &loc, &souvenir_affixes_text)?;
    info!("Recuerdos: {}", souvenirs.len());
    let mut event_items = build_event_items(&raw_items, &items_out, &loc);
    info!("Items del evento fuera del catalogo: {}", event_items.len());

    // 10b. Ids numericos de items y heroes, para cruzar con los datos publicos de las partidas.
    // Son un complemento: si alguna fuente falla, la extraccion sigue sin ellos
    let mut item_numeric_ids: BTreeMap<u32, String> = BTreeMap::new();
    let id_sources = [
        // Items de Dota y, despues, los del evento
        load_vpk_or_remote(
            &http_agent,
            vpk.as_ref(),
            "scripts/npc/npc_ability_ids.txt",
            "game/dota/pak01_dir/scripts/npc/npc_ability_ids.txt",
        ),
        load_addon_or_remote(
            &http_agent,
            dota_dir.as_deref(),
            "scripts/npc/npc_ability_ids_custom.txt",
            "game/dota_addons/dark_carnival/scripts/npc/npc_ability_ids_custom.txt",
        ),
    ];
    for source in id_sources {
        match source.map_err(|err| err.to_string()).and_then(|text| parse_kv1(&text)) {
            Ok(root) => collect_item_numeric_ids(&root, &mut item_numeric_ids),
            Err(err) => warn!("No se pudieron leer ids numericos de items: {err}"),
        }
    }
    if let Some(archive) = vpk.as_ref() {
        assign_hero_numeric_ids(archive, &mut heroes);
    }
    info!(
        "Ids numericos: {} items, {} de {} heroes",
        item_numeric_ids.len(),
        heroes.values().filter(|h| h.numeric_id.is_some()).count(),
        heroes.len()
    );

    // 11. Descargar / extraer del VPK local los iconos PNG oficiales en data/icons/
    let recipe_icon_path = if skip_icons {
        assign_cached_icons(root, &mut heroes, &mut items_out, &mut souvenirs, &mut event_items)
    } else {
        download_all_icons(
            root,
            &http_agent,
            vpk.as_ref(),
            &mut heroes,
            &mut items_out,
            &mut souvenirs,
            &mut event_items,
        )?
    };

    let mut dataset = MidwayDataset {
        schema_version: DATASET_SCHEMA_VERSION,
        language_priority: vec![
            "overrides_es".to_string(),
            "latam".to_string(),
            "spanish".to_string(),
            "english".to_string(),
        ],
        dota_local_detected,
        recipe_icon_path,
        heroes,
        items: items_out,
        souvenirs,
        event_items,
        item_numeric_ids,
        source_fingerprint: Some(fingerprint),
    };

    // 12. Iconos por ruta de atributo (ej. Avambrazo y Botas de Poder de fuerza/agilidad/inteligencia)
    let download = (!skip_icons).then_some(&http_agent);
    attach_route_icons(root, &mut dataset, download, vpk.as_ref());

    let output_path = root.join(DATASET_RELATIVE_PATH);
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(&dataset)?;
    write_atomic(&output_path, json.as_bytes())?;

    info!("Dataset generado en {}", output_path.display());
    info!(
        "Total items: {} (en espanol: {}, fallback ingles: {})",
        dataset.items.len(),
        translated_count,
        fallback_en_count
    );

    Ok(ExtractSummary {
        items: dataset.items.len(),
        souvenirs: dataset.souvenirs.len(),
    })
}

struct IconTask {
    key: String,
    dest_rel: String,
    vpk_candidates: Vec<String>,
    candidate_urls: Vec<String>,
}

// Los ids de los items del evento estan en un archivo aparte, con bloques anidados:
// "item_dc_telescope" "12348"
fn collect_item_numeric_ids(node: &Kv1Value, out: &mut BTreeMap<u32, String>) {
    let Some(entries) = node.as_map() else {
        return;
    };
    for (key, value) in entries {
        match value.as_str() {
            Some(number) if key.starts_with("item_") => {
                if let Ok(numeric_id) = number.trim().parse::<u32>() {
                    out.insert(numeric_id, key.clone());
                }
            }
            Some(_) => {}
            None => collect_item_numeric_ids(value, out),
        }
    }
}

// HeroID de cada heroe del evento. Dota define cada heroe en su propio archivo del VPK; los
// heroes propios del evento pueden llevar el sufijo "_dc" en su nombre interno
fn assign_hero_numeric_ids(vpk: &VpkArchive, heroes: &mut BTreeMap<String, HeroPool>) {
    let numeric_id = |name: &str| -> Option<u32> {
        let text = vpk.read_text(&format!("scripts/npc/heroes/{name}.txt")).ok()??;
        let root = parse_kv1(&text).ok()?;
        root.get("DOTAHeroes")?.get(name)?.get_str("HeroID")?.trim().parse().ok()
    };
    for hero in heroes.values_mut() {
        let base_name = hero.internal_name.trim_end_matches("_dc");
        hero.numeric_id = numeric_id(&hero.internal_name).or_else(|| numeric_id(base_name));
    }
}

// Items del evento que no entran al catalogo (no estan en el pool de ningun heroe) pero tienen
// icono propio y pueden pasar por el inventario: el Huevo fragil, por ejemplo
fn build_event_items(
    raw_items: &BTreeMap<String, RawItemDef>,
    catalog: &BTreeMap<String, ItemEntry>,
    loc: &LocalizationLayers,
) -> BTreeMap<String, EventItem> {
    raw_items
        .iter()
        .filter(|(id, def)| {
            id.starts_with(DARK_CARNIVAL_ITEM_PREFIX)
                && !id.starts_with(DARK_CARNIVAL_RELIC_PREFIX)
                && !id.contains(DARK_CARNIVAL_AFFIX_MARKER)
                && !catalog.contains_key(*id)
                && !def.is_recipe
                && def.texture_name.is_some()
                && is_safe_id(id)
        })
        .map(|(id, def)| {
            let tooltip_key = format!("dota_tooltip_ability_{id}");
            let display_name_en = loc
                .lookup_en(&tooltip_key)
                .map_or_else(|| prettify_item_id(id), |s| strip_valve_grammar_tags(&s));
            let display_name = loc
                .lookup_es(&tooltip_key)
                .map_or_else(|| display_name_en.clone(), |(s, _)| strip_valve_grammar_tags(&s));
            let entry = EventItem {
                id: id.clone(),
                display_name,
                display_name_en,
                texture_name: def.texture_name.clone(),
                icon_path: None,
            };
            (id.clone(), entry)
        })
        .collect()
}

fn download_all_icons(
    root: &Path,
    agent: &Agent,
    vpk: Option<&VpkArchive>,
    heroes: &mut BTreeMap<String, HeroPool>,
    items: &mut BTreeMap<String, ItemEntry>,
    souvenirs: &mut BTreeMap<String, SouvenirEntry>,
    event_items: &mut BTreeMap<String, EventItem>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    for sub in ["heroes", "items", "souvenirs"] {
        fs::create_dir_all(root.join(ICONS_ROOT_DIR).join(sub))?;
    }

    let mut tasks = Vec::new();

    tasks.push(IconTask {
        key: "__recipe__".to_string(),
        dest_rel: recipe_icon_rel(),
        vpk_candidates: vec!["panorama/images/items/recipe_png.vtex_c".to_string()],
        candidate_urls: vec![format!("{VALVE_CDN_BASE}/items/recipe.png")],
    });

    for hero_id in heroes.keys() {
        if !is_safe_id(hero_id) {
            warn!("Id de heroe con caracteres no validos, se omite su icono: {hero_id:?}");
            continue;
        }
        tasks.push(IconTask {
            key: format!("hero:{hero_id}"),
            dest_rel: hero_icon_rel(hero_id),
            vpk_candidates: Vec::new(),
            candidate_urls: vec![format!("{VALVE_CDN_BASE}/heroes/{hero_id}.png")],
        });
    }

    // Recuerdos: el icono vive en panorama/images/items/dark_carnival_game_mode/<id sin item_>
    for (souvenir_id, souvenir) in souvenirs.iter().filter(|(id, _)| is_safe_id(id)) {
        let texture = souvenir.texture_name.as_deref();
        let slugs = collect_item_icon_slugs(souvenir_id, texture);
        // Algunos Recuerdos reutilizan un icono de habilidad: "file://{images}/spellicons/x.png"
        let mut vpk_candidates: Vec<String> = texture
            .and_then(panorama_file_to_vpk_path)
            .into_iter()
            .collect();
        vpk_candidates.extend(build_vpk_icon_paths(&slugs));
        tasks.push(IconTask {
            key: format!("souvenir:{souvenir_id}"),
            dest_rel: souvenir_icon_rel(souvenir_id),
            vpk_candidates,
            candidate_urls: slugs.iter().map(|s| format!("{VALVE_CDN_BASE}/items/{s}.png")).collect(),
        });
    }

    for (item_id, entry) in event_items.iter() {
        let slugs = collect_item_icon_slugs(item_id, entry.texture_name.as_deref());
        tasks.push(IconTask {
            key: format!("event:{item_id}"),
            dest_rel: item_icon_rel(item_id),
            vpk_candidates: build_vpk_icon_paths(&slugs),
            candidate_urls: slugs.iter().map(|s| format!("{VALVE_CDN_BASE}/items/{s}.png")).collect(),
        });
    }

    for (item_id, entry) in items.iter() {
        // Las recetas (ej. item_recipe_dagon) comparten directamente el icono oficial de pergamino
        if item_id.starts_with("item_recipe_") {
            continue;
        }
        if !is_safe_id(item_id) {
            warn!("Id de item con caracteres no validos, se omite su icono: {item_id:?}");
            continue;
        }
        let slugs = collect_item_icon_slugs(item_id, entry.texture_name.as_deref());
        let vpk_candidates = build_vpk_icon_paths(&slugs);
        let mut candidate_urls: Vec<String> = slugs
            .iter()
            .map(|s| format!("{VALVE_CDN_BASE}/items/{s}.png"))
            .collect();
        // Respaldo explicito pedido para Voluntad del Diablo si no existe VPK local
        if item_id == "item_dc_devils_will" {
            candidate_urls.push(format!("{VALVE_CDN_BASE}/items/dagon_5.png"));
        }

        tasks.push(IconTask {
            key: format!("item:{item_id}"),
            dest_rel: item_icon_rel(item_id),
            vpk_candidates,
            candidate_urls,
        });
    }

    info!(
        "Extrayendo/descargando {} iconos oficiales en {ICONS_ROOT_DIR}/...",
        tasks.len()
    );

    let ok_count = AtomicUsize::new(0);
    let vpk_count = AtomicUsize::new(0);
    let cached_count = AtomicUsize::new(0);
    let miss_count = AtomicUsize::new(0);

    let results: Vec<(String, Option<String>)> = std::thread::scope(|scope| {
        let chunk_size = tasks.len().div_ceil(ICON_DOWNLOAD_THREADS).max(1);
        let mut handles = Vec::new();

        for chunk in tasks.chunks(chunk_size) {
            let ok_ref = &ok_count;
            let vpk_ref = &vpk_count;
            let cached_ref = &cached_count;
            let miss_ref = &miss_count;
            handles.push(scope.spawn(move || {
                let mut local_out = Vec::with_capacity(chunk.len());
                for task in chunk {
                    let full_path = root.join(&task.dest_rel);
                    let path = full_path.as_path();
                    if is_cached_png(path) {
                        cached_ref.fetch_add(1, Ordering::Relaxed);
                        ok_ref.fetch_add(1, Ordering::Relaxed);
                        local_out.push((task.key.clone(), Some(task.dest_rel.clone())));
                        continue;
                    }

                    // 1. Intentar extraccion directa desde VPK local de Dota 2 (cubre items exclusivos del evento)
                    let mut saved = false;
                    if let Some(archive) = vpk {
                        for vpk_path in &task.vpk_candidates {
                            let Ok(Some(vtex_bytes)) = archive.read_file(vpk_path) else {
                                continue;
                            };
                            let Some(png_bytes) = decode_vtex_to_png(&vtex_bytes) else {
                                warn!("No se pudo decodificar {vpk_path} (formato VTEX no soportado)");
                                continue;
                            };
                            match write_atomic(path, &png_bytes) {
                                Ok(()) => {
                                    vpk_ref.fetch_add(1, Ordering::Relaxed);
                                    saved = true;
                                    break;
                                }
                                Err(err) => warn!("No se pudo guardar {}: {err}", path.display()),
                            }
                        }
                    }

                    // 2. Fallback al CDN oficial de Dota 2
                    if !saved {
                        for url in &task.candidate_urls {
                            let Some(bytes) = try_download_png(agent, url) else {
                                continue;
                            };
                            match write_atomic(path, &bytes) {
                                Ok(()) => {
                                    saved = true;
                                    break;
                                }
                                Err(err) => warn!("No se pudo guardar {}: {err}", path.display()),
                            }
                        }
                    }

                    if saved {
                        ok_ref.fetch_add(1, Ordering::Relaxed);
                        local_out.push((task.key.clone(), Some(task.dest_rel.clone())));
                    } else {
                        warn!("Sin icono para {}", task.key);
                        miss_ref.fetch_add(1, Ordering::Relaxed);
                        local_out.push((task.key.clone(), None));
                    }
                }
                local_out
            }));
        }

        let mut merged = Vec::with_capacity(tasks.len());
        for handle in handles {
            match handle.join() {
                Ok(part) => merged.extend(part),
                Err(_) => warn!("Un hilo de descarga de iconos termino con panico; sus iconos quedan sin ruta"),
            }
        }
        merged
    });

    let recipe_icon_path = apply_icon_paths(heroes, items, souvenirs, event_items, results);

    info!(
        "Iconos listos: {} ok ({} en cache, {} extraidos del VPK local), {} faltantes",
        ok_count.load(Ordering::Relaxed),
        cached_count.load(Ordering::Relaxed),
        vpk_count.load(Ordering::Relaxed),
        miss_count.load(Ordering::Relaxed)
    );

    Ok(recipe_icon_path)
}

fn apply_icon_paths(
    heroes: &mut BTreeMap<String, HeroPool>,
    items: &mut BTreeMap<String, ItemEntry>,
    souvenirs: &mut BTreeMap<String, SouvenirEntry>,
    event_items: &mut BTreeMap<String, EventItem>,
    results: Vec<(String, Option<String>)>,
) -> Option<String> {
    let mut recipe_icon_path = None;
    for (key, rel_path) in results {
        if key == "__recipe__" {
            recipe_icon_path = rel_path;
        } else if let Some(hero_id) = key.strip_prefix("hero:") {
            if let Some(hero) = heroes.get_mut(hero_id) {
                hero.icon_path = rel_path;
            }
        } else if let Some(souvenir_id) = key.strip_prefix("souvenir:") {
            if let Some(souvenir) = souvenirs.get_mut(souvenir_id) {
                souvenir.icon_path = rel_path;
            }
        } else if let Some(event_id) = key.strip_prefix("event:") {
            if let Some(event_item) = event_items.get_mut(event_id) {
                event_item.icon_path = rel_path;
            }
        } else if let Some(item_id) = key.strip_prefix("item:")
            && let Some(item) = items.get_mut(item_id)
        {
            item.icon_path = rel_path;
        }
    }

    // Asignar recipe.png a cualquier item_recipe_* incluido como componente
    if let Some(ref rec_path) = recipe_icon_path {
        for (item_id, item) in items.iter_mut() {
            if item_id.starts_with("item_recipe_") {
                item.icon_path = Some(rec_path.clone());
            }
        }
    }
    recipe_icon_path
}

// Con --no-icons: reutiliza los PNG ya presentes en data/icons sin descargar nada
fn assign_cached_icons(
    root: &Path,
    heroes: &mut BTreeMap<String, HeroPool>,
    items: &mut BTreeMap<String, ItemEntry>,
    souvenirs: &mut BTreeMap<String, SouvenirEntry>,
    event_items: &mut BTreeMap<String, EventItem>,
) -> Option<String> {
    let cached = |rel: String| is_cached_png(&root.join(&rel)).then_some(rel);
    let mut results = vec![("__recipe__".to_string(), cached(recipe_icon_rel()))];
    results.extend(
        heroes
            .keys()
            .filter(|id| is_safe_id(id))
            .map(|id| (format!("hero:{id}"), cached(hero_icon_rel(id)))),
    );
    results.extend(
        items
            .keys()
            .filter(|id| is_safe_id(id) && !id.starts_with("item_recipe_"))
            .map(|id| (format!("item:{id}"), cached(item_icon_rel(id)))),
    );
    results.extend(
        souvenirs
            .keys()
            .filter(|id| is_safe_id(id))
            .map(|id| (format!("souvenir:{id}"), cached(souvenir_icon_rel(id)))),
    );
    results.extend(event_items.keys().map(|id| (format!("event:{id}"), cached(item_icon_rel(id)))));
    apply_icon_paths(heroes, items, souvenirs, event_items, results)
}

// Sufijos con que Valve nombra los iconos por atributo (vambrace_str, power_treads_int...)
fn attribute_icon_suffix(attribute: Attribute) -> &'static str {
    match attribute {
        Attribute::Strength => "str",
        Attribute::Agility => "agi",
        Attribute::Intelligence => "int",
    }
}

// Con `agent` en None (--no-icons) solo reutiliza los PNG ya presentes en data/icons
fn attach_route_icons(
    root: &Path,
    dataset: &mut MidwayDataset,
    agent: Option<&Agent>,
    vpk: Option<&VpkArchive>,
) {
    let mut assignments: Vec<(String, usize, String)> = Vec::new();
    for (item_id, item) in &dataset.items {
        if item.recipes.len() < 2 || !is_safe_id(item_id) {
            continue;
        }
        let slugs = collect_item_icon_slugs(item_id, item.texture_name.as_deref());
        for (route_idx, route) in item.recipes.iter().enumerate() {
            let Some(attribute) = route_attribute(dataset, route) else {
                continue;
            };
            let suffix = attribute_icon_suffix(attribute);
            let dest_rel = format!("{ICONS_ROOT_DIR}/items/{item_id}_{suffix}.png");
            let dest_path = root.join(&dest_rel);
            let dest = dest_path.as_path();
            let variant_slugs: Vec<String> = slugs.iter().map(|s| format!("{s}_{suffix}")).collect();
            let saved = is_cached_png(dest)
                || agent.is_some_and(|agent| fetch_icon_variant(agent, vpk, &variant_slugs, dest));
            if saved {
                assignments.push((item_id.clone(), route_idx, dest_rel));
            }
        }
    }

    info!("Iconos por ruta de atributo: {}", assignments.len());
    for (item_id, route_idx, rel) in assignments {
        if let Some(route) = dataset
            .items
            .get_mut(&item_id)
            .and_then(|item| item.recipes.get_mut(route_idx))
        {
            route.icon_path = Some(rel);
        }
    }
}

fn fetch_icon_variant(agent: &Agent, vpk: Option<&VpkArchive>, slugs: &[String], dest: &Path) -> bool {
    if let Some(archive) = vpk {
        for vpk_path in build_vpk_icon_paths(slugs) {
            if let Ok(Some(vtex)) = archive.read_file(&vpk_path)
                && let Some(png) = decode_vtex_to_png(&vtex)
            {
                return write_atomic(dest, &png)
                    .inspect_err(|err| warn!("No se pudo guardar {}: {err}", dest.display()))
                    .is_ok();
            }
        }
    }
    slugs.iter().any(|slug| {
        try_download_png(agent, &format!("{VALVE_CDN_BASE}/items/{slug}.png"))
            .is_some_and(|png| write_atomic(dest, &png).is_ok())
    })
}

fn recipe_icon_rel() -> String {
    format!("{ICONS_ROOT_DIR}/recipe.png")
}

fn hero_icon_rel(hero_id: &str) -> String {
    format!("{ICONS_ROOT_DIR}/heroes/{hero_id}.png")
}

// "file://{images}/spellicons/bex_shriek.png" -> "panorama/images/spellicons/bex_shriek_png.vtex_c"
fn panorama_file_to_vpk_path(texture: &str) -> Option<String> {
    let rel = texture.strip_prefix("file://{images}/")?;
    let stem = rel.strip_suffix(".png")?;
    Some(format!("panorama/images/{stem}_png.vtex_c"))
}

fn souvenir_icon_rel(souvenir_id: &str) -> String {
    format!("{ICONS_ROOT_DIR}/souvenirs/{souvenir_id}.png")
}

fn item_icon_rel(item_id: &str) -> String {
    format!("{ICONS_ROOT_DIR}/items/{item_id}.png")
}

// Los ids remotos terminan en nombres de archivo: solo [a-z0-9_]
fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_cached_png(path: &Path) -> bool {
    use std::io::Read;
    let mut header = [0u8; PNG_SIGNATURE.len()];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut header))
        .is_ok_and(|()| header == PNG_SIGNATURE)
}

// Escribe a un temporal y renombra, para no dejar archivos truncados si el proceso se corta
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

fn collect_item_icon_slugs(item_id: &str, texture_name: Option<&str>) -> Vec<String> {
    let mut slugs: Vec<String> = Vec::new();
    let mut push_slug = |raw: &str| {
        let s = raw.trim().to_ascii_lowercase();
        if !s.is_empty() && !slugs.contains(&s) {
            slugs.push(s);
        }
    };

    if let Some(tex) = texture_name {
        let leaf = tex.rsplit('/').next().unwrap_or(tex);
        let leaf = leaf.strip_prefix("item_").unwrap_or(leaf);
        push_slug(leaf);
        if let Some(no_dc) = leaf.strip_prefix("dc_") {
            push_slug(no_dc);
        }
    }

    if let Some(no_item) = item_id.strip_prefix("item_") {
        push_slug(no_item);
    }
    if let Some(no_dc) = item_id.strip_prefix("item_dc_") {
        push_slug(no_dc);
    }

    slugs
}

fn build_vpk_icon_paths(slugs: &[String]) -> Vec<String> {
    let mut paths = Vec::new();
    for slug in slugs {
        paths.push(format!(
            "panorama/images/items/dark_carnival_game_mode/{slug}_png.vtex_c"
        ));
        paths.push(format!("panorama/images/items/{slug}_png.vtex_c"));
    }
    paths
}

fn try_download_png(agent: &Agent, url: &str) -> Option<Vec<u8>> {
    let mut resp = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .ok()?;
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(ICON_BODY_LIMIT_BYTES)
        .read_to_vec()
        .ok()?;
    if bytes.starts_with(&PNG_SIGNATURE) {
        Some(bytes)
    } else {
        None
    }
}

fn parse_mode_item_keys(
    kv_text: &str,
    raw_items: &BTreeMap<String, RawItemDef>,
) -> Result<BTreeSet<String>, Box<dyn std::error::Error>> {
    let root = parse_kv1(kv_text).map_err(|e| format!("KV1 levels_override error: {e}"))?;
    let abilities = root
        .get("DOTAAbilities")
        .and_then(Kv1Value::as_map)
        .ok_or("Missing DOTAAbilities block in npc_items_levels_override.txt")?;

    let mut out = BTreeSet::new();
    for (key, _) in abilities {
        if !key.starts_with("item_")
            || key.starts_with("item_recipe_")
            // Incluye las reliquias (item_dark_carnival_relic_*)
            || key.starts_with("item_dark_carnival_")
        {
            continue;
        }
        if let Some(def) = raw_items.get(key)
            && (def.is_recipe || def.is_obsolete)
        {
            continue;
        }
        out.insert(key.clone());
    }
    Ok(out)
}


fn build_http_agent() -> Result<Agent, Box<dyn std::error::Error>> {
    if let Ok(cert_file) = env::var("SSL_CERT_FILE") {
        let cert_path = Path::new(&cert_file);
        if cert_path.exists() {
            let pem_bytes = fs::read(cert_path)?;
            let certs: Vec<Certificate<'static>> = parse_pem(&pem_bytes)
                .filter_map(|item| match item {
                    Ok(PemItem::Certificate(cert)) => Some(cert),
                    _ => None,
                })
                .collect();
            if !certs.is_empty() {
                let tls = TlsConfig::builder()
                    .root_certs(RootCerts::new_with_certs(&certs))
                    .build();
                return Ok(Agent::config_builder()
                    .tls_config(tls)
                    .timeout_global(Some(HTTP_TIMEOUT))
                    .build()
                    .new_agent());
            }
        }
    }
    // ureq no trae timeouts por defecto: un servidor colgado bloquearia los hilos de iconos
    Ok(Agent::config_builder()
        .timeout_global(Some(HTTP_TIMEOUT))
        .build()
        .new_agent())
}

fn fetch_gametracking(agent: &Agent, repo_path: &str) -> Result<String, Box<dyn std::error::Error>> {
    let url = format!("{GAMETRACKING_RAW_BASE}/{repo_path}");
    let body = agent
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .call()?
        .body_mut()
        .with_config()
        .limit(HTTP_BODY_LIMIT_BYTES)
        .read_to_string()?;
    Ok(body)
}

fn load_addon_or_remote(
    agent: &Agent,
    dota_dir: Option<&Path>,
    addon_rel_path: &str,
    remote_path: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    if let Some(dir) = dota_dir {
        let local = dir
            .join("game")
            .join("dota_addons")
            .join("dark_carnival")
            .join(addon_rel_path);
        if local.exists() {
            let bytes = fs::read(&local)?;
            return Ok(decode_valve_text(&bytes));
        }
    }
    fetch_gametracking(agent, remote_path)
}

fn load_vpk_or_remote(
    agent: &Agent,
    vpk: Option<&VpkArchive>,
    vpk_path: &str,
    remote_path: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    if let Some(archive) = vpk
        && let Some(text) = archive.read_text(vpk_path)?
    {
        return Ok(text);
    }
    fetch_gametracking(agent, remote_path)
}

fn load_localizations(
    agent: &Agent,
    dota_dir: Option<&Path>,
    vpk: Option<&VpkArchive>,
) -> Result<LocalizationLayers, Box<dyn std::error::Error>> {
    let mut loc = LocalizationLayers::new();

    if let Some(archive) = vpk {
        for (vpk_file, layer) in [
            ("resource/localization/dota_english.txt", "en"),
            ("resource/localization/items_english.txt", "en"),
            ("resource/localization/abilities_english.txt", "en"),
            ("resource/localization/darkcarnival_english.txt", "en"),
            ("resource/localization/dark_carnival_game_mode_english.txt", "en"),
            ("resource/localization/dota_spanish.txt", "es"),
            ("resource/localization/items_spanish.txt", "es"),
            ("resource/localization/abilities_spanish.txt", "es"),
            ("resource/localization/darkcarnival_spanish.txt", "es"),
            ("resource/localization/dark_carnival_game_mode_spanish.txt", "es"),
            ("resource/localization/dota_latam.txt", "latam"),
            ("resource/localization/items_latam.txt", "latam"),
            ("resource/localization/abilities_latam.txt", "latam"),
            ("resource/localization/darkcarnival_latam.txt", "latam"),
            ("resource/localization/dark_carnival_game_mode_latam.txt", "latam"),
        ] {
            if let Some(text) = archive.read_text(vpk_file)? {
                loc.merge_text(layer, vpk_file, &text);
            }
        }
    } else {
        for remote in [
            "game/dota/pak01_dir/resource/localization/dota_english.txt",
            "game/dota/pak01_dir/resource/localization/abilities_english.txt",
        ] {
            match fetch_gametracking(agent, remote) {
                Ok(text) => loc.merge_text("en", remote, &text),
                Err(err) => warn!("No se pudo descargar {remote}: {err}"),
            }
        }
    }

    if let Some(dir) = dota_dir {
        let res_dir = dir
            .join("game")
            .join("dota_addons")
            .join("dark_carnival")
            .join("resource");
        for (file, layer) in [
            ("addon_english.txt", "en"),
            ("addon_spanish.txt", "es"),
            ("addon_latam.txt", "latam"),
        ] {
            let path = res_dir.join(file);
            if path.exists() {
                let bytes = fs::read(&path)?;
                let text = decode_valve_text(&bytes);
                loc.merge_text(layer, &path.display().to_string(), &text);
            }
        }
    } else {
        let remote = "game/dota_addons/dark_carnival/resource/addon_english.txt";
        match fetch_gametracking(agent, remote) {
            Ok(text) => loc.merge_text("en", remote, &text),
            Err(err) => warn!("No se pudo descargar {remote}: {err}"),
        }
    }

    Ok(loc)
}

fn load_overrides_es(root: &Path) -> Result<BTreeMap<String, ItemTextOverride>, Box<dyn std::error::Error>> {
    let path_buf = root.join(OVERRIDES_ES_PATH);
    let path = path_buf.as_path();
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = fs::read_to_string(path)?;
    let map: BTreeMap<String, ItemTextOverride> = serde_json::from_str(&text)?;
    Ok(map)
}

// Los items con niveles (Dagon 3, Necronomicon 3) declaran un valor por nivel en la misma linea
// ("6 7 8 9 10"): cada item se queda con el de su nivel
fn apply_item_levels(items: &mut BTreeMap<String, RawItemDef>) {
    for item in items.values_mut() {
        let Some(level) = item.base_level else {
            continue;
        };
        for value in item.values.values_mut() {
            let per_level: Vec<&str> = value.split_whitespace().collect();
            if per_level.len() > 1 {
                *value = per_level[level.saturating_sub(1).min(per_level.len() - 1)].to_owned();
            }
        }
    }
}

fn merge_items_kv1(
    out: &mut BTreeMap<String, RawItemDef>,
    kv_text: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let root = parse_kv1(kv_text).map_err(|e| format!("KV1 parse error: {e}"))?;
    let abilities = root
        .get("DOTAAbilities")
        .and_then(Kv1Value::as_map)
        .ok_or("Missing DOTAAbilities block")?;

    for (key, val) in abilities {
        if key.eq_ignore_ascii_case("Version") {
            continue;
        }
        let Some(fields) = val.as_map() else {
            continue;
        };

        let entry = out.entry(key.clone()).or_default();
        for (field_name, field_val) in fields {
            match field_name.to_ascii_lowercase().as_str() {
                "itemcost" => {
                    if let Some(s) = field_val.as_str()
                        && let Ok(cost) = s.trim().parse::<u32>()
                    {
                        entry.cost = cost;
                    }
                }
                "abilitytexturename" => {
                    if let Some(s) = field_val.as_str() {
                        entry.texture_name = Some(s.to_string());
                    }
                }
                "itemrecipe" => {
                    if let Some(s) = field_val.as_str() {
                        entry.is_recipe = s.trim() == "1";
                    }
                }
                "isobsolete" => {
                    if let Some(s) = field_val.as_str() {
                        entry.is_obsolete = s.trim() == "1";
                    }
                }
                "isantique" => {
                    if let Some(s) = field_val.as_str() {
                        entry.is_antique_flag = s.trim() == "1";
                    }
                }
                "itemresult" => {
                    if let Some(s) = field_val.as_str() {
                        entry.item_result = Some(s.trim().to_string());
                    }
                }
                "itembaselevel" => {
                    if let Some(s) = field_val.as_str() {
                        entry.base_level = s.trim().parse::<usize>().ok();
                    }
                }
                "itemrequirements" => {
                    if let Some(req_map) = field_val.as_map() {
                        entry.requirements.clear();
                        for (_, line_val) in req_map {
                            if let Some(line) = line_val.as_str() {
                                let comps: Vec<String> = line
                                    .split(';')
                                    .map(|part| part.trim().trim_end_matches('*').to_string())
                                    .filter(|s| !s.is_empty())
                                    .collect();
                                if !comps.is_empty() {
                                    entry.requirements.push(comps);
                                }
                            }
                        }
                    }
                }
                "abilityvalues" => {
                    if let Some(val_map) = field_val.as_map() {
                        for (vk, vv) in val_map {
                            if let Some(s) = vv.as_str() {
                                entry
                                    .values
                                    .insert(vk.to_ascii_lowercase(), s.trim().to_string());
                            } else if let Some(inner) = vv.get_str("value") {
                                entry
                                    .values
                                    .insert(vk.to_ascii_lowercase(), inner.trim().to_string());
                            }
                        }
                    }
                }
                "abilityspecial" => {
                    if let Some(spec_map) = field_val.as_map() {
                        for (_, block) in spec_map {
                            if let Some(inner_map) = block.as_map() {
                                for (sk, sv) in inner_map {
                                    if !sk.eq_ignore_ascii_case("var_type")
                                        && let Some(s) = sv.as_str()
                                    {
                                        entry
                                            .values
                                            .insert(sk.to_ascii_lowercase(), s.trim().to_string());
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    Ok(())
}

type HeroPoolsResult = (BTreeMap<String, HeroPool>, BTreeSet<String>, BTreeSet<String>);

fn parse_hero_pools(
    vdata_text: &str,
    loc: &LocalizationLayers,
) -> Result<HeroPoolsResult, Box<dyn std::error::Error>> {
    let root = parse_kv3(vdata_text).map_err(|e| format!("KV3 parse error: {e}"))?;
    let obj = root
        .as_object()
        .ok_or("Expected root KV3 object in item_pool.vdata")?;

    let mut heroes = BTreeMap::new();
    let mut antique_ids = BTreeSet::new();
    let mut pool_item_ids = BTreeSet::new();

    for (key, val) in obj {
        let Some(hero_obj) = val.as_object() else {
            continue;
        };
        let Some(hero_internal) = hero_obj.get("m_sHeroName").and_then(|v| v.as_str()) else {
            continue;
        };

        let items = extract_vec_names(hero_obj.get("m_Items"));
        let antiques = extract_vec_names(hero_obj.get("m_Antiques"));
        let souvenirs = extract_vec_names(hero_obj.get("m_Souvenirs"));
        let flex_souvenirs = extract_vec_names(hero_obj.get("m_FlexSouvenirPool"));

        for id in &items {
            pool_item_ids.insert(id.clone());
        }
        for id in &antiques {
            antique_ids.insert(id.clone());
        }

        let display_name = resolve_hero_display_name(hero_internal, key, loc, true);
        let display_name_en = resolve_hero_display_name(hero_internal, key, loc, false);

        heroes.insert(
            key.clone(),
            HeroPool {
                id: key.clone(),
                internal_name: hero_internal.to_string(),
                display_name,
                display_name_en,
                icon_path: None,
                numeric_id: None,
                items,
                antiques,
                souvenirs,
                flex_souvenirs,
                search_key: String::new(),
            },
        );
    }

    Ok((heroes, antique_ids, pool_item_ids))
}

fn build_souvenirs(
    heroes: &BTreeMap<String, HeroPool>,
    raw_items: &BTreeMap<String, RawItemDef>,
    loc: &LocalizationLayers,
    affixes_text: &str,
) -> Result<BTreeMap<String, SouvenirEntry>, Box<dyn std::error::Error>> {
    let mut affixes = parse_souvenir_affixes(affixes_text, loc)?;

    // Recuerdo -> (heroes que lo tienen como propio, heroes que lo tienen en el pool compartido)
    let mut owners: BTreeMap<&str, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
    for (hero_id, hero) in heroes {
        for id in &hero.souvenirs {
            owners.entry(id).or_default().0.insert(hero_id.clone());
        }
        for id in &hero.flex_souvenirs {
            owners.entry(id).or_default().1.insert(hero_id.clone());
        }
    }

    let mut out = BTreeMap::new();
    for (id, (own, flex)) in owners {
        let def = raw_items.get(id);
        if def.is_none() {
            warn!("Recuerdo sin definicion en npc_items_relics: {id}");
        }
        let values = def.map(|d| d.values.clone()).unwrap_or_default();
        let tooltip_key = format!("dota_tooltip_ability_{id}");
        let display_name = loc
            .lookup_es(&tooltip_key)
            .map(|(s, _)| strip_valve_grammar_tags(&s))
            .unwrap_or_else(|| prettify_item_id(id));
        let display_name_en = loc
            .lookup_en(&tooltip_key)
            .map(|s| strip_valve_grammar_tags(&s))
            .unwrap_or_else(|| prettify_item_id(id));
        let raw_desc = loc
            .lookup_es(&format!("{tooltip_key}_description"))
            .map(|(s, _)| s)
            .unwrap_or_default();
        let sentence_labels = |bonuses: Vec<ItemBonus>| -> Vec<ItemBonus> {
            bonuses
                .into_iter()
                .map(|bonus| ItemBonus {
                    label: sentence_case(&bonus.label),
                    ..bonus
                })
                .collect()
        };
        let bonuses = sentence_labels(build_bonuses(id, &values, loc, Lang::Es));
        let bonuses_en = sentence_labels(build_bonuses(id, &values, loc, Lang::En));
        let description_en = loc
            .lookup_en(&format!("{tooltip_key}_description"))
            .map(|s| clean_and_interpolate_text(&s, &values))
            .unwrap_or_default();

        out.insert(
            id.to_owned(),
            SouvenirEntry {
                id: id.to_owned(),
                display_name,
                display_name_en,
                icon_path: None,
                description: clean_and_interpolate_text(&raw_desc, &values),
                description_en,
                bonuses_en,
                bonuses,
                affixes: affixes.remove(id).unwrap_or_default(),
                hero_ids: own.into_iter().collect(),
                flex_hero_ids: flex.into_iter().collect(),
                texture_name: def.and_then(|d| d.texture_name.clone()),
                search_key: String::new(),
            },
        );
    }
    Ok(out)
}

// npc_items_souvenir_affixes.txt: cada afijo sube valores de un Recuerdo, uno por nivel
// ("duration" "0 0 2 3"). Devuelve Recuerdo -> afijos que lo afectan.
fn parse_souvenir_affixes(
    text: &str,
    loc: &LocalizationLayers,
) -> Result<BTreeMap<String, Vec<SouvenirAffix>>, Box<dyn std::error::Error>> {
    let root = parse_kv1(text).map_err(|e| format!("KV1 souvenir affixes error: {e}"))?;
    let abilities = root
        .get("DOTAAbilities")
        .and_then(Kv1Value::as_map)
        .ok_or("Missing DOTAAbilities block in npc_items_souvenir_affixes.txt")?;

    let mut out: BTreeMap<String, Vec<SouvenirAffix>> = BTreeMap::new();
    for (affix_id, def) in abilities {
        let Some(targets) = def.get("AbilityValues").and_then(Kv1Value::as_map) else {
            continue;
        };
        for (souvenir_id, stats) in targets {
            let Some(stats) = stats.as_map() else {
                continue;
            };
            let stats: Vec<AffixStat> = stats
                .iter()
                .filter_map(|(key, value)| affix_stat(souvenir_id, key, value, loc))
                .collect();
            if !stats.is_empty() {
                out.entry(souvenir_id.to_ascii_lowercase())
                    .or_default()
                    .push(SouvenirAffix {
                        id: affix_id.clone(),
                        stats,
                    });
            }
        }
    }
    Ok(out)
}

fn affix_stat(
    souvenir_id: &str,
    key: &str,
    value: &Kv1Value,
    loc: &LocalizationLayers,
) -> Option<AffixStat> {
    let raw = value.as_str().or_else(|| value.get_str("value"))?;
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let tooltip_key = format!("dota_tooltip_ability_{souvenir_id}_{key}");
    let fallback = sentence_case(&key.replace('_', " "));
    let label_for = |lang: Lang| -> String {
        loc.lookup(lang, &tooltip_key)
            .filter(|s| !s.trim().is_empty())
            .map(|raw| sentence_case(&format_bonus_label(&raw, tokens[0], loc, lang).1))
            .unwrap_or_else(|| fallback.clone())
    };
    // Los valores (+, %) salen del formato de la etiqueta en espanol; son iguales en ingles
    let levels = match loc.lookup(Lang::Es, &tooltip_key).filter(|s| !s.trim().is_empty()) {
        Some(raw_label) => tokens
            .iter()
            .map(|t| format_bonus_label(&raw_label, t, loc, Lang::Es).0)
            .collect(),
        None => tokens.iter().map(|t| (*t).to_owned()).collect(),
    };
    Some(AffixStat {
        key: key.to_ascii_lowercase(),
        label: label_for(Lang::Es),
        label_en: label_for(Lang::En),
        levels,
    })
}

// Las etiquetas de las reliquias vienen en mayusculas y con ":" ("DURACION:"); se pasan a
// tipo oracion para que lean igual que el resto de la interfaz
fn sentence_case(label: &str) -> String {
    let trimmed = label.trim().trim_end_matches(':').trim();
    let has_lowercase = trimmed.chars().any(char::is_lowercase);
    let base = if has_lowercase {
        trimmed.to_owned()
    } else {
        trimmed.to_lowercase()
    };
    let mut chars = base.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn extract_vec_names(node: Option<&crate::kv3::Kv3Value>) -> Vec<String> {
    node.and_then(|n| n.get("m_vecItemNames"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|el| el.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
struct RawRecipe {
    recipe_item_id: String,
    scroll_cost: u32,
    components: Vec<String>,
}

fn collect_recipes(raw_items: &BTreeMap<String, RawItemDef>) -> BTreeMap<String, Vec<RawRecipe>> {
    let mut by_result: BTreeMap<String, Vec<RawRecipe>> = BTreeMap::new();

    for (recipe_id, def) in raw_items {
        if !def.is_recipe || def.is_obsolete {
            continue;
        }
        let Some(result_id) = &def.item_result else {
            continue;
        };
        if def.requirements.is_empty() {
            continue;
        }

        let list = by_result.entry(result_id.clone()).or_default();
        for comps in &def.requirements {
            let duplicate = list
                .iter()
                .any(|existing| existing.scroll_cost == def.cost && existing.components == *comps);
            if !duplicate {
                list.push(RawRecipe {
                    recipe_item_id: recipe_id.clone(),
                    scroll_cost: def.cost,
                    components: comps.clone(),
                });
            }
        }
    }

    by_result
}

fn collect_relevant_items(
    antique_ids: &BTreeSet<String>,
    pool_item_ids: &BTreeSet<String>,
    mode_override_ids: &BTreeSet<String>,
    recipes_by_result: &BTreeMap<String, Vec<RawRecipe>>,
) -> BTreeSet<String> {
    let mut relevant = BTreeSet::new();
    let mut queue = VecDeque::new();

    for id in antique_ids
        .iter()
        .chain(pool_item_ids.iter())
        .chain(mode_override_ids.iter())
    {
        if relevant.insert(id.clone()) {
            queue.push_back(id.clone());
        }
    }

    while let Some(current) = queue.pop_front() {
        if let Some(routes) = recipes_by_result.get(&current) {
            for route in routes {
                for comp in &route.components {
                    if relevant.insert(comp.clone()) {
                        queue.push_back(comp.clone());
                    }
                }
            }
        }
    }

    relevant
}

fn compute_item_cost(
    item_id: &str,
    raw_items: &BTreeMap<String, RawItemDef>,
    recipes_by_result: &BTreeMap<String, Vec<RawRecipe>>,
    cache: &mut BTreeMap<String, u32>,
    visiting: &mut BTreeSet<String>,
) -> u32 {
    if let Some(&cached) = cache.get(item_id) {
        return cached;
    }
    if !visiting.insert(item_id.to_string()) {
        return raw_items.get(item_id).map(|d| d.cost).unwrap_or(0);
    }

    let base_cost = raw_items.get(item_id).map(|d| d.cost).unwrap_or(0);
    let computed = if let Some(routes) = recipes_by_result.get(item_id) {
        routes
            .iter()
            .map(|r| {
                let parts = r
                    .components
                    .iter()
                    .map(|c| compute_item_cost(c, raw_items, recipes_by_result, cache, visiting))
                    .fold(0u32, u32::saturating_add);
                r.scroll_cost.saturating_add(parts)
            })
            .min()
            .filter(|&c| c > 0)
            .unwrap_or(base_cost)
    } else {
        base_cost
    };

    visiting.remove(item_id);
    cache.insert(item_id.to_string(), computed);
    computed
}

fn build_bonuses(
    item_id: &str,
    values: &BTreeMap<String, String>,
    loc: &LocalizationLayers,
    lang: Lang,
) -> Vec<ItemBonus> {
    let mut bonuses = Vec::new();
    for (key, value) in values {
        if is_zero_value(value) {
            continue;
        }
        let tooltip_key = format!("dota_tooltip_ability_{item_id}_{key}");
        let Some(raw_label) = loc.lookup(lang, &tooltip_key) else {
            continue;
        };
        if raw_label.trim().is_empty() {
            continue;
        }
        let (formatted_val, label) = format_bonus_label(&raw_label, value, loc, lang);
        bonuses.push(ItemBonus {
            key: key.clone(),
            label,
            value: formatted_val,
        });
    }
    bonuses
}

fn is_zero_value(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return true;
    }
    trimmed
        .split_whitespace()
        .all(|tok| tok.parse::<f64>().is_ok_and(|n| n == 0.0))
}

fn format_bonus_label(
    raw_label: &str,
    value: &str,
    loc: &LocalizationLayers,
    lang: Lang,
) -> (String, String) {
    let mut text = raw_label.trim().to_string();
    let is_percent = text.starts_with('%');
    if is_percent {
        text = text.trim_start_matches('%').to_string();
    }

    let has_plus = text.starts_with('+');
    if has_plus {
        text = text.trim_start_matches('+').to_string();
    }

    let resolved_label = if let Some(var_name) = text.strip_prefix('$') {
        let var_key = format!("dota_ability_variable_{var_name}");
        let raw = loc
            .lookup(lang, &var_key)
            .unwrap_or_else(|| var_name.replace('_', " "));
        clean_html(&raw)
    } else {
        clean_html(&text)
    };

    let mut formatted_val = value.trim().to_string();
    if has_plus && !formatted_val.starts_with('+') && !formatted_val.starts_with('-') {
        formatted_val = format!("+{formatted_val}");
    }
    if is_percent && !formatted_val.ends_with('%') {
        formatted_val.push('%');
    }

    (formatted_val, resolved_label.trim().to_string())
}

fn resolve_hero_display_name(
    hero_internal: &str,
    hero_key: &str,
    loc: &LocalizationLayers,
    prefer_es: bool,
) -> String {
    let lookup = |k: &str| -> Option<String> {
        if prefer_es {
            loc.lookup_es(k).map(|(s, _)| s)
        } else {
            loc.lookup_en(k)
        }
    };

    for candidate in [
        hero_internal.to_string(),
        format!("{hero_internal}:n"),
        format!("dota_statue_name_model_{hero_key}"),
    ] {
        if let Some(name) = lookup(&candidate) {
            return clean_html(&name);
        }
    }

    if let Some(aliases) = lookup(&format!("{hero_internal}__name_alias"))
        && let Some(first) = aliases.split(';').next()
        && !first.trim().is_empty()
    {
        return first.trim().to_string();
    }

    match hero_key {
        "bex" => "Bex & Bogg".to_string(),
        "shredder" => "Timbersaw".to_string(),
        "windrunner" => "Windranger".to_string(),
        "keeper_of_the_light" => "Keeper of the Light".to_string(),
        _ => prettify_hero_id(hero_key),
    }
}

fn clean_and_interpolate_text(raw: &str, values: &BTreeMap<String, String>) -> String {
    if raw.is_empty() {
        return String::new();
    }

    let chars: Vec<char> = raw.chars().collect();
    let mut interpolated = String::with_capacity(raw.len());
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '%' {
            if chars.get(i + 1) == Some(&'%') {
                interpolated.push('%');
                i += 2;
                continue;
            }
            if let Some(end_offset) = chars[i + 1..].iter().position(|&c| c == '%') {
                let token: String = chars[i + 1..i + 1 + end_offset].iter().collect();
                let key_clean = token.trim_start_matches(['+', '-']).to_ascii_lowercase();
                if let Some(val) = values.get(&key_clean) {
                    interpolated.push_str(val);
                    i += end_offset + 2;
                    continue;
                }
            }
        }
        interpolated.push(chars[i]);
        i += 1;
    }

    clean_html(&interpolated)
}

fn clean_html(input: &str) -> String {
    let text = strip_valve_grammar_tags(input)
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("<h1>", "\n")
        .replace("</h1>", ": ");

    // Solo "<" seguido de letra o "/" abre una etiqueta; "vida < 50%" se conserva
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '<' if !in_tag
                && chars
                    .peek()
                    .is_some_and(|next| next.is_ascii_alphabetic() || *next == '/') =>
            {
                in_tag = true;
            }
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }

    out.lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn strip_valve_grammar_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("#|") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        if let Some(end) = after_open.find("|#") {
            rest = &after_open[end + 2..];
        } else {
            out.push_str("#|");
            rest = after_open;
        }
    }
    out.push_str(rest);
    out.replace('\u{00A0}', " ").trim().to_string()
}

fn prettify_item_id(item_id: &str) -> String {
    let trimmed = item_id
        .strip_prefix("item_dc_")
        .or_else(|| item_id.strip_prefix("item_dark_carnival_"))
        .or_else(|| item_id.strip_prefix("item_"))
        .unwrap_or(item_id);
    title_case_words(trimmed)
}

fn prettify_hero_id(hero_id: &str) -> String {
    let trimmed = hero_id.strip_prefix("npc_dota_hero_").unwrap_or(hero_id);
    title_case_words(trimmed)
}

fn title_case_words(s: &str) -> String {
    s.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
