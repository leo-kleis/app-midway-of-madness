//! Componentes reutilizables construidos sobre los tokens de `theme`.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, FontId, Galley, Margin, Painter, Pos2, Rect, Response, RichText, Sense,
    Stroke, Vec2, text::LayoutJob,
};

use crate::ui::theme::{self, RADIUS, RADIUS_SM, color, size, space};
use crate::i18n::tr;
use crate::trf;

const METER_HEIGHT: f32 = 6.0;
const STATUS_DOT_RADIUS: f32 = 4.0;
const RESIZE_GRIP_SIZE: f32 = 14.0;

// Texto en una sola linea que se corta con "…" segun el ancho real de los glifos
pub fn truncated_galley(
    painter: &Painter,
    text: &str,
    font: FontId,
    text_color: Color32,
    max_width: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, text_color);
    job.wrap.max_width = max_width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    painter.layout_job(job)
}

// Palabra de estado de un item comprado, con su forma corta para los espacios angostos
#[derive(Clone, Copy)]
pub struct StateWord {
    pub full: &'static str,
    pub short: &'static str,
}

impl StateWord {
    // Esta en el inventario
    pub fn inventory() -> Self {
        Self { full: tr("Inventario", "Inventory"), short: tr("Inv.", "Inv.") }
    }

    // Se compro y quedo dentro de un item armado que esta en el inventario
    pub fn crafted() -> Self {
        Self { full: tr("Armado", "Crafted"), short: tr("Arm.", "Craft.") }
    }

    // La palabra completa si cabe en `max_width`; si no, la corta
    pub fn fitting(self, painter: &Painter, font: FontId, max_width: f32) -> &'static str {
        let width = painter.layout_no_wrap(self.full.to_owned(), font, Color32::PLACEHOLDER).size().x;
        if width <= max_width { self.full } else { self.short }
    }
}

pub fn paint_truncated(
    painter: &Painter,
    anchor: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    text_color: Color32,
    max_width: f32,
) {
    let galley = truncated_galley(painter, text, font, text_color, max_width);
    let rect = align.anchor_size(anchor, galley.size());
    painter.galley(rect.min, galley, text_color);
}

pub fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(text)
            .family(theme::semibold_family())
            .size(size::BODY_SM)
            .color(color::PRIMARY_FOREGROUND),
    )
    .fill(color::PRIMARY)
    .stroke(Stroke::NONE)
    .corner_radius(RADIUS)
    .min_size(Vec2::new(0.0, size::CONTROL_HEIGHT))
}

pub fn secondary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(text)
            .family(theme::semibold_family())
            .size(size::BODY_SM)
            .color(color::FOREGROUND),
    )
    .fill(color::SECONDARY)
    .stroke(Stroke::new(1.0, color::INPUT))
    .corner_radius(RADIUS)
    .min_size(Vec2::new(0.0, size::CONTROL_HEIGHT))
}

// Control segmentado: la opcion activa usa el acento como borde (estado seleccionado)
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, options: &[(&str, T)], current: &mut T) {
    // Envuelve a otra fila si las opciones no caben (rutas con nombres largos)
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (label, value) in options {
            let active = *current == *value;
            let button = egui::Button::new(
                RichText::new(*label)
                    .family(theme::semibold_family())
                    .size(size::CAPTION)
                    .color(if active {
                        color::FOREGROUND
                    } else {
                        color::MUTED_FOREGROUND
                    }),
            )
            .fill(if active { color::ACCENT } else { color::BACKGROUND })
            .stroke(Stroke::new(
                if active { 1.5 } else { 1.0 },
                if active { color::PRIMARY } else { color::BORDER },
            ))
            .corner_radius(RADIUS)
            .min_size(Vec2::new(0.0, size::CONTROL_HEIGHT - space::S1));
            if ui.add(button).clicked() {
                *current = *value;
            }
        }
    });
}

// Ancho que ocupa `segmented` con estas opciones en una sola fila, para saber si cabe
pub fn segmented_width(ui: &egui::Ui, labels: &[&str]) -> f32 {
    let padding = ui.spacing().button_padding.x * 2.0;
    labels
        .iter()
        .map(|label| {
            let text = ui.painter().layout_no_wrap((*label).to_owned(), theme::semibold_font(size::CAPTION), color::FOREGROUND);
            text.size().x + padding
        })
        .sum()
}

// Etiqueta de categoria: borde y texto en el color de datos, siempre con su nombre
pub fn tier_chip(ui: &mut egui::Ui, text: &str, tier_color: Color32) {
    egui::Frame::NONE
        .stroke(Stroke::new(1.0, tier_color))
        .corner_radius(RADIUS_SM)
        .inner_margin(Margin::symmetric(space::S1_5 as i8, 1))
        .show(ui, |ui| {
            ui.label(theme::label(text).color(tier_color));
        });
}

// Etiqueta de estado solida (texto -foreground sobre el color de estado)
pub fn status_tag(ui: &mut egui::Ui, text: &str, fill: Color32, foreground: Color32) {
    egui::Frame::NONE
        .fill(fill)
        .corner_radius(RADIUS_SM)
        .inner_margin(Margin::symmetric(space::S1_5 as i8, 1))
        .show(ui, |ui| {
            ui.label(theme::label(text).color(foreground));
        });
}

pub fn paint_status_tag(
    painter: &Painter,
    anchor: Pos2,
    align: Align2,
    text: &str,
    fill: Color32,
    foreground: Color32,
) -> Rect {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        theme::semibold_font(size::CAPTION),
        foreground,
    );
    let tag_size = galley.size() + Vec2::new(space::S1_5 * 2.0, space::S0_5);
    let tag_rect = align.anchor_size(anchor, tag_size);
    painter.rect_filled(tag_rect, RADIUS_SM, fill);
    painter.galley(
        tag_rect.center() - galley.size() * 0.5,
        galley,
        foreground,
    );
    tag_rect
}

pub fn status_dot(ui: &mut egui::Ui, dot_color: Color32) {
    let diameter = STATUS_DOT_RADIUS * 2.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), STATUS_DOT_RADIUS, dot_color);
}

// Tarjeta de seccion: superficie card, borde decorativo y titulo h4
pub fn section_card(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(space::S3 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::h4(title));
            ui.add_space(space::S2);
            content(ui);
        });
}

// Medidor de oro: cuanto del costo restante cubre el oro actual
pub fn gold_meter(ui: &mut egui::Ui, remaining: u32, current_gold: u32) {
    let affordable = current_gold >= remaining;
    let ratio = if remaining == 0 {
        1.0
    } else {
        (current_gold as f32 / remaining as f32).clamp(0.0, 1.0)
    };

    ui.horizontal(|ui| {
        if affordable {
            ui.label(theme::strong(tr("Te alcanza", "You can afford it"), size::BODY).color(color::SUCCESS));
            ui.label(theme::caption(trf!(
                "te sobran {} de oro",
                "{} gold to spare",
                theme::format_gold(current_gold - remaining)
            )));
        } else {
            ui.label(theme::body(tr("Te faltan", "You need")));
            ui.label(theme::number(theme::format_gold(remaining - current_gold), size::BODY));
            ui.label(theme::body(tr("de oro", "more gold")));
        }
    });

    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, METER_HEIGHT), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, RADIUS_SM, color::MUTED);
    let fill_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width() * ratio, rect.height()));
    painter.rect_filled(
        fill_rect,
        RADIUS_SM,
        if affordable { color::SUCCESS } else { color::PRIMARY },
    );
    ui.add_space(space::S0_5);
    ui.label(theme::caption(trf!(
        "Tienes {} de {} de oro",
        "You have {} of {} gold",
        theme::format_gold(current_gold),
        theme::format_gold(remaining)
    )));
}

// Zona para arrastrar una ventana sin decoraciones. Debe registrarse ANTES que los botones
// que quedan encima: en egui, una zona de solo-arrastre que queda arriba anula los clics de abajo
pub fn window_drag_area(ui: &mut egui::Ui, area: Rect, id_salt: impl egui::AsIdSalt) {
    let drag = ui.interact(area, ui.scope_id().with(id_salt), Sense::drag());
    if drag.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if drag.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

// Franja superior arrastrable del alto indicado
pub fn window_drag_strip(ui: &mut egui::Ui, id_salt: impl egui::AsIdSalt, height: f32) {
    let strip = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), height));
    window_drag_area(ui, strip, id_salt);
}

// Agarre para cambiar el tamano de una ventana sin decoraciones. `corner` es la esquina inferior
// derecha de la ventana, tomada antes de dibujar el contenido: si este no cabe, el area del `ui`
// crece y el agarre quedaria fuera de la ventana
pub fn window_resize_grip(ui: &mut egui::Ui, id_salt: impl egui::AsIdSalt, corner: Pos2) {
    let grip = Rect::from_min_max(corner - Vec2::splat(RESIZE_GRIP_SIZE), corner);
    let resp = ui.interact(grip, ui.scope_id().with(id_salt), Sense::drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
    }
    if resp.drag_started() {
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::BeginResize(egui::ResizeDirection::SouthEast));
    }
    let stroke = Stroke::new(1.5, if resp.hovered() { color::FOREGROUND } else { color::INPUT });
    let painter = ui.painter();
    for step in 1..=3 {
        let offset = step as f32 * RESIZE_GRIP_SIZE / 4.0;
        painter.line_segment([corner - Vec2::new(offset, 0.0), corner - Vec2::new(0.0, offset)], stroke);
    }
}

// Cursor de mano y anillo de foco para celdas pintadas a mano
pub fn decorate_interactive(ui: &egui::Ui, rect: Rect, response: &Response) {
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    theme::paint_focus_ring(ui.painter(), rect, response);
}

pub fn paint_progress_bar(painter: &Painter, rect: Rect, ratio: f32, fill: Color32) {
    painter.rect_filled(rect, 0.0, color::ICON_BASE);
    let fill_rect = Rect::from_min_size(
        rect.min,
        Vec2::new(rect.width() * ratio.clamp(0.0, 1.0), rect.height()),
    );
    painter.rect_filled(fill_rect, 0.0, fill);
}
