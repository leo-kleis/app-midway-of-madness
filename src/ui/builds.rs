//! Pestana Builder: los items que el usuario quiere conseguir con cada heroe, en orden. Durante
//! la partida, el overlay, la tienda y los arboles fijados marcan lo que falta de la build.

use std::collections::{BTreeSet, HashMap};

use eframe::egui::{self, Margin, Sense, Stroke, Vec2};

use crate::i18n::tr;
use crate::models::{ItemEntry, MidwayDataset};
use crate::setup::BuildItem;
use crate::tree::{is_item_buildable_for_hero, route_labels};
use crate::trf;
use crate::ui::MidwayApp;
use crate::ui::icons::{IconFrame, paint_framed_icon};
use crate::ui::item_list::{ItemListContext, ItemMark, render_unified_item_list};
use crate::ui::main_window::render_layout_toggle;
use crate::ui::theme::{self, RADIUS, color, size, space};

const BUILD_PANEL_DEFAULT_W: f32 = 420.0;
const BUILD_PANEL_RANGE: (f32, f32) = (340.0, 560.0);
const BUILD_ROW_ICON: Vec2 = Vec2::new(48.0, 35.0);
const SEARCH_CLEAR_W: f32 = 72.0;
const LAYOUT_TOGGLE_W: f32 = 140.0;

enum BuildAction {
    MoveUp(usize),
    MoveDown(usize),
    Remove(usize),
    // Posicion del item y cuantas rutas tiene
    NextRoute(usize, usize),
}

// Costo de un item de la build por la ruta elegida
fn entry_cost(item: &ItemEntry, entry: &BuildItem) -> u32 {
    item.recipes
        .get(entry.route_index)
        .map_or(item.computed_total_cost, |route| route.total_cost)
}

fn build_total(dataset: &MidwayDataset, build: &[BuildItem]) -> u32 {
    build
        .iter()
        .filter_map(|entry| dataset.items.get(&entry.item_id).map(|item| entry_cost(item, entry)))
        .fold(0, u32::saturating_add)
}

// Panel derecho: la build del heroe elegido, con su orden y su costo
pub fn render_build_panel(app: &mut MidwayApp, ui: &mut egui::Ui) {
    egui::Panel::right("builds_panel")
        .resizable(true)
        .default_size(BUILD_PANEL_DEFAULT_W)
        .min_size(BUILD_PANEL_RANGE.0)
        .max_size(BUILD_PANEL_RANGE.1)
        .frame(
            egui::Frame::NONE
                .fill(color::BACKGROUND)
                .stroke(Stroke::new(1.0, color::BORDER))
                .inner_margin(Margin::same(space::S4 as i8)),
        )
        .show(ui, |ui| {
            let hero_id = app.selected_hero_id.clone();
            let hero = hero_id.as_deref().and_then(|id| app.dataset.heroes.get(id));
            ui.horizontal(|ui| {
                ui.label(theme::h3(tr("Build", "Build")));
                if let Some(hero) = hero {
                    ui.label(theme::body_sm(trf!("de {}", "for {}", hero.name())).color(color::MUTED_FOREGROUND));
                }
            });
            ui.add_space(space::S2);
            let (Some(hero_id), Some(hero)) = (hero_id.as_deref(), hero) else {
                ui.label(theme::body(tr(
                    "Elige un héroe de la izquierda para armar su build.",
                    "Pick a hero on the left to set up its build.",
                )));
                return;
            };

            let build = app.build_of(hero_id).to_vec();
            if build.is_empty() {
                ui.label(theme::body(tr("Esta build está vacía.", "This build is empty.")));
                ui.label(theme::caption(tr(
                    "Haz clic en un item de la lista para agregarlo.",
                    "Click an item in the list to add it.",
                )));
                return;
            }

            ui.horizontal(|ui| {
                theme::coin_label(ui, build_total(&app.dataset, &build), size::BODY, color::FOREGROUND);
                ui.label(theme::caption(trf!("en total, {} items", "in total, {} items", build.len())));
            });
            ui.label(theme::caption(tr(
                "En partida, el overlay, la tienda y los árboles fijados marcan con \"Builder\" lo que falte.",
                "During a match, the overlay, the shop and pinned trees mark what is left with \"Builder\".",
            )));
            ui.add_space(space::S3);

            let mut action = None;
            let egui_ctx = ui.ctx().clone();
            egui::ScrollArea::vertical()
                .id_salt(("build_rows_scroll", hero_id))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, entry) in build.iter().enumerate() {
                        let Some(item) = app.dataset.items.get(&entry.item_id) else {
                            continue;
                        };
                        let buildable = is_item_buildable_for_hero(item, hero, &app.cached_reachable_main);
                        egui::Frame::NONE
                            .fill(color::CARD)
                            .stroke(Stroke::new(1.0, color::BORDER))
                            .corner_radius(RADIUS)
                            .inner_margin(Margin::same(space::S2 as i8))
                            .show(ui, |ui| {
                                // Todas las filas del mismo ancho, no el de su contenido
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let (icon_rect, _) = ui.allocate_exact_size(BUILD_ROW_ICON, Sense::hover());
                                    let tex = app.icons.get(&egui_ctx, item.icon_path.as_deref());
                                    let frame = IconFrame::new(theme::item_tier_color(item));
                                    paint_framed_icon(ui.painter(), icon_rect, tex, item.name(), &frame);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = space::S0_5;
                                        let title = format!("{}. {}", index + 1, item.name());
                                        ui.add(egui::Label::new(theme::strong(title, size::BODY_SM)).truncate());
                                        ui.horizontal(|ui| {
                                            theme::coin_label(ui, entry_cost(item, entry), size::CAPTION, color::FOREGROUND);
                                            if !buildable {
                                                let warning = tr("No armable con este héroe", "Not buildable with this hero");
                                                ui.label(theme::caption(warning).color(color::DESTRUCTIVE));
                                            }
                                        });
                                    });
                                });
                                // Los botones van en su propia linea: asi el nombre no se corta
                                ui.horizontal_wrapped(|ui| {
                                    let up = egui::Button::new(tr("Subir", "Up")).small();
                                    if ui.add_enabled(index > 0, up).clicked() {
                                        action = Some(BuildAction::MoveUp(index));
                                    }
                                    let down = egui::Button::new(tr("Bajar", "Down")).small();
                                    if ui.add_enabled(index + 1 < build.len(), down).clicked() {
                                        action = Some(BuildAction::MoveDown(index));
                                    }
                                    if ui.small_button(tr("Quitar", "Remove")).clicked() {
                                        action = Some(BuildAction::Remove(index));
                                    }
                                    if item.recipes.len() > 1 {
                                        let labels = route_labels(&app.dataset, item);
                                        let current = labels.get(entry.route_index).map_or("", String::as_str);
                                        let hint = tr("Cambia a la siguiente ruta", "Switch to the next route");
                                        if ui
                                            .small_button(trf!("Ruta: {}", "Route: {}", current))
                                            .on_hover_text(hint)
                                            .clicked()
                                        {
                                            action = Some(BuildAction::NextRoute(index, item.recipes.len()));
                                        }
                                    }
                                });
                            });
                        ui.add_space(space::S1_5);
                    }
                });

            if let Some(action) = action {
                app.edit_build(hero_id, |build| match action {
                    BuildAction::Remove(index) => {
                        build.remove(index);
                    }
                    BuildAction::MoveUp(index) => build.swap(index, index - 1),
                    BuildAction::MoveDown(index) => build.swap(index, index + 1),
                    BuildAction::NextRoute(index, routes) => {
                        build[index].route_index = (build[index].route_index + 1) % routes;
                    }
                });
            }
        });
}

// Panel central: el catalogo del heroe como selector; un clic agrega el item a la build
pub fn render_build_picker(app: &mut MidwayApp, ui: &mut egui::Ui) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(color::BACKGROUND)
                .inner_margin(Margin::same(space::S4 as i8)),
        )
        .show(ui, |ui| {
            let hero_id = app.selected_hero_id.clone();
            let active_hero = hero_id.as_deref().and_then(|id| app.dataset.heroes.get(id));

            ui.horizontal(|ui| {
                ui.label(theme::h3(tr("Agregar items", "Add items")));
                if let Some(hero) = active_hero {
                    ui.label(
                        theme::body_sm(trf!("a la build de {}", "to the build for {}", hero.name()))
                            .color(color::MUTED_FOREGROUND),
                    );
                }
            });
            ui.add_space(space::S2);
            let Some(hero_id) = hero_id.as_deref().filter(|_| active_hero.is_some()) else {
                ui.label(theme::body(tr(
                    "Elige un héroe de la izquierda para ver sus items.",
                    "Pick a hero on the left to see its items.",
                )));
                return;
            };

            ui.horizontal(|ui| {
                let clear_w = if app.build_search.is_empty() { 0.0 } else { SEARCH_CLEAR_W };
                let search_w = (ui.available_width() - LAYOUT_TOGGLE_W - clear_w).max(space::S6);
                ui.add(
                    egui::TextEdit::singleline(&mut app.build_search)
                        .hint_text(tr("Buscar item en español o inglés", "Search item in English or Spanish"))
                        .desired_width(search_w),
                );
                if !app.build_search.is_empty() && ui.button(tr("Limpiar", "Clear")).clicked() {
                    app.build_search.clear();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    render_layout_toggle(ui, &mut app.main_list_layout);
                });
            });
            ui.add_space(space::S1);
            ui.label(theme::caption(tr(
                "Haz clic en un item para agregarlo. Solo se listan los que este héroe puede conseguir.",
                "Click an item to add it. Only the items this hero can get are listed.",
            )));
            ui.add_space(space::S2);

            // El selector no muestra inventario ni progreso: es la vista de planificacion
            let in_build: BTreeSet<String> = app.build_of(hero_id).iter().map(|entry| entry.item_id.clone()).collect();
            let no_progress = HashMap::new();
            let no_used_items = BTreeSet::new();
            let mut list_ctx = ItemListContext {
                id_prefix: "builds",
                dataset: &app.dataset,
                icons: &mut app.icons,
                active_hero,
                hero_reachable: &app.cached_reachable_main,
                progress: &no_progress,
                inventory_order: &[],
                used_items: &no_used_items,
                build_pending: &[],
                marked: &in_build,
                mark: ItemMark {
                    label: tr("En la build", "In build"),
                    hint: tr("Ya está en la build; un clic agrega otra copia", "Already in the build; a click adds another copy"),
                },
                available: &app.available_items,
                hide_unbuildable: true,
                selected_item_id: None,
                search_query: &app.build_search,
                layout: app.main_list_layout,
                compact: false,
            };
            if let Some(clicked) = render_unified_item_list(ui, &mut list_ctx) {
                let route = app.best_route_for(&clicked);
                app.add_to_build(hero_id, clicked, route);
            }
        });
}
