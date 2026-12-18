use std::collections::{BTreeSet, HashMap};

use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2};

use crate::models::{HeroPool, ItemEntry, MidwayDataset};
use crate::i18n::tr;
use crate::trf;
use crate::tree::{
    CraftProgress, OwnedItems, OwnedView, build_craft_tree, is_item_buildable_for_hero, route_labels,
};
use crate::ui::craft_tree::{TreeRenderOptions, render_compact_craft_tree};
use crate::ui::icons::{IconCache, IconFrame, draw_icon_widget, paint_framed_icon};
use crate::ui::theme::{self, RADIUS, color, size, space};
use crate::ui::widgets::{
    TabStyle, decorate_interactive, gold_meter, paint_truncated, secondary_button, section_card, status_tag, tabs,
    tier_chip,
};

const HEADER_ICON: Vec2 = Vec2::new(72.0, 53.0);
const HEADER_ICON_COMPACT: Vec2 = Vec2::new(56.0, 41.0);
const CHIP_ICON: Vec2 = Vec2::new(28.0, 20.0);
const HERO_CHIP_ICON: Vec2 = Vec2::new(36.0, 20.0);
const CHIP_H: f32 = 32.0;
const CHIP_MIN_W: f32 = 168.0;
const HERO_CHIP_MIN_W: f32 = 144.0;
const CHIP_GAP: f32 = 6.0;
const HEADER_COST_SIZE: f32 = 20.0;
const ABILITY_PREFIXES: [&str; 6] = ["Pasiva:", "Activa:", "Alternar:", "Passive:", "Active:", "Toggle:"];

#[derive(Debug, Default)]
pub struct DetailNavigation {
    pub clicked_item_id: Option<String>,
    pub clicked_hero_id: Option<String>,
    pub toggle_pin_item: Option<(String, usize)>,
    // Agregar o quitar el item (con su ruta) de la build del heroe elegido
    pub toggle_build_item: Option<(String, usize)>,
}

pub struct DetailContext<'a> {
    pub dataset: &'a MidwayDataset,
    pub icons: &'a mut IconCache,
    pub item_id: &'a str,
    pub route_index: &'a mut usize,
    pub owned_items: &'a OwnedItems,
    pub progress: &'a HashMap<String, CraftProgress>,
    pub current_gold: Option<u32>,
    pub active_hero: Option<&'a HeroPool>,
    pub hero_reachable: &'a BTreeSet<String>,
    pub is_pinned: bool,
    // El item esta en la build del heroe elegido; None oculta el boton (sin heroe, o en el overlay)
    pub in_build: Option<bool>,
    // Lo que falta de la build en partida: sus nodos del arbol llevan la marca azul
    pub to_buy: Option<&'a BTreeSet<String>>,
    // Items que el evento ofrece a algun heroe: "Se usa para armar" no lista otros
    pub available: &'a BTreeSet<String>,
    pub compact: bool,
    // Oro y "En inventario" del encabezado: solo en el overlay; la ventana principal es la vista general
    // del catalogo. En el arbol, el overlay pliega lo que ya tienes y la ventana principal lo
    // muestra con todos sus componentes
    pub show_match_info: bool,
}

impl DetailContext<'_> {
    fn buildable(&self, item: &ItemEntry) -> bool {
        self.active_hero
            .is_none_or(|hero| is_item_buildable_for_hero(item, hero, self.hero_reachable))
    }
}

pub fn render_item_detail(ui: &mut egui::Ui, mut ctx: DetailContext<'_>) -> DetailNavigation {
    let mut nav = DetailNavigation::default();

    let dataset = ctx.dataset;
    let Some(item) = dataset.items.get(ctx.item_id) else {
        render_empty(ui);
        return nav;
    };

    let buildable = ctx.buildable(item);
    let full_progress = ctx.progress.get(&item.id).cloned().unwrap_or_default();
    let progress = if ctx.show_match_info {
        full_progress
    } else {
        CraftProgress { best_route_index: full_progress.best_route_index, ..CraftProgress::default() }
    };
    let owned_view = if ctx.show_match_info { OwnedView::Collapsed } else { OwnedView::Expanded };
    if !item.recipes.is_empty() && *ctx.route_index >= item.recipes.len() {
        *ctx.route_index = progress.best_route_index;
    }

    render_header(ui, &mut ctx, item, buildable, &progress);
    ui.add_space(space::S3);
    render_actions(ui, &mut ctx, item, &mut nav);
    ui.add_space(space::S3);

    section_card(ui, tr("Árbol de crafteo", "Crafting tree"), |ui| {
        if item.recipes.is_empty() {
            ui.label(theme::caption(tr("Item base: se compra directo, sin componentes.", "Base item: bought directly, no components.")));
            ui.add_space(space::S1);
        }
        let tree = build_craft_tree(dataset, &item.id, *ctx.route_index, ctx.owned_items, owned_view);
        if let Some(clicked) = render_compact_craft_tree(
            ui,
            dataset,
            ctx.icons,
            &tree,
            &TreeRenderOptions {
                interactive: true,
                root_unbuildable: !buildable,
                to_buy: ctx.to_buy,
            },
        ) {
            nav.clicked_item_id = Some(clicked);
        }
    });

    if item.builds_into.iter().any(|id| ctx.available.contains(id)) {
        ui.add_space(space::S2);
        section_card(ui, tr("Se usa para armar", "Builds into"), |ui| {
            if let Some(clicked) = render_builds_into(ui, &mut ctx, item) {
                nav.clicked_item_id = Some(clicked);
            }
        });
    }

    if !item.bonuses().is_empty() {
        ui.add_space(space::S2);
        section_card(ui, tr("Bonificaciones", "Bonuses"), |ui| {
            egui::Grid::new(("bonus_grid", &item.id))
                .num_columns(2)
                .spacing([space::S3, space::S1])
                .show(ui, |ui| {
                    for bonus in item.bonuses() {
                        ui.label(theme::number(&bonus.value, size::BODY_SM));
                        ui.add(egui::Label::new(theme::body_sm(&bonus.label)).wrap());
                        ui.end_row();
                    }
                });
        });
    }

    if !item.description().is_empty() {
        ui.add_space(space::S2);
        section_card(ui, tr("Efectos", "Effects"), |ui| {
            for paragraph in item.description().lines().map(str::trim).filter(|l| !l.is_empty()) {
                render_ability_paragraph(ui, paragraph);
                ui.add_space(space::S1);
            }
        });
    }

    if !ctx.compact && !item.available_for_heroes.is_empty() {
        ui.add_space(space::S2);
        let title = trf!("En el pool de {} héroes", "In the pool of {} heroes", item.available_for_heroes.len());
        section_card(ui, &title, |ui| {
            let active_id = ctx.active_hero.map(|h| h.id.as_str());
            if let Some(hero) =
                hero_chip_grid(ui, dataset, ctx.icons, &item.available_for_heroes, active_id)
            {
                nav.clicked_hero_id = Some(hero);
            }
        });
    }

    nav
}

pub fn render_empty(ui: &mut egui::Ui) {
    ui.add_space(space::S6);
    ui.label(theme::h4(tr("Elige un item", "Pick an item")));
    ui.label(theme::caption(
        tr("Verás su árbol de crafteo, cuánto oro te falta y para qué sirve.", "You will see its crafting tree, how much gold you need and what it does."),
    ));
}

fn render_header(
    ui: &mut egui::Ui,
    ctx: &mut DetailContext<'_>,
    item: &ItemEntry,
    buildable: bool,
    progress: &CraftProgress,
) {
    let frame = if progress.already_owned {
        IconFrame::new(color::SUCCESS).width(2.0)
    } else if !buildable {
        IconFrame::new(color::BORDER).dimmed(true)
    } else {
        IconFrame::new(theme::item_tier_color(item)).width(1.5)
    };
    let icon_size = if ctx.compact { HEADER_ICON_COMPACT } else { HEADER_ICON };
    // Items como Avambrazo cambian de icono segun la ruta de atributo elegida
    let icon_path = item
        .recipes
        .get(*ctx.route_index)
        .and_then(|route| route.icon_path.as_deref())
        .or(item.icon_path.as_deref());

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::S3;
        draw_icon_widget(ui, ctx.icons, icon_path, item.name(), icon_size, &frame);

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::S1;
            let title = if ctx.compact { theme::h4(item.name()) } else { theme::h3(item.name()) };
            ui.add(egui::Label::new(title).wrap());
            if !item.name().eq_ignore_ascii_case(item.alternate_name()) {
                ui.label(theme::caption(item.alternate_name()));
            }
            if icon_path.is_none() {
                ui.label(theme::caption(tr("Valve no incluye imagen oficial para este item.", "Valve does not ship official art for this item.")));
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = space::S1_5;
                tier_chip(ui, theme::item_tier_label(item), theme::item_tier_color(item));
                if progress.already_owned {
                    status_tag(ui, tr("En inventario", "In inventory"), color::SUCCESS, color::SUCCESS_FOREGROUND);
                } else if !buildable {
                    status_tag(ui, tr("No armable con este héroe", "Not buildable with this hero"), color::DESTRUCTIVE, color::DESTRUCTIVE_FOREGROUND);
                }
            });
        });
    });

    ui.add_space(space::S3);
    ui.horizontal(|ui| {
        theme::coin_label(ui, item.computed_total_cost, HEADER_COST_SIZE, color::FOREGROUND);
        ui.label(theme::caption(tr("costo total", "total cost")));
    });

    if progress.already_owned || !buildable || !ctx.show_match_info {
        return;
    }
    ui.add_space(space::S2);
    match ctx.current_gold {
        Some(gold) => gold_meter(ui, progress.remaining_gold, gold),
        None if progress.remaining_gold < item.computed_total_cost => {
            ui.label(theme::body_sm(trf!(
                "Con lo que tienes faltan {} de oro",
                "With what you own, {} gold left",
                theme::format_gold(progress.remaining_gold)
            )));
        }
        None => {
            ui.label(theme::caption(tr("Durante la partida verás aquí cuánto oro te falta.", "During a match you will see here how much gold you need.")));
        }
    }
}

fn render_actions(
    ui: &mut egui::Ui,
    ctx: &mut DetailContext<'_>,
    item: &ItemEntry,
    nav: &mut DetailNavigation,
) {
    let pin_text = if ctx.is_pinned { tr("Quitar árbol fijado", "Unpin tree") } else { tr("Fijar árbol en pantalla", "Pin tree on screen") };
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(secondary_button(pin_text))
            .on_hover_text(tr("Abre el árbol en una ventana transparente sobre el juego", "Opens the tree in a transparent window over the game"))
            .clicked()
        {
            nav.toggle_pin_item = Some((item.id.clone(), *ctx.route_index));
        }
        // Solo se agrega lo que el heroe puede conseguir; quitar se puede siempre
        if let Some(in_build) = ctx.in_build.filter(|in_build| *in_build || ctx.buildable(item)) {
            let build_text = if in_build { tr("Quitar de la build", "Remove from build") } else { tr("Agregar a la build", "Add to build") };
            let hero_name = ctx.active_hero.map_or("", |hero| hero.name());
            if ui
                .add(secondary_button(build_text))
                .on_hover_text(trf!("Build de {}, con la ruta elegida", "Build for {}, with the chosen route", hero_name))
                .clicked()
            {
                nav.toggle_build_item = Some((item.id.clone(), *ctx.route_index));
            }
        }
    });
}

// Selector de ruta que queda fijo sobre el contenido desplazable del detalle.
// Devuelve true si el item tiene varias rutas y se dibujo el selector.
pub fn render_route_bar(
    ui: &mut egui::Ui,
    dataset: &MidwayDataset,
    item_id: Option<&str>,
    route_index: &mut usize,
) -> bool {
    let Some(item) = item_id.and_then(|id| dataset.items.get(id)) else {
        return false;
    };
    if item.recipes.len() < 2 {
        return false;
    }
    ui.horizontal(|ui| {
        ui.label(theme::label(tr("Ruta", "Route")));
        let labels = route_labels(dataset, item);
        let options: Vec<(&str, usize)> =
            labels.iter().enumerate().map(|(idx, l)| (l.as_str(), idx)).collect();
        tabs(ui, TabStyle::Segmented, &options, route_index);
    });
    ui.add_space(space::S2);
    ui.separator();
    ui.add_space(space::S1);
    true
}

fn chip_columns(available: f32, min_width: f32) -> (usize, f32) {
    let cols = (((available + CHIP_GAP) / (min_width + CHIP_GAP)).floor() as usize).max(1);
    let width = (available - CHIP_GAP * (cols - 1) as f32) / cols as f32;
    (cols, width)
}

fn chip_frame(ui: &egui::Ui, rect: Rect, resp: &egui::Response, border: egui::Color32) {
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(rect, RADIUS, color::ACCENT);
    }
    painter.rect_stroke(rect, RADIUS, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    decorate_interactive(ui, rect, resp);
}

fn render_builds_into(ui: &mut egui::Ui, ctx: &mut DetailContext<'_>, item: &ItemEntry) -> Option<String> {
    let dataset = ctx.dataset;
    let mut targets: Vec<(&ItemEntry, bool)> = item
        .builds_into
        .iter()
        .filter(|id| ctx.available.contains(*id))
        .filter_map(|id| dataset.items.get(id))
        .map(|target| (target, ctx.buildable(target)))
        .collect();
    // Primero los armables, luego por oro de mayor a menor
    targets.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.0.computed_total_cost.cmp(&a.0.computed_total_cost))
            .then_with(|| a.0.id.cmp(&b.0.id))
    });

    let (cols, chip_w) = chip_columns(ui.available_width(), CHIP_MIN_W);
    let egui_ctx = ui.ctx().clone();
    let mut clicked = None;

    for row in targets.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = CHIP_GAP;
            for &(target, ok) in row {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(chip_w, CHIP_H), Sense::click());
                chip_frame(ui, rect, &resp, color::BORDER);

                let icon_rect = Rect::from_min_size(
                    Pos2::new(rect.left() + space::S1_5, rect.center().y - CHIP_ICON.y * 0.5),
                    CHIP_ICON,
                );
                let frame = if ok {
                    IconFrame::new(theme::item_tier_color(target))
                } else {
                    IconFrame::new(color::BORDER).dimmed(true)
                };
                let tex = ctx.icons.get(&egui_ctx, target.icon_path.as_deref());
                paint_framed_icon(ui.painter(), icon_rect, tex, target.name(), &frame);

                let painter = ui.painter();
                let text_color = if ok { color::FOREGROUND } else { color::MUTED_FOREGROUND };
                let cost = painter.layout_no_wrap(
                    theme::format_gold(target.computed_total_cost),
                    theme::mono_font(size::CAPTION),
                    text_color,
                );
                let cost_w = cost.size().x;
                painter.galley(
                    Pos2::new(rect.right() - space::S2 - cost_w, rect.center().y - cost.size().y * 0.5),
                    cost,
                    text_color,
                );
                let text_x = icon_rect.right() + space::S2;
                paint_truncated(
                    painter,
                    Pos2::new(text_x, rect.center().y),
                    Align2::LEFT_CENTER,
                    target.name(),
                    theme::regular_font(size::BODY_SM),
                    text_color,
                    rect.right() - space::S3 - cost_w - text_x,
                );

                if resp.clicked() {
                    clicked = Some(target.id.clone());
                }
                let hint = if ok {
                    target.name().to_owned()
                } else {
                    trf!("{} (no armable con este héroe)", "{} (not buildable with this hero)", target.name())
                };
                resp.on_hover_text(hint);
            }
        });
        ui.add_space(CHIP_GAP);
    }
    clicked
}

// Grilla de heroes clicables (la usa tambien el detalle de los Recuerdos)
pub fn hero_chip_grid(
    ui: &mut egui::Ui,
    dataset: &MidwayDataset,
    icons: &mut IconCache,
    hero_ids: &[String],
    active_id: Option<&str>,
) -> Option<String> {
    let (cols, chip_w) = chip_columns(ui.available_width(), HERO_CHIP_MIN_W);
    let egui_ctx = ui.ctx().clone();
    let mut clicked = None;

    for row in hero_ids.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = CHIP_GAP;
            for hero_id in row {
                let Some(hero) = dataset.heroes.get(hero_id) else {
                    continue;
                };
                let active = active_id == Some(hero_id.as_str());
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(chip_w, CHIP_H), Sense::click());
                chip_frame(ui, rect, &resp, if active { color::PRIMARY } else { color::BORDER });

                let icon_rect = Rect::from_min_size(
                    Pos2::new(rect.left() + space::S1, rect.center().y - HERO_CHIP_ICON.y * 0.5),
                    HERO_CHIP_ICON,
                );
                let tex = icons.get(&egui_ctx, hero.icon_path.as_deref());
                paint_framed_icon(ui.painter(), icon_rect, tex, hero.name(), &IconFrame::new(color::BORDER).width(0.0));

                let text_x = icon_rect.right() + space::S2;
                paint_truncated(
                    ui.painter(),
                    Pos2::new(text_x, rect.center().y),
                    Align2::LEFT_CENTER,
                    hero.name(),
                    if active { theme::semibold_font(size::BODY_SM) } else { theme::regular_font(size::BODY_SM) },
                    color::FOREGROUND,
                    rect.right() - space::S2 - text_x,
                );

                if resp.clicked() {
                    clicked = Some(hero_id.clone());
                }
                resp.on_hover_text(trf!("Ver a {}", "View {}", hero.name()));
            }
        });
        ui.add_space(CHIP_GAP);
    }
    clicked
}

pub fn render_ability_paragraph(ui: &mut egui::Ui, line: &str) {
    let has_ability_header = ABILITY_PREFIXES.iter().any(|p| line.starts_with(p));
    if has_ability_header
        && let Some(first_colon) = line.find(':')
        && let Some(second_offset) = line[first_colon + 1..].find(':')
    {
        let split_idx = first_colon + 1 + second_offset;
        let heading = line[..split_idx].trim();
        let body = line[split_idx + 1..].trim();
        ui.label(theme::strong(heading, size::BODY_SM));
        if !body.is_empty() {
            ui.label(theme::body_sm(body).color(color::MUTED_FOREGROUND));
        }
        return;
    }
    ui.label(theme::body_sm(line).color(color::MUTED_FOREGROUND));
}
