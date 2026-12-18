//! Paneles sobre la tienda de Midway: bajo cada columna, en que se convierte el item ofrecido y
//! que falta para armarlo. Aparecen solos mientras la tienda esta abierta y no reciben clics.

use std::collections::BTreeSet;

use eframe::egui::{
    self, Color32, Pos2, Rect, Sense, Shape, Stroke, UiBuilder, Vec2, ViewportBuilder, ViewportId, WindowLevel,
};

use crate::i18n::tr;
use crate::models::MidwayDataset;
use crate::shop::{ScreenBox, ShopReading};
use crate::tree::{OwnedItems, evaluate_route, is_item_buildable_for_hero};
use crate::trf;
use crate::ui::MidwayApp;
use crate::ui::icons::{IconCache, IconFrame, paint_framed_icon};
use crate::ui::item_list::BUILD_MARK_WORD;
use crate::ui::widgets::status_tag;
use crate::ui::theme::{self, RADIUS, color, size, space};

pub const SHOP_WINDOW_TITLE: &str = "Midway of Madness (tienda)";
// Zona fija de la ventana: cubre las columnas de la tienda de 3 y 4 items y el espacio de las
// ofertas a la derecha (pixeles de pantalla a 1920x1080)
const SHOP_OVERLAY_AREA: ScreenBox = ScreenBox { x: 200, y: 120, w: 1720, h: 745 };
// Espacio libre bajo la lista de cada columna (pixeles de pantalla a 1920x1080). El panel se
// apoya abajo y crece hacia arriba solo lo que necesita, para no tapar listas largas
const COLUMN_PANEL_TOP: i32 = 636;
const COLUMN_PANEL_H: i32 = 216;
const COLUMN_PANEL_W: i32 = 264;
const PANEL_ALPHA: u8 = 235;
const UPGRADE_ICON: Vec2 = Vec2::new(44.0, 32.0);
const COMPONENT_ICON: Vec2 = Vec2::new(38.0, 28.0);
const COMPONENT_BORDER: f32 = 2.0;
const OWNED_BADGE_RADIUS: f32 = 6.0;
// Alto de cada mejora segun la densidad: completa, compacta (dos lineas) o una sola fila
const UPGRADE_BLOCK_H: f32 = 78.0;
const COMPACT_BLOCK_H: f32 = 56.0;
const LINE_BLOCK_H: f32 = 28.0;
const COMPACT_UPGRADE_ICON: Vec2 = Vec2::new(30.0, 22.0);
const COMPACT_COMPONENT_ICON: Vec2 = Vec2::new(28.0, 20.0);
const PANEL_TITLE_H: f32 = 22.0;
const PANEL_PADDING: f32 = space::S3;
const OFFER_ICON: Vec2 = Vec2::new(30.0, 22.0);
const BUILD_BORDER: f32 = 2.0;
// Contorno sobre el item que ofrece la tienda del juego cuando es parte de la build: va por
// fuera del icono, para no taparlo
const SHOP_MARK_BORDER: f32 = 3.0;
const SHOP_MARK_GAP: f32 = 3.0;
const SHOP_MARK_TAG_PADDING: Vec2 = Vec2::new(6.0, 2.0);

// Lo que comparten todos los paneles de un frame
struct PanelContext<'a> {
    dataset: &'a MidwayDataset,
    icons: &'a mut IconCache,
    reading: &'a ShopReading,
    owned: &'a OwnedItems,
    // Lo que falta de la build del heroe
    to_buy: &'a BTreeSet<String>,
}

// Se muestran siempre todas las mejoras: si no caben completas, se compactan
#[derive(Clone, Copy, PartialEq, Eq)]
enum Density {
    Full,
    Compact,
    Line,
}

impl Density {
    fn block_height(self) -> f32 {
        match self {
            Density::Full => UPGRADE_BLOCK_H,
            Density::Compact => COMPACT_BLOCK_H,
            Density::Line => LINE_BLOCK_H,
        }
    }

    fn for_space(count: usize, area_h: f32) -> Self {
        let room = area_h - PANEL_PADDING * 2.0 - PANEL_TITLE_H;
        [Density::Full, Density::Compact]
            .into_iter()
            .find(|d| count as f32 * d.block_height() <= room)
            .unwrap_or(Density::Line)
    }
}

struct Upgrade {
    item_id: String,
    route_index: usize,
    remaining_gold: u32,
}

// La ventana existe toda la partida (transparente y sin recibir clics) y solo dibuja paneles
// cuando hay lectura de la tienda: crearla al abrir la tienda causaba un destello
pub fn render_shop_overlay(app: &mut MidwayApp, ctx: &egui::Context, reading: Option<&ShopReading>) {
    let area = SHOP_OVERLAY_AREA;
    let ppp = ctx.pixels_per_point();
    let to_points = |px: i32| px as f32 / ppp;
    let builder = ViewportBuilder::default()
        .with_title(SHOP_WINDOW_TITLE)
        .with_position([to_points(area.x), to_points(area.y)])
        .with_inner_size([to_points(area.w), to_points(area.h)])
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_window_level(WindowLevel::AlwaysOnTop)
        .with_active(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_mouse_passthrough(true);

    ctx.show_viewport_immediate(ViewportId::from_hash_of("midway_shop_overlay"), builder, |ui, _class| {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            if let Some(reading) = reading {
                let origin = ui.max_rect().min;
                let to_rect = |b: ScreenBox| {
                    Rect::from_min_size(
                        origin + Vec2::new(to_points(b.x - area.x), to_points(b.y - area.y)),
                        Vec2::new(to_points(b.w), to_points(b.h)),
                    )
                };
                render_shop_panels(app, ui, reading, &to_rect);
            }
        });
    });
}

fn render_shop_panels(app: &mut MidwayApp, ui: &mut egui::Ui, reading: &ShopReading, to_rect: &dyn Fn(ScreenBox) -> Rect) {
    let layout = reading.layout;
    let hero = app
        .effective_overlay_hero_id()
        .and_then(|id| app.dataset.heroes.get(id))
        .cloned();

    if !reading.limited_offers.is_empty() {
        let groups: Vec<(&String, Vec<Upgrade>)> = reading
            .limited_offers
            .iter()
            .map(|id| (id, upgrades_for(app, std::slice::from_ref(id), hero.as_ref())))
            // Una oferta sin mejoras para el heroe no aporta nada: no se muestra
            .filter(|(_, upgrades)| !upgrades.is_empty())
            .collect();
        if !groups.is_empty() {
            let mut panel = PanelContext {
                dataset: &app.dataset,
                icons: &mut app.icons,
                reading,
                owned: &app.gsi_snapshot.owned_items,
                to_buy: &app.build_plan.to_buy,
            };
            render_offers_panel(ui, to_rect(layout.offers_panel_area), &mut panel, &groups);
        }
    }

    for (i, offered) in reading.offered.iter().enumerate() {
        let upgrades = upgrades_for(app, std::slice::from_ref(offered), hero.as_ref());
        // Sin mejoras para el heroe (por ejemplo Aghanim) la columna queda sin panel
        if upgrades.is_empty() {
            continue;
        }
        let center = layout.column_center(i);
        let area = ScreenBox { x: center - COLUMN_PANEL_W / 2, y: COLUMN_PANEL_TOP, w: COLUMN_PANEL_W, h: COLUMN_PANEL_H };
        let area_rect = to_rect(area);
        let density = Density::for_space(upgrades.len(), area_rect.height());
        let rect = panel_rect(area_rect, upgrades.len(), density);
        let mut panel = PanelContext {
            dataset: &app.dataset,
            icons: &mut app.icons,
            reading,
            owned: &app.gsi_snapshot.owned_items,
            to_buy: &app.build_plan.to_buy,
        };
        render_panel(ui, rect, &mut panel, &upgrades, density);
    }

    // Encima de todo: el contorno sobre los items de la tienda que son parte de la build
    let to_buy = &app.build_plan.to_buy;
    let columns = reading.offered.iter().enumerate().map(|(i, id)| (id, reading.offered_box(i)));
    let offers = reading.limited_offers.iter().zip(reading.limited_offer_boxes.iter().copied());
    for (item_id, screen_box) in columns.chain(offers) {
        if to_buy.contains(item_id) {
            paint_build_outline(ui.painter(), to_rect(screen_box));
        }
    }
}

// Contorno azul alrededor del icono del juego, con la palabra encima: el color nunca va solo
fn paint_build_outline(painter: &egui::Painter, icon: Rect) {
    let outline = icon.expand(SHOP_MARK_GAP + SHOP_MARK_BORDER * 0.5);
    painter.rect_stroke(outline, RADIUS, Stroke::new(SHOP_MARK_BORDER, color::INFO), egui::StrokeKind::Middle);

    let text = painter.layout_no_wrap(BUILD_MARK_WORD.to_owned(), theme::semibold_font(size::CAPTION), color::INFO_FOREGROUND);
    let tag_size = text.size() + SHOP_MARK_TAG_PADDING * 2.0;
    let tag = Rect::from_min_size(
        Pos2::new(outline.center().x - tag_size.x * 0.5, outline.top() - tag_size.y),
        tag_size,
    );
    painter.rect_filled(tag, RADIUS, color::INFO);
    painter.galley(tag.min + SHOP_MARK_TAG_PADDING, text, color::INFO_FOREGROUND);
}

// Mejoras que el heroe puede conseguir, las mas cercanas primero (como las miniaturas del juego)
fn upgrades_for(app: &MidwayApp, offered: &[String], hero: Option<&crate::models::HeroPool>) -> Vec<Upgrade> {
    let dataset = &app.dataset;
    let owned = &app.gsi_snapshot.owned_items;
    let mut upgrades: Vec<Upgrade> = Vec::new();
    for offered_id in offered {
        let Some(offered_item) = dataset.items.get(offered_id) else {
            continue;
        };
        for parent_id in &offered_item.builds_into {
            let Some(parent) = dataset.items.get(parent_id) else {
                continue;
            };
            let allowed = hero.is_none_or(|h| is_item_buildable_for_hero(parent, h, &app.cached_reachable_overlay));
            if !allowed || upgrades.iter().any(|u| &u.item_id == parent_id) {
                continue;
            }
            let Some((route_index, route)) = parent
                .recipes
                .iter()
                .enumerate()
                .find(|(_, r)| r.components.contains(offered_id))
            else {
                continue;
            };
            let progress = evaluate_route(dataset, route, route_index, owned);
            upgrades.push(Upgrade { item_id: parent_id.clone(), route_index, remaining_gold: progress.remaining_gold });
        }
    }
    // Primero lo que es de la build; despues, lo mas cercano
    upgrades.sort_by_key(|u| (!app.build_plan.to_buy.contains(&u.item_id), u.remaining_gold));
    upgrades
}

// El panel se apoya en el borde inferior del espacio libre y sube lo que necesita; si hay muchas
// mejoras puede pasar del espacio libre hacia arriba, porque mostrarlas todas manda. Solo se
// llama con al menos una mejora
fn panel_rect(area: Rect, total: usize, density: Density) -> Rect {
    let height = PANEL_TITLE_H + total as f32 * density.block_height() + PANEL_PADDING * 2.0;
    Rect::from_min_max(Pos2::new(area.left(), area.bottom() - height), area.max)
}

// Lo tienes: verde. Esta a la venta: dorado. Falta para la build y no esta a la venta: azul
fn component_border(have: bool, buyable: bool, in_build: bool) -> Color32 {
    if have {
        color::SUCCESS
    } else if buyable {
        color::PRIMARY
    } else if in_build {
        color::INFO
    } else {
        color::BORDER
    }
}

fn render_panel(ui: &mut egui::Ui, rect: Rect, panel: &mut PanelContext, upgrades: &[Upgrade], density: Density) {
    let p = color::POPOVER;
    ui.painter().rect(
        rect,
        RADIUS,
        Color32::from_rgba_unmultiplied(p.r(), p.g(), p.b(), PANEL_ALPHA),
        Stroke::new(1.0, color::INPUT),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(PANEL_PADDING);
    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(space::S2, space::S1);
        ui.label(theme::caption(tr("Se puede armar", "Can build")));
        for upgrade in upgrades {
            match density {
                Density::Full => render_upgrade(ui, panel, upgrade),
                Density::Compact | Density::Line => render_compact_upgrade(ui, panel, upgrade, density),
            }
        }
    });
}

// Ofertas por tiempo limitado: panel alto a la derecha de la tienda, con todas las mejoras de
// cada oferta. Su alto sale del contenido, por eso el fondo se pinta despues de dibujarlo
fn render_offers_panel(ui: &mut egui::Ui, area: Rect, panel: &mut PanelContext, groups: &[(&String, Vec<Upgrade>)]) {
    let background = ui.painter().add(Shape::Noop);
    let used = ui
        .scope_builder(UiBuilder::new().max_rect(area.shrink(PANEL_PADDING)), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(space::S2, space::S1);
            ui.label(theme::caption(tr("Ofertas: se puede armar", "Offers: can build")));
            for (offer_id, upgrades) in groups {
                ui.add_space(space::S1);
                render_offer_header(ui, panel, offer_id);
                for upgrade in upgrades {
                    render_upgrade(ui, panel, upgrade);
                }
            }
        })
        .response
        .rect;
    let rect = Rect::from_min_max(area.min, Pos2::new(area.right(), (used.bottom() + PANEL_PADDING).min(area.bottom())));
    let p = color::POPOVER;
    ui.painter().set(
        background,
        egui::epaint::RectShape::new(
            rect,
            RADIUS,
            Color32::from_rgba_unmultiplied(p.r(), p.g(), p.b(), PANEL_ALPHA),
            Stroke::new(1.0, color::INPUT),
            egui::StrokeKind::Inside,
        ),
    );
}

// Encabezado de cada oferta: su icono en dorado (esta a la venta) y su nombre
fn render_offer_header(ui: &mut egui::Ui, panel: &mut PanelContext, offer_id: &str) {
    let egui_ctx = ui.ctx().clone();
    let item = panel.dataset.items.get(offer_id);
    let name = item.map_or(offer_id, |i| i.name());
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(OFFER_ICON, Sense::hover());
        let tex = panel.icons.get(&egui_ctx, item.and_then(|i| i.icon_path.as_deref()));
        paint_framed_icon(ui.painter(), rect, tex, name, &IconFrame::new(color::PRIMARY).width(COMPONENT_BORDER));
        ui.add(egui::Label::new(egui::RichText::new(name).font(theme::semibold_font(size::BODY_SM)).color(color::PRIMARY)).wrap());
    });
}

fn render_upgrade(ui: &mut egui::Ui, panel: &mut PanelContext, upgrade: &Upgrade) {
    let PanelContext { dataset, icons, reading, owned, to_buy } = panel;
    let Some(item) = dataset.items.get(&upgrade.item_id) else {
        return;
    };
    let Some(route) = item.recipes.get(upgrade.route_index) else {
        return;
    };
    let egui_ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        // La mejora va sin contorno: el color queda para lo comprable (oro) y lo que tienes (verde)
        let (rect, _) = ui.allocate_exact_size(UPGRADE_ICON, Sense::hover());
        let tex = icons.get(&egui_ctx, item.icon_path.as_deref());
        let in_build = to_buy.contains(&upgrade.item_id);
        paint_framed_icon(ui.painter(), rect, tex, item.name(), &upgrade_frame(in_build));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // En el panel angosto de las ofertas los nombres largos pasan a otra linea
            ui.add(egui::Label::new(egui::RichText::new(item.name()).font(theme::semibold_font(size::BODY)).color(color::FOREGROUND)).wrap());
            let status = if upgrade.remaining_gold == 0 {
                tr("Listo para armar", "Ready to build").to_owned()
            } else {
                trf!("Te faltan {}", "{} missing", theme::format_gold(upgrade.remaining_gold))
            };
            // La palabra de la build va en la misma linea: el alto de cada mejora es fijo
            ui.horizontal(|ui| {
                if in_build {
                    status_tag(ui, BUILD_MARK_WORD, color::INFO, color::INFO_FOREGROUND);
                }
                ui.add(egui::Label::new(theme::caption(status)).wrap());
            });
        });
    });
    ui.horizontal_wrapped(|ui| {
        // Cada copia cuenta una vez: si la receta pide dos Talismanes y la tienda ofrece uno,
        // solo uno va en dorado
        let mut owned_pool = (*owned).clone();
        let mut for_sale_pool = reading.for_sale_counts();
        for component in &route.components {
            let have = take_one(&mut owned_pool, component);
            let buyable = !have && take_one(&mut for_sale_pool, component);
            let border = component_border(have, buyable, to_buy.contains(component));
            let comp_item = dataset.items.get(component);
            let name = comp_item.map_or(component.as_str(), |i| i.name());
            let (rect, _) = ui.allocate_exact_size(COMPONENT_ICON, Sense::hover());
            let tex = icons.get(&egui_ctx, comp_item.and_then(|i| i.icon_path.as_deref()));
            paint_framed_icon(ui.painter(), rect, tex, name, &IconFrame::new(border).width(COMPONENT_BORDER));
            if have {
                paint_owned_badge(ui.painter(), rect);
            }
        }
        if route.scroll_cost > 0 {
            ui.label(theme::caption(trf!("+ Receta {}", "+ Recipe {}", theme::format_gold(route.scroll_cost))));
        }
    });
    ui.add_space(space::S2);
}

// Version reducida: icono chico, nombre y oro en una linea; en Compact ademas los componentes
fn render_compact_upgrade(ui: &mut egui::Ui, panel: &mut PanelContext, upgrade: &Upgrade, density: Density) {
    let PanelContext { dataset, icons, reading, owned, to_buy } = panel;
    let Some(item) = dataset.items.get(&upgrade.item_id) else {
        return;
    };
    let Some(route) = item.recipes.get(upgrade.route_index) else {
        return;
    };
    let egui_ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(COMPACT_UPGRADE_ICON, Sense::hover());
        let tex = icons.get(&egui_ctx, item.icon_path.as_deref());
        let in_build = to_buy.contains(&upgrade.item_id);
        paint_framed_icon(ui.painter(), rect, tex, item.name(), &upgrade_frame(in_build));
        let status = if upgrade.remaining_gold == 0 {
            tr("Listo", "Ready").to_owned()
        } else {
            trf!("Faltan {}", "{} left", theme::format_gold(upgrade.remaining_gold))
        };
        // El oro va a la derecha y el nombre se corta en lo que queda
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(theme::caption(status));
            if in_build {
                status_tag(ui, BUILD_MARK_WORD, color::INFO, color::INFO_FOREGROUND);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(item.name()).font(theme::semibold_font(size::BODY_SM)).color(color::FOREGROUND),
                    )
                    .truncate(),
                );
            });
        });
    });
    if density == Density::Line {
        return;
    }
    ui.horizontal(|ui| {
        let mut owned_pool = (*owned).clone();
        let mut for_sale_pool = reading.for_sale_counts();
        for component in &route.components {
            let have = take_one(&mut owned_pool, component);
            let buyable = !have && take_one(&mut for_sale_pool, component);
            let border = component_border(have, buyable, to_buy.contains(component));
            let comp_item = dataset.items.get(component);
            let name = comp_item.map_or(component.as_str(), |i| i.name());
            let (rect, _) = ui.allocate_exact_size(COMPACT_COMPONENT_ICON, Sense::hover());
            let tex = icons.get(&egui_ctx, comp_item.and_then(|i| i.icon_path.as_deref()));
            paint_framed_icon(ui.painter(), rect, tex, name, &IconFrame::new(border).width(COMPONENT_BORDER));
            if have {
                paint_owned_badge(ui.painter(), rect);
            }
        }
        if route.scroll_cost > 0 {
            ui.label(theme::caption(trf!("+ Receta {}", "+ Recipe {}", theme::format_gold(route.scroll_cost))));
        }
    });
    ui.add_space(space::S1);
}

// La mejora va sin contorno (el color queda para lo comprable y lo que tienes), salvo que sea
// parte de la build
fn upgrade_frame(in_build: bool) -> IconFrame {
    if in_build {
        IconFrame::new(color::INFO).width(BUILD_BORDER)
    } else {
        IconFrame::new(color::BORDER).width(0.0)
    }
}

fn take_one(pool: &mut OwnedItems, item_id: &str) -> bool {
    pool.get_mut(item_id).filter(|n| **n > 0).map(|n| *n -= 1).is_some()
}

// Marca de "ya lo tienes": el verde va siempre con un simbolo, no solo con color
fn paint_owned_badge(painter: &egui::Painter, rect: Rect) {
    let center = Pos2::new(rect.right() - OWNED_BADGE_RADIUS, rect.top() + OWNED_BADGE_RADIUS);
    painter.circle_filled(center, OWNED_BADGE_RADIUS, color::SUCCESS);
    let s = OWNED_BADGE_RADIUS * 0.5;
    let stroke = Stroke::new(1.5, color::SUCCESS_FOREGROUND);
    painter.line_segment([center + Vec2::new(-s, 0.0), center + Vec2::new(-s * 0.2, s * 0.7)], stroke);
    painter.line_segment([center + Vec2::new(-s * 0.2, s * 0.7), center + Vec2::new(s, -s * 0.7)], stroke);
}
