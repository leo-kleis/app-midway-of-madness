use eframe::egui::{self, Color32, Margin, Stroke, Vec2, ViewportBuilder, ViewportId, WindowLevel};

use crate::i18n::tr;
use crate::tree::{OwnedView, build_craft_tree, is_item_buildable_for_hero, route_labels};
use crate::trf;
use crate::ui::MidwayApp;
use crate::ui::craft_tree::{
    TreeGeometry, TreeRenderOptions, measure_tree_canvas_size, render_visual_craft_tree,
};
use crate::ui::theme::{self, RADIUS, color, size, space};
use crate::ui::widgets::{TabStyle, secondary_button, tabs, tabs_width, window_drag_area, window_resize_grip};

// La barra superior no escala; se reserva su alto aunque este oculta (modo F7) para que el
// arbol no salte de lugar al alternar
const PIN_TOOLBAR_HEIGHT: f32 = 36.0;
const PIN_TOOLBAR_MIN_WIDTH: f32 = 260.0;
const PIN_MARGIN: f32 = 8.0;
const PIN_BORDER: f32 = 1.0;
// Titulos de las ventanas de arbol fijado (en ambos idiomas)
pub const PINNED_TITLE_PREFIXES: [&str; 2] = ["Árbol: ", "Tree: "];
const PIN_BASE_POS: [f32; 2] = [860.0, 76.0];
const PIN_CASCADE_OFFSET: f32 = 38.0;
const PIN_CASCADE_SLOTS: usize = 6;
const PIN_FRAME_ALPHA: u8 = 200;
// Limites del tamano del arbol respecto del original: debajo el texto no se lee, encima tapa
// demasiado del juego
pub const PIN_SCALE_MIN: f32 = 0.75;
pub const PIN_SCALE_MAX: f32 = 1.6;
// Al redimensionar por cambio de forma del arbol la escala se redondea a este paso, para que
// diferencias de un pixel no se acumulen y achiquen la ventana clic a clic
const PIN_SCALE_STEP: f32 = 0.05;

#[derive(Debug, Clone)]
pub struct PinnedItemWindow {
    pub item_id: String,
    pub route_index: usize,
    // Donde se abre la ventana (no cambia mientras existe, para no pelear con el arrastre)
    pub initial_pos: [f32; 2],
    // Donde esta ahora; es lo que se guarda en las preferencias
    pub current_pos: [f32; 2],
    // Escala actual del arbol segun el tamano de la ventana
    pub scale: f32,
    // Forma del arbol (medida original) y escala con que se pidio el tamano de la ventana.
    // Solo se recalcula si la forma cambia; cambiar a una ruta de igual forma no toca la ventana
    sized_canvas: Option<Vec2>,
    sized_scale: f32,
}

impl PinnedItemWindow {
    pub fn new(item_id: String, route_index: usize, slot_index: usize) -> Self {
        let offset = (slot_index % PIN_CASCADE_SLOTS) as f32 * PIN_CASCADE_OFFSET;
        let pos = [PIN_BASE_POS[0] + offset, PIN_BASE_POS[1] + offset];
        Self::restored(item_id, route_index, pos, 1.0)
    }

    pub fn restored(item_id: String, route_index: usize, pos: [f32; 2], scale: f32) -> Self {
        let scale = scale.clamp(PIN_SCALE_MIN, PIN_SCALE_MAX);
        Self {
            item_id,
            route_index,
            initial_pos: pos,
            current_pos: pos,
            scale,
            sized_canvas: None,
            sized_scale: scale,
        }
    }

    pub fn viewport_id(&self) -> ViewportId {
        ViewportId::from_hash_of(("midway_pinned_item_window", &self.item_id))
    }
}

// Tamano interior de la ventana para un arbol de `canvas` (medida original) a una escala
fn window_size(canvas: Vec2, scale: f32) -> Vec2 {
    Vec2::new(
        (canvas.x * scale + (PIN_MARGIN + PIN_BORDER) * 2.0).max(PIN_TOOLBAR_MIN_WIDTH),
        canvas.y * scale + PIN_TOOLBAR_HEIGHT + (PIN_MARGIN + PIN_BORDER) * 2.0,
    )
}

pub fn render_pinned_windows(app: &mut MidwayApp, ctx: &egui::Context) {
    let mut to_close: Vec<String> = Vec::new();
    let click_through = app.overlay_click_through;
    let active_hero_id = app.effective_overlay_hero_id().map(str::to_owned);

    for idx in 0..app.pinned_items.len() {
        let mut pinned = app.pinned_items[idx].clone();
        let vp_id = pinned.viewport_id();

        let Some(item) = app.dataset.items.get(&pinned.item_id) else {
            to_close.push(pinned.item_id);
            continue;
        };

        let root_buildable = active_hero_id
            .as_deref()
            .and_then(|id| app.dataset.heroes.get(id))
            .is_none_or(|hero| is_item_buildable_for_hero(item, hero, &app.cached_reachable_overlay));
        let tree = build_craft_tree(
            &app.dataset,
            &pinned.item_id,
            pinned.route_index,
            &app.gsi_snapshot.owned_items,
            OwnedView::Collapsed,
        );
        let canvas = measure_tree_canvas_size(&tree, &TreeGeometry::PINNED);
        match pinned.sized_canvas {
            None => pinned.sized_canvas = Some(canvas),
            Some(previous) if previous != canvas => {
                pinned.sized_canvas = Some(canvas);
                pinned.sized_scale = ((pinned.scale / PIN_SCALE_STEP).round() * PIN_SCALE_STEP)
                    .clamp(PIN_SCALE_MIN, PIN_SCALE_MAX);
            }
            Some(_) => {}
        }
        let requested_size = window_size(canvas, pinned.sized_scale);
        let recipe_count = item.recipes.len();

        let builder = ViewportBuilder::default()
            .with_title(trf!("Árbol: {}", "Tree: {}", item.name()))
            .with_icon(theme::app_icon())
            .with_inner_size(requested_size)
            .with_min_inner_size(window_size(canvas, PIN_SCALE_MIN))
            .with_max_inner_size(window_size(canvas, PIN_SCALE_MAX))
            .with_position(pinned.initial_pos)
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_active(false)
            .with_resizable(true)
            .with_mouse_passthrough(click_through);

        let mut close_this = false;
        let mut route = pinned.route_index;

        ctx.show_viewport_immediate(vp_id, builder, |ui, _class| {
            if ui.ctx().input(|i| i.viewport().close_requested()) {
                close_this = true;
                return;
            }
            if let Some(rect) = ui.ctx().input(|i| i.viewport().outer_rect) {
                pinned.current_pos = [rect.min.x, rect.min.y];
            }

            // Bloqueado (F7): solo el arbol, sin fondo. Con clics: marco para mover y cerrar
            // El borde existe siempre (transparente si esta bloqueado) para que el espacio del
            // arbol sea el mismo en ambos modos
            let (fill, stroke) = if click_through {
                (Color32::TRANSPARENT, Stroke::new(PIN_BORDER, Color32::TRANSPARENT))
            } else {
                let p = color::POPOVER;
                (
                    Color32::from_rgba_unmultiplied(p.r(), p.g(), p.b(), PIN_FRAME_ALPHA),
                    Stroke::new(PIN_BORDER, color::INPUT),
                )
            };

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(RADIUS)
                        .inner_margin(Margin::same(PIN_MARGIN as i8)),
                )
                .show(ui, |ui| {
                    // Sin espacio entre barra y arbol: el alto disponible debe coincidir con el
                    // que se uso para calcular el tamano de la ventana
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let window_corner = ui.max_rect().right_bottom();
                    if !click_through {
                        // Toda la ventana arrastra; lo que se dibuja despues (botones) queda encima
                        let whole = ui.max_rect().expand(PIN_MARGIN + PIN_BORDER);
                        window_drag_area(ui, whole, ("pin_drag", &pinned.item_id));
                    }

                    // Alto exacto reservado, este visible la barra o no
                    let (toolbar_rect, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), PIN_TOOLBAR_HEIGHT),
                        egui::Sense::hover(),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(toolbar_rect), |ui| {
                        if click_through {
                            return;
                        }
                        ui.spacing_mut().item_spacing = Vec2::new(space::S2, 0.0);
                        // Cerrar se ubica primero, a la derecha: es lo unico que no puede faltar
                        // en una ventana angosta. Lo demas usa el ancho que queda
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.set_min_height(size::CONTROL_HEIGHT);
                            if ui.add(secondary_button(tr("Cerrar", "Close"))).clicked() {
                                close_this = true;
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                if recipe_count > 1 {
                                    let labels = route_labels(&app.dataset, item);
                                    let names: Vec<&str> = labels.iter().map(String::as_str).collect();
                                    if tabs_width(ui, TabStyle::Segmented, &names) <= ui.available_width() {
                                        let options: Vec<(&str, usize)> =
                                            names.iter().enumerate().map(|(i, name)| (*name, i)).collect();
                                        tabs(ui, TabStyle::Segmented, &options, &mut route);
                                    } else {
                                        route_cycle_button(ui, &names, &mut route);
                                    }
                                } else {
                                    let hint = tr(
                                        "Arrastra para mover; la esquina cambia el tamaño",
                                        "Drag to move; the corner resizes",
                                    );
                                    ui.add(egui::Label::new(theme::caption(hint)).truncate());
                                }
                            });
                        });
                    });

                    // El arbol escala para caber entero en lo que queda de ventana, sin scroll
                    let avail = ui.available_size();
                    let fitted = (avail.x / canvas.x)
                        .min(avail.y / canvas.y)
                        .clamp(PIN_SCALE_MIN, PIN_SCALE_MAX);
                    pinned.scale = fitted;
                    render_visual_craft_tree(
                        ui,
                        &app.dataset,
                        &mut app.icons,
                        &tree,
                        &TreeRenderOptions {
                            interactive: false,
                            root_unbuildable: !root_buildable,
                            to_buy: Some(&app.build_plan.to_buy),
                        },
                        &TreeGeometry::PINNED.scaled(fitted),
                    );

                    if !click_through {
                        window_resize_grip(ui, ("pin_resize", &pinned.item_id), window_corner);
                    }
                });
        });

        pinned.route_index = route;
        app.pinned_items[idx] = pinned;
        if close_this {
            to_close.push(app.pinned_items[idx].item_id.clone());
        }
    }

    if !to_close.is_empty() {
        app.pinned_items.retain(|p| !to_close.contains(&p.item_id));
    }
}

// Selector de ruta para una ventana angosta, donde las opciones no caben en fila: un solo boton
// con la ruta actual que pasa a la siguiente
fn route_cycle_button(ui: &mut egui::Ui, names: &[&str], route: &mut usize) {
    if names.is_empty() {
        return;
    }
    let current = (*route).min(names.len() - 1);
    let text = format!("{} {}/{}", names[current], current + 1, names.len());
    let button = ui.add(secondary_button(&text)).on_hover_text(tr("Cambiar de ruta", "Switch route"));
    if button.clicked() {
        *route = (current + 1) % names.len();
    }
}
