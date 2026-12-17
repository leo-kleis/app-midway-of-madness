use std::collections::{BTreeSet, HashMap};

use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2, collapsing_header::CollapsingState};

use crate::models::{HeroPool, ItemCategory, ItemEntry, MidwayDataset};
use crate::i18n::tr;
use crate::trf;
use crate::tree::{CraftProgress, is_item_buildable_for_hero, item_matches_query, normalize_query};
use crate::ui::ItemListLayout;
use crate::ui::icons::{IconCache, IconFrame, paint_framed_icon};
use crate::ui::theme::{self, RADIUS, color, size, space};
use crate::ui::widgets::{decorate_interactive, paint_progress_bar, paint_truncated};

const GRID_ICON: Vec2 = Vec2::new(64.0, 47.0);
const GRID_ICON_COMPACT: Vec2 = Vec2::new(52.0, 38.0);
const GRID_FOOTER_H: f32 = 18.0;
const LIST_ICON: Vec2 = Vec2::new(40.0, 29.0);
const LIST_ROW_H: f32 = 40.0;
const PROGRESS_BAR_H: f32 = 3.0;
const SWATCH_SIZE: f32 = 8.0;
const MARK_BORDER_W: f32 = 2.0;
// Palabra de la marca azul durante la partida: el item es parte de la build y falta. Igual en
// los dos idiomas, y distinta de "comprar" para no confundirla con una compra hecha
pub const BUILD_MARK_WORD: &str = "Builder";
const TOOLTIP_BONUS_LIMIT: usize = 4;

pub struct ItemListContext<'a> {
    pub id_prefix: &'a str,
    pub dataset: &'a MidwayDataset,
    pub icons: &'a mut IconCache,
    pub active_hero: Option<&'a HeroPool>,
    pub hero_reachable: &'a BTreeSet<String>,
    pub progress: &'a HashMap<String, CraftProgress>,
    pub inventory_order: &'a [String],
    // Componentes que quedaron dentro de un item armado que tienes: se marcan como usados
    pub used_items: &'a BTreeSet<String>,
    // Items de la build que faltan, en su orden: van en una seccion propia arriba
    pub build_pending: &'a [String],
    // Items que llevan la marca azul, y la palabra que la acompana
    pub marked: &'a BTreeSet<String>,
    pub mark: ItemMark,
    // Items que el evento ofrece a algun heroe: las secciones del catalogo no listan otros
    pub available: &'a BTreeSet<String>,
    // El selector de la build no lista lo que el heroe no puede armar
    pub hide_unbuildable: bool,
    pub selected_item_id: Option<&'a str>,
    pub search_query: &'a str,
    pub layout: ItemListLayout,
    pub compact: bool,
}

// Marca azul sobre un item: el color nunca va solo, lo acompana una palabra
#[derive(Clone, Copy)]
pub struct ItemMark {
    pub label: &'static str,
    // Explicacion para el tooltip
    pub hint: &'static str,
}

impl ItemMark {
    // Para las listas que no marcan nada
    pub const NONE: Self = Self { label: "", hint: "" };
}

struct Row<'a> {
    item: &'a ItemEntry,
    progress: CraftProgress,
    buildable: bool,
    used: bool,
    mark: Option<ItemMark>,
}

impl Row<'_> {
    // La marca solo aplica a lo que falta: lo comprado ya va en verde
    fn pending_mark(&self) -> Option<ItemMark> {
        self.mark.filter(|_| self.buildable && self.bought_label().is_none())
    }

    // Palabra que acompana al verde: en el inventario, o ya gastado en un item armado
    fn bought_label(&self) -> Option<&'static str> {
        if self.progress.already_owned {
            Some(tr("Tienes", "Owned"))
        } else if self.used {
            Some(tr("Usado", "Used"))
        } else {
            None
        }
    }
}

struct Section<'a> {
    key: &'static str,
    title: &'static str,
    swatch: egui::Color32,
    items: Vec<&'a ItemEntry>,
    // Respeta el orden recibido en vez de ordenar por oro y separar los no armables
    keep_order: bool,
}

pub fn render_unified_item_list(
    ui: &mut egui::Ui,
    ctx: &mut ItemListContext<'_>,
) -> Option<String> {
    let mut clicked_item: Option<String> = None;
    let query = normalize_query(ctx.search_query);
    let sections = build_sections(ctx, &query);

    egui::ScrollArea::vertical()
        .id_salt((ctx.id_prefix, "unified_item_list_scroll"))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut any_visible = false;
            for section in sections {
                if section.items.is_empty() {
                    continue;
                }
                any_visible = true;
                render_section(ui, ctx, section, &mut clicked_item);
                ui.add_space(space::S3);
            }
            if !any_visible {
                ui.add_space(space::S4);
                ui.label(theme::body(tr("Ningún item coincide con la búsqueda.", "No item matches the search.")));
                ui.label(theme::caption(tr("Prueba con el nombre en español o en inglés.", "Try the name in English or Spanish.")));
            }
        });

    clicked_item
}

fn build_sections<'a>(ctx: &ItemListContext<'a>, query: &str) -> Vec<Section<'a>> {
    let mut inventory = Vec::new();
    let mut seen = BTreeSet::new();
    for id in ctx.inventory_order {
        if seen.insert(id.as_str())
            && let Some(item) = ctx.dataset.items.get(id)
            && item_matches_query(item, query)
        {
            inventory.push(item);
        }
    }
    // Despues de lo que tienes, lo que compraste y quedo dentro de un item armado
    for id in ctx.used_items {
        if seen.insert(id.as_str())
            && let Some(item) = ctx.dataset.items.get(id)
            && !item.is_recipe()
            && item_matches_query(item, query)
        {
            inventory.push(item);
        }
    }

    let mut antiques = Vec::new();
    let mut market = Vec::new();
    let mut simple = Vec::new();
    let mut components = Vec::new();
    for item in ctx.dataset.items.values() {
        // Las recetas y los niveles 2+ de una mejora (Dagon 2 a 5) solo aparecen en el arbol
        if item.is_recipe() || item.is_upgrade_level() || !item_matches_query(item, query) {
            continue;
        }
        if !ctx.available.contains(&item.id) {
            continue;
        }
        match item.category {
            ItemCategory::Antique => antiques.push(item),
            ItemCategory::PoolItem => market.push(item),
            ItemCategory::SimpleItem | ItemCategory::Component | ItemCategory::Relic => {
                if item.recipes.is_empty() {
                    components.push(item);
                } else {
                    simple.push(item);
                }
            }
        }
    }

    let build: Vec<&ItemEntry> = ctx
        .build_pending
        .iter()
        .filter_map(|id| ctx.dataset.items.get(id))
        .filter(|item| item_matches_query(item, query))
        .collect();

    let section = |key, title, swatch, items| Section { key, title, swatch, items, keep_order: false };
    vec![
        Section { key: "build", title: tr("Tu build", "Your build"), swatch: color::INFO, items: build, keep_order: true },
        section("inventory", tr("En tu inventario", "In your inventory"), color::SUCCESS, inventory),
        section("antiques", "Antiques", color::CHART_2, antiques),
        section("market", tr("T3 Mercado", "T3 Market"), color::CHART_1, market),
        section("simple", tr("T2 Items simples", "T2 Simple items"), color::CHART_3, simple),
        section("components", tr("T1 Componentes", "T1 Components"), color::MUTED_FOREGROUND, components),
    ]
}

fn render_section(
    ui: &mut egui::Ui,
    ctx: &mut ItemListContext<'_>,
    section: Section<'_>,
    clicked_out: &mut Option<String>,
) {
    let keep_order = section.keep_order;
    let (mut accessible, mut blocked): (Vec<Row>, Vec<Row>) = section
        .items
        .into_iter()
        .map(|item| Row {
            item,
            progress: ctx.progress.get(&item.id).cloned().unwrap_or_default(),
            buildable: ctx
                .active_hero
                .is_none_or(|hero| is_item_buildable_for_hero(item, hero, ctx.hero_reachable)),
            used: ctx.used_items.contains(&item.id),
            mark: ctx.marked.contains(&item.id).then_some(ctx.mark),
        })
        .partition(|row| row.buildable || keep_order);

    if ctx.hide_unbuildable {
        blocked.clear();
        if accessible.is_empty() {
            return;
        }
    }
    if !keep_order {
        // Oro de mayor a menor, nombre para desempatar
        let by_price = |a: &Row, b: &Row| {
            b.item
                .computed_total_cost
                .cmp(&a.item.computed_total_cost)
                .then_with(|| a.item.name().cmp(b.item.name()))
        };
        accessible.sort_by(by_price);
        blocked.sort_by(by_price);
    }

    let total = accessible.len() + blocked.len();
    let count = if ctx.active_hero.is_some() && !blocked.is_empty() {
        trf!("{} de {} armables", "{} of {} buildable", accessible.len(), total)
    } else {
        total.to_string()
    };

    let id = ui.make_persistent_id((ctx.id_prefix, "section", section.key));
    CollapsingState::load_with_default_open(ui.ctx(), id, true)
        .show_header(ui, |ui| {
            let (swatch_rect, _) = ui.allocate_exact_size(Vec2::splat(SWATCH_SIZE), Sense::hover());
            ui.painter().rect_filled(swatch_rect, 1.0, section.swatch);
            ui.label(theme::strong(section.title, size::BODY_SM));
            ui.label(theme::caption(count));
        })
        .body(|ui| {
            ui.add_space(space::S1);
            render_rows(ui, ctx, &accessible, clicked_out);

            if !blocked.is_empty() {
                ui.add_space(space::S2);
                let hero_name = ctx.active_hero.map_or(tr("este héroe", "this hero"), |h| h.name());
                ui.horizontal(|ui| {
                    ui.label(theme::label(tr("No armables", "Not buildable")).color(color::DESTRUCTIVE));
                    ui.label(theme::caption(trf!("con {} ({})", "with {} ({})", hero_name, blocked.len())));
                });
                ui.add_space(space::S1);
                render_rows(ui, ctx, &blocked, clicked_out);
            }
        });
}

fn render_rows(
    ui: &mut egui::Ui,
    ctx: &mut ItemListContext<'_>,
    rows: &[Row<'_>],
    clicked_out: &mut Option<String>,
) {
    match ctx.layout {
        ItemListLayout::Grid => render_grid(ui, ctx, rows, clicked_out),
        ItemListLayout::List => {
            for row in rows {
                if render_list_row(ui, ctx, row) {
                    *clicked_out = Some(row.item.id.clone());
                }
            }
        }
    }
}

fn cell_background(ui: &egui::Ui, rect: Rect, hovered: bool, selected: bool) {
    let painter = ui.painter();
    if selected || hovered {
        painter.rect_filled(rect, RADIUS, color::ACCENT);
    }
    if selected {
        painter.rect_stroke(
            rect,
            RADIUS,
            Stroke::new(1.5, color::PRIMARY),
            egui::StrokeKind::Inside,
        );
    }
}

fn icon_frame_for(row: &Row<'_>) -> IconFrame {
    if !row.buildable {
        IconFrame::new(color::BORDER).dimmed(true)
    } else if row.bought_label().is_some() {
        IconFrame::new(color::SUCCESS).width(2.0)
    } else if row.pending_mark().is_some() {
        IconFrame::new(color::INFO).width(MARK_BORDER_W)
    } else {
        IconFrame::new(theme::item_tier_color(row.item))
    }
}

fn render_grid(
    ui: &mut egui::Ui,
    ctx: &mut ItemListContext<'_>,
    rows: &[Row<'_>],
    clicked_out: &mut Option<String>,
) {
    let icon_size = if ctx.compact { GRID_ICON_COMPACT } else { GRID_ICON };
    let cell = Vec2::new(icon_size.x + space::S2, icon_size.y + GRID_FOOTER_H + space::S1_5);
    let gap = space::S1;
    let cols = (((ui.available_width() + gap) / (cell.x + gap)).floor() as usize).max(1);
    let egui_ctx = ui.ctx().clone();

    for chunk in rows.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for row in chunk {
                let item = row.item;
                let (cell_rect, resp) = ui.allocate_exact_size(cell, Sense::click());
                let selected = ctx.selected_item_id == Some(item.id.as_str());
                cell_background(ui, cell_rect, resp.hovered(), selected);
                decorate_interactive(ui, cell_rect, &resp);

                let icon_rect = Rect::from_min_size(
                    Pos2::new(cell_rect.center().x - icon_size.x * 0.5, cell_rect.top() + space::S1),
                    icon_size,
                );
                let tex = ctx.icons.get(&egui_ctx, item.icon_path.as_deref());
                paint_framed_icon(ui.painter(), icon_rect, tex, item.name(), &icon_frame_for(row));

                let progress = &row.progress;
                if row.buildable && row.bought_label().is_none() && progress.owned_components > 0 {
                    let bar = Rect::from_min_max(
                        Pos2::new(icon_rect.left() + 2.0, icon_rect.bottom() - PROGRESS_BAR_H - 2.0),
                        Pos2::new(icon_rect.right() - 2.0, icon_rect.bottom() - 2.0),
                    );
                    let ratio = progress.owned_components as f32 / progress.total_components.max(1) as f32;
                    paint_progress_bar(ui.painter(), bar, ratio, color::SUCCESS);
                }

                let footer_center = Pos2::new(cell_rect.center().x, icon_rect.bottom() + GRID_FOOTER_H * 0.5 + 1.0);
                paint_cell_footer(ui, row, footer_center, cell.x);

                if resp.clicked() {
                    *clicked_out = Some(item.id.clone());
                }
                resp.on_hover_ui(|ui| item_tooltip(ui, row));
            }
        });
        ui.add_space(gap);
    }
}

fn paint_cell_footer(ui: &egui::Ui, row: &Row<'_>, center: Pos2, max_width: f32) {
    let painter = ui.painter();
    let progress = &row.progress;
    let (text, font, text_color) = if !row.buildable {
        (
            theme::format_gold(row.item.computed_total_cost),
            theme::mono_font(size::CAPTION),
            color::MUTED_FOREGROUND,
        )
    } else if let Some(label) = row.bought_label() {
        (label.to_owned(), theme::semibold_font(size::CAPTION), color::SUCCESS)
    } else if let Some(mark) = row.pending_mark() {
        (mark.label.to_owned(), theme::semibold_font(size::CAPTION), color::INFO)
    } else if progress.owned_components > 0 {
        (
            format!("{}/{}", progress.owned_components, progress.total_components),
            theme::mono_font(size::CAPTION),
            color::SUCCESS,
        )
    } else {
        (
            theme::format_gold(row.item.computed_total_cost),
            theme::mono_font(size::CAPTION),
            color::FOREGROUND,
        )
    };
    paint_truncated(painter, center, Align2::CENTER_CENTER, &text, font, text_color, max_width);
}

fn render_list_row(
    ui: &mut egui::Ui,
    ctx: &mut ItemListContext<'_>,
    row: &Row<'_>,
) -> bool {
    let item = row.item;
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, LIST_ROW_H), Sense::click());
    let selected = ctx.selected_item_id == Some(item.id.as_str());
    cell_background(ui, rect, resp.hovered(), selected);
    decorate_interactive(ui, rect, &resp);

    let egui_ctx = ui.ctx().clone();
    let icon_rect = Rect::from_min_size(
        Pos2::new(rect.left() + space::S1_5, rect.center().y - LIST_ICON.y * 0.5),
        LIST_ICON,
    );
    let tex = ctx.icons.get(&egui_ctx, item.icon_path.as_deref());
    paint_framed_icon(ui.painter(), icon_rect, tex, item.name(), &icon_frame_for(row));

    // Columna derecha: costo en cifras de ancho fijo, alineado a la derecha
    let right_x = rect.right() - space::S2;
    let progress = &row.progress;
    let (state_text, state_color) = if !row.buildable {
        (tr("No armable", "Not buildable").to_owned(), color::DESTRUCTIVE)
    } else if let Some(label) = row.bought_label() {
        (label.to_owned(), color::SUCCESS)
    } else if let Some(mark) = row.pending_mark() {
        let detail = if progress.owned_components > 0 {
            trf!("{}/{} componentes, faltan {}", "{}/{} components, {} left", progress.owned_components, progress.total_components, theme::format_gold(progress.remaining_gold))
        } else {
            theme::item_tier_label(item).to_owned()
        };
        (format!("{} · {detail}", mark.label), color::INFO)
    } else if progress.owned_components > 0 {
        (
            trf!("{}/{} componentes, faltan {}", "{}/{} components, {} left", progress.owned_components, progress.total_components, theme::format_gold(progress.remaining_gold)),
            color::SUCCESS,
        )
    } else {
        (theme::item_tier_label(item).to_owned(), color::MUTED_FOREGROUND)
    };

    let painter = ui.painter();
    let cost_galley = painter.layout_no_wrap(
        theme::format_gold(item.computed_total_cost),
        theme::mono_font(size::BODY_SM),
        if row.buildable { color::FOREGROUND } else { color::MUTED_FOREGROUND },
    );
    let cost_pos = Pos2::new(right_x - cost_galley.size().x, rect.center().y - cost_galley.size().y * 0.5);
    let cost_left = cost_pos.x;
    painter.galley(cost_pos, cost_galley, color::FOREGROUND);

    let text_x = icon_rect.right() + space::S2;
    let text_w = (cost_left - text_x - space::S3).max(space::S6);
    paint_truncated(
        painter,
        Pos2::new(text_x, rect.center().y - 1.0),
        Align2::LEFT_BOTTOM,
        item.name(),
        theme::semibold_font(size::BODY_SM),
        color::FOREGROUND,
        text_w,
    );
    paint_truncated(
        painter,
        Pos2::new(text_x, rect.center().y + 1.0),
        Align2::LEFT_TOP,
        &state_text,
        theme::regular_font(size::CAPTION),
        state_color,
        text_w,
    );

    let clicked = resp.clicked();
    resp.on_hover_ui(|ui| item_tooltip(ui, row));
    clicked
}

fn item_tooltip(ui: &mut egui::Ui, row: &Row<'_>) {
    let item = row.item;
    ui.label(theme::strong(item.name(), size::BODY));
    ui.label(theme::caption(theme::item_tier_label(item)).color(theme::item_tier_color(item)));
    ui.horizontal(|ui| theme::coin_label(ui, item.computed_total_cost, size::BODY_SM, color::FOREGROUND));
    if let Some(mark) = row.pending_mark() {
        ui.label(theme::body_sm(mark.hint).color(color::INFO));
    }
    if !row.buildable {
        ui.label(theme::body_sm(tr("No armable con el héroe actual", "Not buildable with the current hero")).color(color::DESTRUCTIVE));
    } else if row.used && !row.progress.already_owned {
        ui.label(
            theme::body_sm(tr("Lo compraste y quedó dentro de un item que tienes", "You bought it and it is inside an item you own"))
                .color(color::SUCCESS),
        );
    } else if row.progress.owned_components > 0 && !row.progress.already_owned {
        ui.label(
            theme::body_sm(trf!(
                "Llevas {} de {} componentes y faltan {} de oro",
                "You have {} of {} components and need {} more gold",
                row.progress.owned_components,
                row.progress.total_components,
                theme::format_gold(row.progress.remaining_gold)
            ))
            .color(color::SUCCESS),
        );
    }
    for bonus in item.bonuses().iter().take(TOOLTIP_BONUS_LIMIT) {
        ui.label(theme::body_sm(format!("{} {}", bonus.value, bonus.label)).color(color::MUTED_FOREGROUND));
    }
}
