//! Tokens de diseño del sistema kleis (Neutral, modo oscuro) traducidos a egui.
//! El acento único es el oro "antique" del evento; ver `design/brief.md`.

use std::sync::{Arc, OnceLock};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Rect,
    Response, RichText, Stroke, TextStyle,
};

use crate::models::{ItemCategory, ItemEntry};
use crate::i18n::tr;

pub mod color {
    use eframe::egui::Color32;

    // Superficies: en oscuro la elevacion aclara (background < card < popover)
    pub const BACKGROUND: Color32 = Color32::from_rgb(0x0e, 0x11, 0x16);
    pub const SIDEBAR: Color32 = Color32::from_rgb(0x12, 0x16, 0x1c);
    pub const CARD: Color32 = Color32::from_rgb(0x15, 0x1a, 0x21);
    pub const POPOVER: Color32 = Color32::from_rgb(0x1a, 0x20, 0x29);
    pub const MUTED: Color32 = Color32::from_rgb(0x1c, 0x22, 0x2b);
    pub const SECONDARY: Color32 = Color32::from_rgb(0x21, 0x28, 0x33);
    pub const ACCENT: Color32 = Color32::from_rgb(0x24, 0x2b, 0x36);

    pub const FOREGROUND: Color32 = Color32::from_rgb(0xe5, 0xe8, 0xed);
    pub const MUTED_FOREGROUND: Color32 = Color32::from_rgb(0x9a, 0xa3, 0xb1);

    pub const BORDER: Color32 = Color32::from_rgb(0x2b, 0x33, 0x3e);
    pub const INPUT: Color32 = Color32::from_rgb(0x68, 0x72, 0x84);

    // Acento de marca: oro antique del evento (8.6:1 sobre background, verificado con check-contrast)
    pub const PRIMARY: Color32 = Color32::from_rgb(0xd6, 0xa8, 0x56);
    pub const PRIMARY_FOREGROUND: Color32 = Color32::from_rgb(0x1a, 0x13, 0x05);

    pub const SUCCESS: Color32 = Color32::from_rgb(0x4c, 0xbb, 0x85);
    pub const SUCCESS_FOREGROUND: Color32 = Color32::from_rgb(0x04, 0x15, 0x0c);
    pub const DESTRUCTIVE: Color32 = Color32::from_rgb(0xf2, 0x72, 0x6a);
    pub const DESTRUCTIVE_FOREGROUND: Color32 = Color32::from_rgb(0x1c, 0x07, 0x06);
    pub const INFO: Color32 = Color32::from_rgb(0x55, 0xb3, 0xd6);
    pub const INFO_FOREGROUND: Color32 = Color32::from_rgb(0x04, 0x12, 0x18);

    // Paleta de graficos de Neutral, usada solo para codificar la categoria de item
    pub const CHART_1: Color32 = Color32::from_rgb(0x7a, 0xa4, 0xec);
    pub const CHART_2: Color32 = Color32::from_rgb(0xf5, 0xb0, 0x66);
    pub const CHART_3: Color32 = Color32::from_rgb(0xc3, 0xd6, 0xf7);
    pub const CHART_4: Color32 = Color32::from_rgb(0x2f, 0x98, 0x88);

    // Base opaca detras de iconos y conectores sobre el juego
    pub const ICON_BASE: Color32 = Color32::from_rgb(0x0a, 0x0c, 0x10);
    // Tinte para iconos de items no armables (no aplica a texto)
    pub const ICON_DIMMED: Color32 = Color32::from_rgb(0x78, 0x7e, 0x88);
}

pub mod space {
    // Escala de 4 px
    pub const S0_5: f32 = 2.0;
    pub const S1: f32 = 4.0;
    pub const S1_5: f32 = 6.0;
    pub const S2: f32 = 8.0;
    pub const S3: f32 = 12.0;
    pub const S4: f32 = 16.0;
    pub const S6: f32 = 24.0;
}

pub mod size {
    // Escala tipografica de Neutral (px)
    pub const H3: f32 = 18.0;
    pub const H4: f32 = 16.0;
    pub const BODY: f32 = 14.0;
    pub const BODY_SM: f32 = 13.0;
    pub const CAPTION: f32 = 12.0;
    pub const CONTROL_HEIGHT: f32 = 28.0;
}

pub const RADIUS: CornerRadius = CornerRadius::same(4);
pub const RADIUS_SM: CornerRadius = CornerRadius::same(2);
pub const FOCUS_RING_WIDTH: f32 = 2.0;
pub const FOCUS_RING_OFFSET: f32 = 2.0;
const SCROLL_HANDLE_REST_OPACITY: f32 = 0.45;
const SCROLL_HANDLE_HOVER_OPACITY: f32 = 0.7;

const FAMILY_SEMIBOLD: &str = "geist-semibold";
const FONT_REGULAR: &str = "Geist-Regular";
const FONT_SEMIBOLD: &str = "Geist-SemiBold";
const FONT_MONO: &str = "GeistMono-Medium";

const STYLE_BODY_SM: &str = "body-sm";
const STYLE_H4: &str = "h4";

pub fn semibold_family() -> FontFamily {
    FontFamily::Name(FAMILY_SEMIBOLD.into())
}

pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    install_style(ctx);
}

// Icono propio de la app, incluido en el ejecutable
const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/icon/icon_small.png");

fn app_icon_pixels() -> image::RgbaImage {
    image::load_from_memory_with_format(APP_ICON_PNG, image::ImageFormat::Png)
        .expect("el icono incluido en el ejecutable es un PNG valido")
        .to_rgba8()
}

// Icono de las ventanas y de la barra de tareas
pub fn app_icon() -> Arc<egui::IconData> {
    static ICON: OnceLock<Arc<egui::IconData>> = OnceLock::new();
    Arc::clone(ICON.get_or_init(|| {
        let pixels = app_icon_pixels();
        let (width, height) = pixels.dimensions();
        Arc::new(egui::IconData { rgba: pixels.into_raw(), width, height })
    }))
}

// El mismo icono como textura para la interfaz; con mipmaps para que se vea nitido en chico
pub fn app_logo_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let pixels = app_icon_pixels();
    let size = [pixels.width() as usize, pixels.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, pixels.as_raw());
    let options = egui::TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..egui::TextureOptions::LINEAR
    };
    ctx.load_texture("app_logo", image, options)
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let embedded: [(&str, &'static [u8]); 3] = [
        (FONT_REGULAR, include_bytes!("../../assets/fonts/Geist-Regular.ttf")),
        (FONT_SEMIBOLD, include_bytes!("../../assets/fonts/Geist-SemiBold.ttf")),
        (FONT_MONO, include_bytes!("../../assets/fonts/GeistMono-Medium.ttf")),
    ];
    for (name, bytes) in embedded {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }

    // Geist primero; las fuentes por defecto de egui quedan como respaldo de glifos
    let defaults_prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let defaults_mono = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    let with_fallback = |primary: &str, fallback: &[String]| {
        let mut list = vec![primary.to_owned()];
        list.extend(fallback.iter().cloned());
        list
    };
    fonts.families.insert(
        FontFamily::Proportional,
        with_fallback(FONT_REGULAR, &defaults_prop),
    );
    fonts
        .families
        .insert(semibold_family(), with_fallback(FONT_SEMIBOLD, &defaults_prop));
    fonts
        .families
        .insert(FontFamily::Monospace, with_fallback(FONT_MONO, &defaults_mono));

    ctx.set_fonts(fonts);
}

fn install_style(ctx: &egui::Context) {
    use color::*;

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = POPOVER;
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = RADIUS;
    visuals.menu_corner_radius = RADIUS;
    visuals.extreme_bg_color = BACKGROUND;
    visuals.text_edit_bg_color = Some(BACKGROUND);
    visuals.faint_bg_color = CARD;
    visuals.override_text_color = None;
    visuals.hyperlink_color = PRIMARY;
    visuals.warn_fg_color = color::CHART_2;
    visuals.error_fg_color = DESTRUCTIVE;
    visuals.slider_trailing_fill = true;
    // Mano de clic sobre todo control; se impone al cursor de mover de las barras de arrastre
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = CARD;
    widgets.noninteractive.weak_bg_fill = CARD;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, FOREGROUND);
    widgets.noninteractive.corner_radius = RADIUS;

    widgets.inactive.bg_fill = SECONDARY;
    widgets.inactive.weak_bg_fill = SECONDARY;
    widgets.inactive.bg_stroke = Stroke::new(1.0, INPUT);
    widgets.inactive.fg_stroke = Stroke::new(1.0, FOREGROUND);
    widgets.inactive.corner_radius = RADIUS;

    widgets.hovered.bg_fill = ACCENT;
    widgets.hovered.weak_bg_fill = ACCENT;
    widgets.hovered.bg_stroke = Stroke::new(1.0, MUTED_FOREGROUND);
    widgets.hovered.fg_stroke = Stroke::new(1.5, FOREGROUND);
    widgets.hovered.corner_radius = RADIUS;
    widgets.hovered.expansion = 0.0;

    // egui usa "active" tambien para el foco de teclado: anillo solido de 2 px en el acento
    widgets.active.bg_fill = ACCENT;
    widgets.active.weak_bg_fill = ACCENT;
    widgets.active.bg_stroke = Stroke::new(FOCUS_RING_WIDTH, PRIMARY);
    widgets.active.fg_stroke = Stroke::new(1.5, FOREGROUND);
    widgets.active.corner_radius = RADIUS;
    widgets.active.expansion = 0.0;

    widgets.open = widgets.active;

    visuals.selection.bg_fill = PRIMARY.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.5, PRIMARY);

    // Solo modo oscuro: se fija para que egui no siga el tema claro del sistema
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(size::H3, semibold_family())),
            (
                TextStyle::Name(STYLE_H4.into()),
                FontId::new(size::H4, semibold_family()),
            ),
            (TextStyle::Body, FontId::proportional(size::BODY)),
            (
                TextStyle::Name(STYLE_BODY_SM.into()),
                FontId::proportional(size::BODY_SM),
            ),
            (TextStyle::Button, FontId::new(size::BODY_SM, semibold_family())),
            (TextStyle::Small, FontId::proportional(size::CAPTION)),
            (TextStyle::Monospace, FontId::monospace(size::BODY_SM)),
        ]
        .into();

        style.spacing.item_spacing = egui::vec2(space::S2, space::S1_5);
        style.spacing.button_padding = egui::vec2(space::S3, space::S1);
        style.spacing.interact_size.y = size::CONTROL_HEIGHT;
        // Barra fina con pista transparente; el pulgar es FOREGROUND atenuado, lo que da
        // aprox. el token scrollbar (#6f7a8c, 3:1) en reposo y scrollbar-hover al interactuar
        let mut scroll = egui::style::ScrollStyle::thin();
        scroll.foreground_color = true;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.0;
        scroll.interact_background_opacity = 0.0;
        scroll.dormant_handle_opacity = SCROLL_HANDLE_REST_OPACITY;
        scroll.active_handle_opacity = SCROLL_HANDLE_REST_OPACITY;
        scroll.interact_handle_opacity = SCROLL_HANDLE_HOVER_OPACITY;
        style.spacing.scroll = scroll;
        style.visuals.panel_fill = BACKGROUND;
    });
}

// ---- Texto: helpers con la escala tipografica ----

pub fn h3(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(semibold_family())
        .size(size::H3)
        .color(color::FOREGROUND)
}

pub fn h4(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(semibold_family())
        .size(size::H4)
        .color(color::FOREGROUND)
}

pub fn body(text: impl Into<String>) -> RichText {
    RichText::new(text).size(size::BODY).color(color::FOREGROUND)
}

pub fn body_sm(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .size(size::BODY_SM)
        .color(color::FOREGROUND)
}

pub fn caption(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .size(size::CAPTION)
        .color(color::MUTED_FOREGROUND)
}

// Etiqueta de seccion o de estado: 12 px semibold
pub fn label(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(semibold_family())
        .size(size::CAPTION)
        .color(color::MUTED_FOREGROUND)
}

pub fn strong(text: impl Into<String>, px: f32) -> RichText {
    RichText::new(text)
        .family(semibold_family())
        .size(px)
        .color(color::FOREGROUND)
}

// Cifras de ancho fijo (Geist Mono) para que los costos no "bailen"
pub fn number(text: impl Into<String>, px: f32) -> RichText {
    RichText::new(text)
        .family(FontFamily::Monospace)
        .size(px)
        .color(color::FOREGROUND)
}

pub fn semibold_font(px: f32) -> FontId {
    FontId::new(px, semibold_family())
}

pub fn regular_font(px: f32) -> FontId {
    FontId::proportional(px)
}

pub fn mono_font(px: f32) -> FontId {
    FontId::monospace(px)
}

// Separador de miles segun el idioma: es-CL 12.500, en 12,500
pub fn format_gold(value: u32) -> String {
    let separator = if crate::i18n::is_english() { ',' } else { '.' };
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (digits.len() - idx).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(ch);
    }
    out
}

// ---- Categorias de item: color de datos + nombre ----

pub fn item_tier_label(item: &ItemEntry) -> &'static str {
    match item.category {
        ItemCategory::Antique => "Antique",
        ItemCategory::PoolItem => tr("T3 Mercado", "T3 Market"),
        ItemCategory::Relic => tr("Reliquia", "Relic"),
        ItemCategory::SimpleItem | ItemCategory::Component => {
            if item.recipes.is_empty() {
                tr("T1 Componente", "T1 Component")
            } else {
                tr("T2 Simple", "T2 Simple")
            }
        }
    }
}

pub fn item_tier_color(item: &ItemEntry) -> Color32 {
    match item.category {
        ItemCategory::Antique => color::CHART_2,
        ItemCategory::PoolItem => color::CHART_1,
        ItemCategory::Relic => color::CHART_4,
        ItemCategory::SimpleItem | ItemCategory::Component => {
            if item.recipes.is_empty() {
                color::MUTED_FOREGROUND
            } else {
                color::CHART_3
            }
        }
    }
}

// ---- Primitivas de pintura compartidas ----

pub fn paint_focus_ring(painter: &Painter, rect: Rect, response: &Response) {
    if response.has_focus() {
        painter.rect_stroke(
            rect.expand(FOCUS_RING_OFFSET),
            RADIUS,
            Stroke::new(FOCUS_RING_WIDTH, color::PRIMARY),
            egui::StrokeKind::Outside,
        );
    }
}

// Moneda de oro: disco del acento con borde oscuro (vocabulario del juego, sin emoji)
pub fn paint_coin(painter: &Painter, center: egui::Pos2, radius: f32) {
    painter.circle_filled(center, radius, color::PRIMARY);
    painter.circle_stroke(center, radius, Stroke::new(1.0, color::PRIMARY_FOREGROUND));
}

pub fn coin_label(ui: &mut egui::Ui, value: u32, px: f32, text_color: Color32) {
    let radius = (px * 0.3).round();
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(radius * 2.0 + 2.0, px),
        egui::Sense::hover(),
    );
    paint_coin(ui.painter(), rect.center(), radius);
    ui.label(number(format_gold(value), px).color(text_color));
}
