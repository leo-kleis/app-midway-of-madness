use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use crate::models::{HeroPool, ItemCategory, ItemEntry, MidwayDataset, RecipeRoute};
use crate::i18n::tr;
use crate::trf;

pub type OwnedItems = BTreeMap<String, usize>;

// Devuelve el conjunto de IDs de items que pertenecen al pool del heroe o son componentes de su pool
pub fn hero_reachable_items(dataset: &MidwayDataset, hero_id: &str) -> BTreeSet<String> {
    let mut reachable = BTreeSet::new();
    let Some(hero) = dataset.heroes.get(hero_id) else {
        return reachable;
    };

    let mut queue = VecDeque::new();
    for id in hero.antiques.iter().chain(hero.items.iter()) {
        if reachable.insert(id.clone()) {
            queue.push_back(id.clone());
        }
    }

    while let Some(current) = queue.pop_front() {
        if let Some(item) = dataset.items.get(&current) {
            for route in &item.recipes {
                for comp in &route.components {
                    if reachable.insert(comp.clone()) {
                        queue.push_back(comp.clone());
                    }
                }
            }
        }
    }

    reachable
}

// Determina si un item puede armarse/salir con el heroe seleccionado
pub fn is_item_buildable_for_hero(
    item: &ItemEntry,
    hero: &HeroPool,
    hero_reachable: &BTreeSet<String>,
) -> bool {
    match item.category {
        ItemCategory::Antique => hero.antiques.iter().any(|id| id == &item.id),
        // hero_reachable ya incluye el pool del heroe y todos sus componentes
        ItemCategory::PoolItem => hero_reachable.contains(&item.id),
        ItemCategory::SimpleItem | ItemCategory::Component | ItemCategory::Relic => {
            // Los items exclusivos de evento (item_dc_* o marcados IsAntique) dependen del pool del heroe
            if item.is_antique_flag || item.id.starts_with("item_dc_") {
                hero_reachable.contains(&item.id)
            } else {
                true
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attribute {
    Strength,
    Agility,
    Intelligence,
}

impl Attribute {
    pub fn label(self) -> &'static str {
        match self {
            Attribute::Strength => tr("Fuerza", "Strength"),
            Attribute::Agility => tr("Agilidad", "Agility"),
            Attribute::Intelligence => tr("Inteligencia", "Intelligence"),
        }
    }
}

const ATTRIBUTE_KEYS: [(&str, Attribute); 3] = [
    ("bonus_strength", Attribute::Strength),
    ("bonus_agility", Attribute::Agility),
    ("bonus_intellect", Attribute::Intelligence),
];

// Atributo dominante de una ruta: el que mas suman sus componentes directos.
// Ej.: Apice con Saqueador (+25 fuerza) es la ruta de Fuerza; Avambrazo con dos
// Brazaletes (+5 fuerza, +2 agi, +2 int c/u) tambien.
pub fn route_attribute(dataset: &MidwayDataset, route: &RecipeRoute) -> Option<Attribute> {
    let mut totals = [0.0_f32; 3];
    for item in route.components.iter().filter_map(|c| dataset.items.get(c)) {
        for (slot, (key, _)) in ATTRIBUTE_KEYS.iter().enumerate() {
            if let Some(value) = item.raw_values.get(*key).and_then(|v| v.trim().parse::<f32>().ok()) {
                totals[slot] += value;
            }
        }
    }
    let max = totals.iter().copied().fold(0.0_f32, f32::max);
    let leaders: Vec<usize> = (0..totals.len()).filter(|&i| max > 0.0 && totals[i] == max).collect();
    match leaders.as_slice() {
        [single] => Some(ATTRIBUTE_KEYS[*single].1),
        _ => None,
    }
}

// Nombre de cada ruta: su atributo si todas difieren en atributo; si no, los
// componentes que la distinguen de las demas (ej. "Kaya y Sange + Yasha")
pub fn route_labels(dataset: &MidwayDataset, item: &ItemEntry) -> Vec<String> {
    let attributes: Vec<Option<Attribute>> =
        item.recipes.iter().map(|r| route_attribute(dataset, r)).collect();
    let all_distinct = attributes.iter().all(Option::is_some)
        && attributes
            .iter()
            .enumerate()
            .all(|(i, a)| attributes.iter().skip(i + 1).all(|b| b != a));
    if all_distinct {
        return attributes.iter().flatten().map(|a| a.label().to_owned()).collect();
    }

    item.recipes
        .iter()
        .enumerate()
        .map(|(idx, route)| {
            let distinct: Vec<&str> = route
                .components
                .iter()
                .filter(|c| !item.recipes.iter().all(|other| other.components.contains(c)))
                .filter_map(|c| dataset.items.get(c).map(|i| i.name()))
                .collect();
            if distinct.is_empty() {
                trf!("Ruta {}", "Route {}", idx + 1)
            } else {
                distinct.join(" + ")
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct CraftTreeNode {
    pub item_id: String,
    // Icono de la ruta elegida si tiene uno propio; None usa el icono del item
    pub icon_path: Option<String>,
    pub display_name: String,
    pub cost: u32,
    pub owned_in_inventory: bool,
    pub scroll_cost: u32,
    pub children: Vec<CraftTreeNode>,
}

#[derive(Debug, Clone, Default)]
pub struct CraftProgress {
    pub already_owned: bool,
    pub best_route_index: usize,
    pub owned_components: usize,
    pub total_components: usize,
    pub remaining_gold: u32,
}

pub fn find_hero_by_internal_name<'a>(
    dataset: &'a MidwayDataset,
    internal_name: &str,
) -> Option<&'a HeroPool> {
    let normalized = internal_name.trim_end_matches("_dc");
    dataset
        .heroes
        .values()
        .find(|h| h.internal_name == internal_name || h.internal_name == normalized)
}

// La query debe venir ya normalizada con `normalize_query`
pub fn item_matches_query(item: &ItemEntry, normalized_query: &str) -> bool {
    normalized_query.is_empty() || item.search_key.contains(normalized_query)
}

pub fn hero_matches_query(hero: &HeroPool, normalized_query: &str) -> bool {
    normalized_query.is_empty() || hero.search_key.contains(normalized_query)
}

pub fn normalize_query(query: &str) -> String {
    crate::models::fold_for_search(query.trim())
}

// Progreso de crafteo de todos los items; se recalcula solo cuando cambia el inventario
pub fn evaluate_all_progress(
    dataset: &MidwayDataset,
    owned_items: &OwnedItems,
) -> HashMap<String, CraftProgress> {
    dataset
        .items
        .keys()
        .map(|id| (id.clone(), evaluate_progress(dataset, id, owned_items)))
        .collect()
}

pub fn evaluate_progress(
    dataset: &MidwayDataset,
    item_id: &str,
    owned_items: &OwnedItems,
) -> CraftProgress {
    let already_owned = owned_items.get(item_id).copied().unwrap_or(0) > 0;
    let Some(item) = dataset.items.get(item_id) else {
        return CraftProgress {
            already_owned,
            ..CraftProgress::default()
        };
    };

    if already_owned {
        return CraftProgress {
            already_owned: true,
            owned_components: 1,
            total_components: 1,
            ..CraftProgress::default()
        };
    }

    if item.recipes.is_empty() {
        return CraftProgress {
            total_components: 1,
            remaining_gold: item.computed_total_cost,
            ..CraftProgress::default()
        };
    }

    let mut best: Option<CraftProgress> = None;
    for (idx, route) in item.recipes.iter().enumerate() {
        let eval = evaluate_route(dataset, route, idx, owned_items);
        // Menos oro restante primero; a igual oro, mas componentes ya en mano
        let is_better = best.as_ref().is_none_or(|prev| {
            (eval.remaining_gold, prev.owned_components)
                < (prev.remaining_gold, eval.owned_components)
        });
        if is_better {
            best = Some(eval);
        }
    }

    best.unwrap_or(CraftProgress {
        remaining_gold: item.computed_total_cost,
        ..CraftProgress::default()
    })
}

pub fn evaluate_route(
    dataset: &MidwayDataset,
    route: &RecipeRoute,
    route_index: usize,
    owned_items: &OwnedItems,
) -> CraftProgress {
    let mut pool = owned_items.clone();
    let owned = consume_direct_components(&mut pool, route);
    let owned_components = owned.iter().filter(|&&o| o).count();
    let mut visiting = BTreeSet::new();
    let remaining_gold = missing_route_cost(dataset, route, &owned, &mut pool, &mut visiting);

    CraftProgress {
        already_owned: false,
        best_route_index: route_index,
        owned_components,
        total_components: route.components.len(),
        remaining_gold,
    }
}

fn remaining_cost_recursive(
    dataset: &MidwayDataset,
    item_id: &str,
    pool: &mut OwnedItems,
    visiting: &mut BTreeSet<String>,
) -> u32 {
    if consume_owned(pool, item_id) {
        return 0;
    }
    let Some(item) = dataset.items.get(item_id) else {
        return 0;
    };
    if item.recipes.is_empty() || !visiting.insert(item_id.to_string()) {
        return item.computed_total_cost;
    }

    let (best_cost, best_pool) = cheapest_route(dataset, item, pool, visiting)
        .map_or_else(|| (item.computed_total_cost, pool.clone()), |r| (r.cost, r.pool));

    visiting.remove(item_id);
    *pool = best_pool;
    best_cost
}

struct RouteChoice {
    index: usize,
    cost: u32,
    pool: OwnedItems,
}

// Elige la ruta mas barata considerando lo que ya tienes; la usan el costo y el arbol dibujado
fn cheapest_route(
    dataset: &MidwayDataset,
    item: &ItemEntry,
    pool: &OwnedItems,
    visiting: &mut BTreeSet<String>,
) -> Option<RouteChoice> {
    let mut best: Option<RouteChoice> = None;
    for (index, route) in item.recipes.iter().enumerate() {
        let mut branch_pool = pool.clone();
        let owned = consume_direct_components(&mut branch_pool, route);
        let cost = missing_route_cost(dataset, route, &owned, &mut branch_pool, visiting);
        if best.as_ref().is_none_or(|b| cost < b.cost) {
            best = Some(RouteChoice {
                index,
                cost,
                pool: branch_pool,
            });
        }
    }
    best
}

pub fn build_craft_tree(
    dataset: &MidwayDataset,
    item_id: &str,
    route_index: usize,
    owned_items: &OwnedItems,
) -> CraftTreeNode {
    let mut pool = owned_items.clone();
    let mut visiting = BTreeSet::new();
    // El atributo de la ruta elegida se hereda: Apice de Inteligencia arma su Avambrazo
    // con Talismanes, no con Brazaletes
    let preferred = dataset
        .items
        .get(item_id)
        .and_then(|item| item.recipes.get(route_index))
        .and_then(|route| route_attribute(dataset, route));
    let mut ctx = TreeBuild {
        dataset,
        preferred,
        pool: &mut pool,
        visiting: &mut visiting,
    };
    build_tree_inner(&mut ctx, item_id, Some(route_index))
}

struct TreeBuild<'a> {
    dataset: &'a MidwayDataset,
    preferred: Option<Attribute>,
    pool: &'a mut OwnedItems,
    visiting: &'a mut BTreeSet<String>,
}

fn build_tree_inner(ctx: &mut TreeBuild<'_>, item_id: &str, forced_route: Option<usize>) -> CraftTreeNode {
    let dataset = ctx.dataset;
    let pool = &mut *ctx.pool;
    let owned_now = consume_owned(pool, item_id);
    let Some(item) = dataset.items.get(item_id) else {
        return CraftTreeNode {
            item_id: item_id.to_string(),
            icon_path: None,
            display_name: item_id.to_string(),
            cost: 0,
            owned_in_inventory: owned_now,
            scroll_cost: 0,
            children: Vec::new(),
        };
    };

    if owned_now || item.recipes.is_empty() || !ctx.visiting.insert(item_id.to_string()) {
        return CraftTreeNode {
            item_id: item.id.clone(),
            icon_path: None,
            display_name: item.name().to_owned(),
            cost: item.computed_total_cost,
            owned_in_inventory: owned_now,
            scroll_cost: 0,
            children: Vec::new(),
        };
    }

    // La raiz respeta la ruta elegida; los subnodos siguen su atributo y, si no lo
    // tienen, la ruta mas barata (la misma que se cobra en el costo restante)
    let preferred_idx = ctx.preferred.and_then(|attribute| {
        item.recipes
            .iter()
            .position(|r| route_attribute(dataset, r) == Some(attribute))
    });
    let chosen_idx = match forced_route.filter(|&i| i < item.recipes.len()).or(preferred_idx) {
        Some(idx) => idx,
        None => cheapest_route(dataset, item, ctx.pool, ctx.visiting).map_or(0, |r| r.index),
    };
    let route = &item.recipes[chosen_idx];

    let owned = consume_direct_components(ctx.pool, route);
    let children = route
        .components
        .iter()
        .zip(owned)
        .map(|(comp, owned)| {
            if owned {
                owned_leaf(dataset, comp)
            } else {
                build_tree_inner(ctx, comp, None)
            }
        })
        .collect();

    ctx.visiting.remove(item_id);

    CraftTreeNode {
        item_id: item.id.clone(),
        icon_path: route.icon_path.clone(),
        display_name: item.name().to_owned(),
        cost: route.total_cost,
        owned_in_inventory: false,
        scroll_cost: route.scroll_cost,
        children,
    }
}

fn owned_leaf(dataset: &MidwayDataset, item_id: &str) -> CraftTreeNode {
    let item = dataset.items.get(item_id);
    CraftTreeNode {
        item_id: item_id.to_string(),
        icon_path: None,
        display_name: item.map_or_else(|| item_id.to_string(), |i| i.name().to_owned()),
        cost: item.map_or(0, |i| i.computed_total_cost),
        owned_in_inventory: true,
        scroll_cost: 0,
        children: Vec::new(),
    }
}

// Primera pasada: consume los componentes directos que ya tienes, antes de que la
// recursion de un hermano faltante los gaste como subcomponentes
fn consume_direct_components(pool: &mut OwnedItems, route: &RecipeRoute) -> Vec<bool> {
    route
        .components
        .iter()
        .map(|comp| consume_owned(pool, comp))
        .collect()
}

fn missing_route_cost(
    dataset: &MidwayDataset,
    route: &RecipeRoute,
    owned: &[bool],
    pool: &mut OwnedItems,
    visiting: &mut BTreeSet<String>,
) -> u32 {
    route
        .components
        .iter()
        .zip(owned)
        .filter(|(_, owned)| !**owned)
        .fold(route.scroll_cost, |acc, (comp, _)| {
            acc.saturating_add(remaining_cost_recursive(dataset, comp, pool, visiting))
        })
}

fn consume_owned(pool: &mut OwnedItems, item_id: &str) -> bool {
    if let Some(count) = pool.get_mut(item_id)
        && *count > 0
    {
        *count -= 1;
        return true;
    }
    false
}
