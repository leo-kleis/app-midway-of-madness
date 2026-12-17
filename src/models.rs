use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::i18n::{is_english, pick};

const RECIPE_ID_PREFIX: &str = "item_recipe_";
// Version del extractor que escribio el dataset. Sube cuando el extractor cambia lo que escribe
// aunque los datos de Dota sean los mismos (la 3 deja un solo valor por nivel en Dagon y
// Necronomicon; la 4 agrega los items del evento fuera del catalogo; la 5, los ids numericos de
// heroes e items); la app vuelve a extraer en segundo plano un dataset de otra version
pub const DATASET_SCHEMA_VERSION: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MidwayDataset {
    pub schema_version: u32,
    pub language_priority: Vec<String>,
    pub dota_local_detected: bool,
    pub recipe_icon_path: Option<String>,
    pub heroes: BTreeMap<String, HeroPool>,
    pub items: BTreeMap<String, ItemEntry>,
    #[serde(default)]
    pub souvenirs: BTreeMap<String, SouvenirEntry>,
    // Items del evento que no se compran ni se arman (no estan en el catalogo) pero pueden pasar
    // por el inventario en una partida, como el Huevo fragil: nombre e icono para el historial
    #[serde(default)]
    pub event_items: BTreeMap<String, EventItem>,
    // Id numerico de Dota de cada item -> su id de texto. Los datos publicos de una partida y los
    // eventos de compra nombran los items por ese numero
    #[serde(default)]
    pub item_numeric_ids: BTreeMap<u32, String>,
    // Huella de las fuentes al momento de extraer; sirve para detectar datos nuevos
    #[serde(default)]
    pub source_fingerprint: Option<SourceFingerprint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventItem {
    pub id: String,
    pub display_name: String,
    pub display_name_en: String,
    #[serde(default)]
    pub texture_name: Option<String>,
    #[serde(default)]
    pub icon_path: Option<String>,
}

impl EventItem {
    pub fn name(&self) -> &str {
        localized(&self.display_name, &self.display_name_en)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFingerprint {
    // Archivos de la instalacion de Dota (tamano y fecha)
    pub local: String,
    // Hash del pool de items publicado en GameTracking; None si no habia red
    pub remote: Option<String>,
}

impl MidwayDataset {
    // Precalcula datos derivados que no se guardan en el JSON
    pub fn prepare(&mut self) {
        self.label_upgrade_levels();
        for hero in self.heroes.values_mut() {
            hero.search_key = build_search_key(&[&hero.display_name, &hero.display_name_en, &hero.id]);
        }
        for item in self.items.values_mut() {
            item.search_key = build_search_key(&[&item.display_name, &item.display_name_en, &item.id]);
        }
        for souvenir in self.souvenirs.values_mut() {
            souvenir.search_key =
                build_search_key(&[&souvenir.display_name, &souvenir.display_name_en, &souvenir.id]);
        }
    }

    // Items que suben de nivel con el mismo nombre (item_dagon, item_dagon_2 ... item_dagon_5):
    // se rotulan "Dagon 1" a "Dagon 5" y desde el nivel 2 se ocultan del catalogo
    fn label_upgrade_levels(&mut self) {
        let mut levels: Vec<(String, u8)> = Vec::new();
        for (id, item) in &self.items {
            let Some((base_id, level)) = split_level_suffix(id) else {
                continue;
            };
            let same_family = self
                .items
                .get(base_id)
                .is_some_and(|base| base.display_name == item.display_name);
            if same_family {
                levels.push((id.clone(), level));
                levels.push((base_id.to_owned(), 1));
            }
        }
        for (id, level) in levels {
            if let Some(item) = self.items.get_mut(&id)
                && item.upgrade_level.is_none()
            {
                item.upgrade_level = Some(level);
                item.display_name = format!("{} {level}", item.display_name);
                item.display_name_en = format!("{} {level}", item.display_name_en);
            }
        }
    }
}

// "item_dagon_3" -> ("item_dagon", 3); los niveles empiezan en 2
fn split_level_suffix(id: &str) -> Option<(&str, u8)> {
    let (base, suffix) = id.rsplit_once('_')?;
    let level: u8 = suffix.parse().ok()?;
    (level >= 2).then_some((base, level))
}

fn build_search_key(parts: &[&str]) -> String {
    fold_for_search(&parts.join("\n"))
}

// Minusculas y sin acentos ni enie: "Núcleo" y "nucleo" se encuentran igual. Se aplica tanto a
// lo que se escribe en el buscador como a los nombres
pub fn fold_for_search(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeroPool {
    pub id: String,
    pub internal_name: String,
    pub display_name: String,
    pub display_name_en: String,
    pub icon_path: Option<String>,
    // Id numerico del heroe en Dota (HeroID), como lo nombran los datos publicos de una partida
    #[serde(default)]
    pub numeric_id: Option<u32>,
    pub items: Vec<String>,
    pub antiques: Vec<String>,
    // Recuerdos propios del heroe y los de su pool compartido (m_FlexSouvenirPool)
    #[serde(default)]
    pub souvenirs: Vec<String>,
    #[serde(default)]
    pub flex_souvenirs: Vec<String>,
    #[serde(skip)]
    pub search_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemCategory {
    Antique,
    PoolItem,
    SimpleItem,
    Component,
    Relic,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemEntry {
    pub id: String,
    pub display_name: String,
    pub display_name_en: String,
    pub translated_to_es: bool,
    pub category: ItemCategory,
    pub is_antique_flag: bool,
    pub texture_name: Option<String>,
    pub icon_path: Option<String>,
    pub cost: u32,
    pub computed_total_cost: u32,
    pub description: String,
    #[serde(default)]
    pub description_en: String,
    pub lore: Option<String>,
    pub bonuses: Vec<ItemBonus>,
    #[serde(default)]
    pub bonuses_en: Vec<ItemBonus>,
    pub raw_values: BTreeMap<String, String>,
    pub recipes: Vec<RecipeRoute>,
    pub builds_into: Vec<String>,
    pub available_for_heroes: Vec<String>,
    #[serde(skip)]
    pub search_key: String,
    // Nivel dentro de una familia de mejoras (Dagon 1 a 5); None si el item no sube de nivel
    #[serde(skip)]
    pub upgrade_level: Option<u8>,
}

impl HeroPool {
    pub fn name(&self) -> &str {
        pick(&self.display_name, &self.display_name_en)
    }
}

// Texto en el idioma activo; si falta la version en ingles, queda la de espanol
fn localized<'a>(es: &'a str, en: &'a str) -> &'a str {
    pick(es, en)
}

fn localized_list<'a, T>(es: &'a [T], en: &'a [T]) -> &'a [T] {
    if is_english() && !en.is_empty() { en } else { es }
}

impl ItemEntry {
    pub fn name(&self) -> &str {
        localized(&self.display_name, &self.display_name_en)
    }

    // El otro idioma, para mostrarlo como subtitulo
    pub fn alternate_name(&self) -> &str {
        if is_english() { &self.display_name } else { &self.display_name_en }
    }

    pub fn description(&self) -> &str {
        localized(&self.description, &self.description_en)
    }

    pub fn bonuses(&self) -> &[ItemBonus] {
        localized_list(&self.bonuses, &self.bonuses_en)
    }

    pub fn is_recipe(&self) -> bool {
        self.id.starts_with(RECIPE_ID_PREFIX)
    }

    // Los niveles intermedios de una mejora no se listan en el catalogo
    pub fn is_upgrade_level(&self) -> bool {
        self.upgrade_level.is_some_and(|level| level >= 2)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemBonus {
    pub key: String,
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecipeRoute {
    pub recipe_item_id: String,
    pub scroll_cost: u32,
    pub components: Vec<String>,
    pub total_cost: u32,
    // Icono propio del item armado por esta ruta (ej. Avambrazo de fuerza/agilidad/inteligencia)
    #[serde(default)]
    pub icon_path: Option<String>,
}

// Recuerdo (Souvenir): reliquia del evento que el heroe elige durante la partida
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SouvenirEntry {
    pub id: String,
    pub display_name: String,
    pub display_name_en: String,
    pub icon_path: Option<String>,
    pub description: String,
    #[serde(default)]
    pub description_en: String,
    pub bonuses: Vec<ItemBonus>,
    #[serde(default)]
    pub bonuses_en: Vec<ItemBonus>,
    pub affixes: Vec<SouvenirAffix>,
    // Heroes que lo tienen como Recuerdo propio
    pub hero_ids: Vec<String>,
    // Heroes que lo tienen en su pool compartido
    pub flex_hero_ids: Vec<String>,
    // Textura declarada por Valve (solo la usa el extractor para hallar el icono)
    #[serde(skip)]
    pub texture_name: Option<String>,
    #[serde(skip)]
    pub search_key: String,
}

// Afijo: mejora que sube valores concretos del Recuerdo segun su nivel
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SouvenirAffix {
    pub id: String,
    pub stats: Vec<AffixStat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AffixStat {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub label_en: String,
    // Un valor por nivel del afijo, ya formateado (ej. ["0", "0", "+2", "+3"])
    pub levels: Vec<String>,
}

impl SouvenirEntry {
    pub fn name(&self) -> &str {
        localized(&self.display_name, &self.display_name_en)
    }

    pub fn alternate_name(&self) -> &str {
        if is_english() { &self.display_name } else { &self.display_name_en }
    }

    pub fn description(&self) -> &str {
        localized(&self.description, &self.description_en)
    }

    pub fn bonuses(&self) -> &[ItemBonus] {
        localized_list(&self.bonuses, &self.bonuses_en)
    }
}

impl AffixStat {
    pub fn label(&self) -> &str {
        localized(&self.label, &self.label_en)
    }
}
