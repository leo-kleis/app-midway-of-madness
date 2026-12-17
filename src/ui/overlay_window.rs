use std::collections::BTreeSet;

use eframe::egui::{self, Color32, Margin, Stroke, Vec2, ViewportBuilder, WindowLevel};

use crate::ui::detail::{DetailContext, render_empty, render_item_detail, render_route_bar};
use crate::i18n::tr;
use crate::ui::icons::{IconFrame, draw_icon_widget};
use crate::tree::BuildItemState;
use crate::ui::item_list::{BUILD_MARK_WORD, ItemListContext, ItemMark, render_unified_item_list};
use crate::ui::main_window::render_layout_toggle;
use crate::ui::theme::{self, RADIUS, color, size, space};
use crate::ui::widgets::{secondary_button, segmented_width, status_tag, window_drag_strip};
use crate::setup::WindowGeometry;
use crate::ui::{MidwayApp, OVERLAY_OPACITY_RANGE};

pub const OVERLAY_WINDOW_TITLE: &str = "Midway of Madness (overlay)";
pub const OVERLAY_DEFAULT_GEOMETRY: WindowGeometry = WindowGeometry {
    x: 24.0,
    y: 64.0,
    width: 920.0,
    height: 600.0,
};
// Bajo este tamano la lista y el detalle no caben lado a lado
const OVERLAY_MIN_SIZE: Vec2 = Vec2::new(560.0, 360.0);
// Ancho de la cabecera desde el que cabe tambien el aviso de F7
const HEADER_ROOMY_W: f32 = 640.0;
// Lo que se reserva junto al nombre del heroe para el oro y para "Zona segura"
const HEADER_GOLD_W: f32 = 96.0;
const HEADER_TAG_W: f32 = 104.0;
const HEADER_NAME_MIN_W: f32 = 48.0;
const OVERLAY_HERO_ICON: Vec2 = Vec2::new(44.0, 25.0);
const OVERLAY_SEARCH_W: f32 = 260.0;
const OVERLAY_SEARCH_MIN_W: f32 = 80.0;
const LIST_PANEL_DEFAULT_W: f32 = 360.0;
const LIST_PANEL_MIN_W: f32 = 240.0;
const LIST_PANEL_MAX_SHARE: f32 = 0.5;
// En modo bloqueado el fondo se aclara para tapar menos el juego
const CLICK_THROUGH_ALPHA_DROP: u8 = 45;
const CLICK_THROUGH_MIN_ALPHA: u8 = 88;
// Los paneles con texto nunca bajan de esta opacidad, para que se lean sobre el mapa
const CONTENT_MIN_OPACITY: f32 = 0.82;

fn with_alpha(base: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha)
}

fn opacity_to_alpha(opacity: f32) -> u8 {
    (opacity.clamp(*OVERLAY_OPACITY_RANGE.start(), 1.0) * 255.0).round() as u8
}

pub fn render_overlay_viewport(app: &mut MidwayApp, ctx: &egui::Context) {
    let builder = ViewportBuilder::default()
        .with_title(OVERLAY_WINDOW_TITLE)
        .with_icon(theme::app_icon())
        // El minimo solo rige al redimensionar: un tamano guardado mas chico se corrige aqui
        .with_inner_size([
            app.overlay_spawn.width.max(OVERLAY_MIN_SIZE.x),
            app.overlay_spawn.height.max(OVERLAY_MIN_SIZE.y),
        ])
        .with_min_inner_size(OVERLAY_MIN_SIZE)
        .with_position([app.overlay_spawn.x, app.overlay_spawn.y])
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_window_level(WindowLevel::AlwaysOnTop)
        .with_active(false)
        .with_resizable(true)
        .with_mouse_passthrough(app.overlay_click_through);

    ctx.show_viewport_immediate(MidwayApp::overlay_viewport_id(), builder, |ui, _class| {
        if ui.ctx().input(|i| i.viewport().close_requested()) {
            app.overlay_visible = false;
            return;
        }
        if let Some(rect) = ui.ctx().input(|i| i.viewport().outer_rect) {
            app.overlay_geometry = Some(WindowGeometry {
                x: rect.min.x,
                y: rect.min.y,
                width: rect.width(),
                height: rect.height(),
            });
        }

        let base_alpha = opacity_to_alpha(app.overlay_opacity);
        let alpha = if app.overlay_click_through {
            base_alpha
                .saturating_sub(CLICK_THROUGH_ALPHA_DROP)
                .max(CLICK_THROUGH_MIN_ALPHA)
        } else {
            base_alpha
        };
        let border = if app.overlay_click_through { color::BORDER } else { color::INPUT };

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(with_alpha(color::BACKGROUND, alpha))
                    .stroke(Stroke::new(1.0, border))
                    .corner_radius(RADIUS)
                    .inner_margin(Margin::same(space::S3 as i8)),
            )
            .show(ui, |ui| {
                render_overlay_header(app, ui);
                ui.add_space(space::S2);
                render_overlay_body(app, ui);
            });
    });
}

fn render_overlay_header(app: &mut MidwayApp, ui: &mut egui::Ui) {
    let hero = app
        .effective_overlay_hero_id()
        .and_then(|id| app.dataset.heroes.get(id))
        .map(|h| (h.name().to_owned(), h.icon_path.clone()));

    // Arrastrar la ventana desde la cabecera (solo cuando el overlay recibe clics)
    if !app.overlay_click_through {
        window_drag_strip(ui, "overlay_drag_handle", size::CONTROL_HEIGHT);
    }

    // Por prioridad cuando la ventana es angosta: Cerrar se ubica primero y nunca se corta; el
    // oro y "Zona segura" tienen su espacio reservado; el nombre del heroe se recorta, y el aviso
    // de F7 (que tambien esta en la ventana principal) aparece solo si cabe
    let roomy = ui.available_width() >= HEADER_ROOMY_W;
    let gold = app.current_gold();
    let safe_zone = app.gsi_snapshot.disarmed && app.gsi_snapshot.in_match;
    let header_size = Vec2::new(ui.available_width(), size::CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(header_size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if !app.overlay_click_through && ui.add(secondary_button(tr("Cerrar", "Close"))).clicked() {
            app.overlay_visible = false;
        }
        if roomy {
            let mode = if app.overlay_click_through {
                tr("F7: los clics pasan al juego", "F7: clicks go to the game")
            } else {
                tr("F7: los clics van al overlay", "F7: clicks go to the overlay")
            };
            ui.label(theme::caption(mode));
        }

        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let name = match &hero {
                Some((name, icon_path)) => {
                    draw_icon_widget(
                        ui,
                        &mut app.icons,
                        icon_path.as_deref(),
                        name,
                        OVERLAY_HERO_ICON,
                        &IconFrame::new(color::BORDER),
                    );
                    name.as_str()
                }
                None => tr("Sin héroe", "No hero"),
            };
            let reserved = gold.map_or(0.0, |_| HEADER_GOLD_W) + if safe_zone { HEADER_TAG_W } else { 0.0 };
            let name_w = (ui.available_width() - reserved).max(HEADER_NAME_MIN_W);
            ui.allocate_ui_with_layout(
                Vec2::new(name_w, size::CONTROL_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| ui.add(egui::Label::new(theme::h4(name)).truncate()),
            );

            if let Some(gold) = gold {
                ui.add_space(space::S2);
                theme::coin_label(ui, gold, size::BODY, color::FOREGROUND);
            }
            if safe_zone {
                ui.add_space(space::S2);
                status_tag(ui, tr("Zona segura", "Safe zone"), color::SUCCESS, color::SUCCESS_FOREGROUND);
            }
        });
    });

    if !app.overlay_click_through && app.overlay_hero_override.is_some() {
        ui.horizontal(|ui| {
            ui.label(theme::caption(tr("Estás viendo otro héroe.", "You are viewing another hero.")));
            if ui.small_button(tr("Volver al héroe en partida", "Back to the hero in match")).clicked() {
                app.overlay_hero_override = None;
            }
        });
    }
}

fn render_overlay_body(app: &mut MidwayApp, ui: &mut egui::Ui) {
    let content_alpha = opacity_to_alpha(app.overlay_opacity.max(CONTENT_MIN_OPACITY));
    let panel_frame = egui::Frame::NONE
        .fill(with_alpha(color::CARD, content_alpha))
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(space::S2 as i8));

    let active_hero_id = app.effective_overlay_hero_id().map(str::to_owned);
    let mut clicked_item: Option<String> = None;
    let mut toggle_pin: Option<(String, usize)> = None;

    let max_list_w = (ui.available_width() * LIST_PANEL_MAX_SHARE).max(LIST_PANEL_MIN_W);
    egui::Panel::left("overlay_item_list_panel")
        .resizable(true)
        .default_size(LIST_PANEL_DEFAULT_W)
        .min_size(LIST_PANEL_MIN_W)
        .max_size(max_list_w)
        .frame(panel_frame)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // El buscador cede ancho para que "Grilla | Lista" quepa en la misma fila
                let toggle_w = segmented_width(ui, &[tr("Grilla", "Grid"), tr("Lista", "List")]) + space::S3;
                let search_w = (ui.available_width() - toggle_w).clamp(OVERLAY_SEARCH_MIN_W, OVERLAY_SEARCH_W);
                ui.add(
                    egui::TextEdit::singleline(&mut app.overlay_search)
                        .hint_text(tr("Buscar item", "Search item"))
                        .desired_width(search_w),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    render_layout_toggle(ui, &mut app.overlay_list_layout);
                });
            });
            ui.add_space(space::S2);

            let active_hero = active_hero_id
                .as_deref()
                .and_then(|id| app.dataset.heroes.get(id));
            // El overlay muestra solo lo que hay en el inventario: lo que falta se lee de un vistazo
            let no_used_items = BTreeSet::new();
            // Items de la build que faltan, en su orden
            let build_pending: Vec<String> = app
                .effective_overlay_hero_id()
                .map_or(&[][..], |hero_id| app.build_of(hero_id))
                .iter()
                .zip(&app.build_plan.items)
                .filter(|(_, progress)| progress.state == BuildItemState::Pending)
                .map(|(entry, _)| entry.item_id.clone())
                .collect();
            let mut list_ctx = ItemListContext {
                id_prefix: "overlay",
                dataset: &app.dataset,
                icons: &mut app.icons,
                active_hero,
                hero_reachable: &app.cached_reachable_overlay,
                progress: &app.progress,
                inventory_order: &app.gsi_snapshot.inventory_order,
                used_items: &no_used_items,
                build_pending: &build_pending,
                marked: &app.build_plan.to_buy,
                mark: ItemMark {
                    label: BUILD_MARK_WORD,
                    hint: tr("Es parte de tu build y todavía te falta", "It is part of your build and still missing"),
                },
                available: &app.available_items,
                hide_unbuildable: false,
                selected_item_id: app.overlay_selected_item_id.as_deref(),
                search_query: &app.overlay_search,
                layout: app.overlay_list_layout,
                compact: true,
            };
            clicked_item = render_unified_item_list(ui, &mut list_ctx);
        });

    egui::CentralPanel::default()
        .frame(panel_frame.inner_margin(Margin::same(space::S3 as i8)))
        .show(ui, |ui| {
            let is_pinned = app.is_pinned(app.overlay_selected_item_id.as_deref());
            let current_gold = app.current_gold();
            let active_hero = active_hero_id
                .as_deref()
                .and_then(|id| app.dataset.heroes.get(id));
            let scroll_id = app.overlay_selected_item_id.clone().unwrap_or_default();

            // El selector de ruta queda fuera del scroll para seguir visible
            render_route_bar(ui, &app.dataset, app.overlay_selected_item_id.as_deref(), &mut app.overlay_selected_route_index);

            let nav = egui::ScrollArea::vertical()
                .id_salt(("overlay_detail_scroll", scroll_id))
                .auto_shrink([false, false])
                .show(ui, |ui| match app.overlay_selected_item_id.as_deref() {
                    Some(item_id) => render_item_detail(
                        ui,
                        DetailContext {
                            dataset: &app.dataset,
                            icons: &mut app.icons,
                            item_id,
                            route_index: &mut app.overlay_selected_route_index,
                            owned_items: &app.gsi_snapshot.owned_items,
                            progress: &app.progress,
                            current_gold,
                            active_hero,
                            hero_reachable: &app.cached_reachable_overlay,
                            is_pinned,
                            in_build: None,
                            to_buy: Some(&app.build_plan.to_buy),
                            available: &app.available_items,
                            show_match_info: true,
                            compact: true,
                        },
                    ),
                    None => {
                        render_empty(ui);
                        Default::default()
                    }
                })
                .inner;

            if nav.clicked_item_id.is_some() {
                clicked_item = nav.clicked_item_id;
            }
            toggle_pin = nav.toggle_pin_item;
        });

    if let Some(id) = clicked_item {
        app.select_overlay_item(id);
    }
    if let Some((pin_id, route_idx)) = toggle_pin {
        app.toggle_pin_item(pin_id, route_idx);
    }
}
