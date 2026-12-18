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

// Pestanas: un solo componente para cambiar de vista o elegir una opcion entre pocas
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabStyle {
    // Navegacion entre las vistas principales: la activa lleva un subrayado con el acento
    Line,
    // Cambios dentro de una vista y grupos de opciones: un riel con la activa en relieve.
    // Sin acento: asi el oro queda para la navegacion principal y la seleccion de la vista
    Segmented,
}

const TAB_PADDING_X: f32 = space::S3;
// El riel y la pestana activa se distinguen por superficie y contorno, no solo por color
const TAB_TRACK_PADDING: f32 = space::S0_5;
const TAB_SEGMENT_HEIGHT: f32 = size::CONTROL_HEIGHT - TAB_TRACK_PADDING * 2.0;
const TAB_ROW_GAP: f32 = space::S0_5;
const TAB_LINE_HEIGHT: f32 = size::CONTROL_HEIGHT + space::S1;
const TAB_LINE_GAP: f32 = space::S1;
const TAB_UNDERLINE_HEIGHT: f32 = 2.0;

impl TabStyle {
    fn font(self) -> FontId {
        match self {
            TabStyle::Line => theme::semibold_font(size::BODY_SM),
            TabStyle::Segmented => theme::semibold_font(size::CAPTION),
        }
    }

    fn item_height(self) -> f32 {
        match self {
            TabStyle::Line => TAB_LINE_HEIGHT,
            TabStyle::Segmented => TAB_SEGMENT_HEIGHT,
        }
    }

    // Espacio entre pestanas de una fila, y margen del conjunto
    fn gap(self) -> f32 {
        match self {
            TabStyle::Line => TAB_LINE_GAP,
            TabStyle::Segmented => 0.0,
        }
    }

    fn outer_padding(self) -> f32 {
        match self {
            TabStyle::Line => 0.0,
            TabStyle::Segmented => TAB_TRACK_PADDING,
        }
    }
}

fn tab_widths(ui: &egui::Ui, style: TabStyle, labels: &[&str]) -> Vec<f32> {
    labels
        .iter()
        .map(|label| {
            let text = ui.painter().layout_no_wrap((*label).to_owned(), style.font(), color::FOREGROUND);
            text.size().x + TAB_PADDING_X * 2.0
        })
        .collect()
}

// Ancho que ocupa `tabs` con estas opciones en una sola fila, para saber si cabe
pub fn tabs_width(ui: &egui::Ui, style: TabStyle, labels: &[&str]) -> f32 {
    let widths = tab_widths(ui, style, labels);
    let gaps = style.gap() * widths.len().saturating_sub(1) as f32;
    widths.iter().sum::<f32>() + gaps + style.outer_padding() * 2.0
}

// Las opciones van siempre en el orden recibido, de izquierda a derecha. Si no caben en el
// ancho disponible pasan a otra fila dentro del mismo riel (rutas con nombres largos)
pub fn tabs<T: PartialEq + Copy>(ui: &mut egui::Ui, style: TabStyle, options: &[(&str, T)], current: &mut T) {
    let labels: Vec<&str> = options.iter().map(|(label, _)| *label).collect();
    let widths = tab_widths(ui, style, &labels);
    let padding = style.outer_padding();
    let gap = style.gap();
    let item_h = style.item_height();

    // Reparto en filas segun el ancho disponible
    let room = (ui.available_width() - padding * 2.0).max(0.0);
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut row_w = 0.0;
    for (index, width) in widths.iter().enumerate() {
        let needed = if row_w == 0.0 { *width } else { row_w + gap + width };
        if needed > room && row_w > 0.0 {
            rows.push(Vec::new());
            row_w = *width;
        } else {
            row_w = needed;
        }
        if let Some(row) = rows.last_mut() {
            row.push(index);
        }
    }
    let row_width = |row: &[usize]| row.iter().map(|i| widths[*i]).sum::<f32>() + gap * row.len().saturating_sub(1) as f32;
    let content_w = rows.iter().map(|row| row_width(row)).fold(0.0, f32::max);
    let total = Vec2::new(
        content_w + padding * 2.0,
        rows.len() as f32 * item_h + rows.len().saturating_sub(1) as f32 * TAB_ROW_GAP + padding * 2.0,
    );

    let (rect, group) = ui.allocate_exact_size(total, Sense::hover());
    if style == TabStyle::Segmented {
        ui.painter().rect(rect, RADIUS, color::MUTED, Stroke::new(1.0, color::BORDER), egui::StrokeKind::Inside);
    }

    let mut top = rect.top() + padding;
    for row in &rows {
        let mut left = rect.left() + padding;
        for &index in row {
            let (label, value) = options[index];
            let item = Rect::from_min_size(Pos2::new(left, top), Vec2::new(widths[index], item_h));
            left += widths[index] + gap;

            let response = ui.interact(item, group.id.with(index), Sense::click());
            let active = *current == value;
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, active, label));
            if response.clicked() {
                *current = value;
            }
            decorate_interactive(ui, item, &response);

            let painter = ui.painter();
            let text_color = if active || response.hovered() { color::FOREGROUND } else { color::MUTED_FOREGROUND };
            match style {
                TabStyle::Segmented => {
                    if active {
                        painter.rect(item, RADIUS_SM, color::BACKGROUND, Stroke::new(1.0, color::INPUT), egui::StrokeKind::Inside);
                    } else if response.hovered() {
                        painter.rect_filled(item, RADIUS_SM, color::ACCENT);
                    }
                }
                TabStyle::Line => {
                    if response.hovered() && !active {
                        painter.rect_filled(item, RADIUS, color::ACCENT);
                    }
                    if active {
                        let underline = Rect::from_min_max(
                            Pos2::new(item.left() + TAB_PADDING_X * 0.5, item.bottom() - TAB_UNDERLINE_HEIGHT),
                            Pos2::new(item.right() - TAB_PADDING_X * 0.5, item.bottom()),
                        );
                        painter.rect_filled(underline, 1.0, color::PRIMARY);
                    }
                }
            }
            painter.text(item.center(), Align2::CENTER_CENTER, label, style.font(), text_color);
        }
        top += item_h + TAB_ROW_GAP;
    }
}

const SEARCH_ICON_SLOT_W: f32 = 26.0;
const SEARCH_ICON_RADIUS: f32 = 4.5;
const SEARCH_ICON_STROKE: f32 = 1.5;
// Zona de clic del boton para borrar: 24 px, aunque la cruz sea mas chica
const SEARCH_CLEAR_SIZE: f32 = 24.0;
const SEARCH_CLEAR_CROSS: f32 = 4.0;

// Buscador: lupa, texto y un boton para borrar que aparece cuando hay algo escrito. Lo que se
// escribe se compara con `normalize_query` contra claves hechas con `fold_for_search`: sirve el
// nombre en espanol o en ingles, sin importar mayusculas ni acentos
pub fn search_field(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(SEARCH_ICON_SLOT_W * 2.0), size::CONTROL_HEIGHT), Sense::hover());
    let background = ui.painter().add(egui::Shape::Noop);

    let clear_w = if text.is_empty() { 0.0 } else { SEARCH_CLEAR_SIZE };
    let text_rect = Rect::from_min_max(
        Pos2::new(rect.left() + SEARCH_ICON_SLOT_W, rect.top()),
        Pos2::new(rect.right() - clear_w - space::S1, rect.bottom()),
    );
    // El texto va centrado en alto dentro del campo
    let response = ui.put(
        text_rect,
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .frame(egui::Frame::NONE)
            .margin(Margin::ZERO)
            .align(Align2::LEFT_CENTER)
            .min_size(text_rect.size())
            .desired_width(text_rect.width()),
    );

    let focused = response.has_focus();
    let border = if focused {
        Stroke::new(theme::FOCUS_RING_WIDTH, color::PRIMARY)
    } else {
        Stroke::new(1.0, color::INPUT)
    };
    ui.painter().set(
        background,
        egui::epaint::RectShape::new(rect, RADIUS, color::BACKGROUND, border, egui::StrokeKind::Inside),
    );

    // Lupa
    let painter = ui.painter();
    let icon_color = if focused { color::FOREGROUND } else { color::MUTED_FOREGROUND };
    let glass = Pos2::new(rect.left() + SEARCH_ICON_SLOT_W * 0.5, rect.center().y - 1.0);
    let icon_stroke = Stroke::new(SEARCH_ICON_STROKE, icon_color);
    painter.circle_stroke(glass, SEARCH_ICON_RADIUS, icon_stroke);
    let handle = Vec2::splat(SEARCH_ICON_RADIUS * std::f32::consts::FRAC_1_SQRT_2);
    painter.line_segment([glass + handle, glass + handle + Vec2::splat(3.5)], icon_stroke);

    if !text.is_empty() {
        let clear_rect = Rect::from_center_size(
            Pos2::new(rect.right() - SEARCH_CLEAR_SIZE * 0.5 - space::S0_5, rect.center().y),
            Vec2::splat(SEARCH_CLEAR_SIZE),
        );
        let clear_label = tr("Borrar búsqueda", "Clear search");
        let clear = ui.interact(clear_rect, response.id.with("clear"), Sense::click());
        clear.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, clear_label));
        decorate_interactive(ui, clear_rect, &clear);
        let painter = ui.painter();
        if clear.hovered() {
            painter.rect_filled(clear_rect.shrink(2.0), RADIUS_SM, color::ACCENT);
        }
        let cross_color = if clear.hovered() { color::FOREGROUND } else { color::MUTED_FOREGROUND };
        let cross = Stroke::new(SEARCH_ICON_STROKE, cross_color);
        let c = clear_rect.center();
        let d = SEARCH_CLEAR_CROSS;
        painter.line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], cross);
        painter.line_segment([c + Vec2::new(-d, d), c + Vec2::new(d, -d)], cross);
        if clear.clicked() {
            text.clear();
            response.request_focus();
        }
        clear.on_hover_text(clear_label);
    }
    response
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
