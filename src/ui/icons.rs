use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, Stroke, TextureHandle, Vec2};
use image::ImageFormat;
use log::warn;

use crate::models::MidwayDataset;
use crate::i18n::tr;
use crate::ui::theme::{self, RADIUS_SM, color, size};

pub struct IconCache {
    // Carpeta de datos de la app; las rutas del dataset son relativas a ella
    root: PathBuf,
    textures: HashMap<String, Option<TextureHandle>>,
}

impl IconCache {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            textures: HashMap::new(),
        }
    }

    // Precarga todos los iconos en el contexto raiz antes de abrir viewports hijos
    // para garantizar que egui-wgpu aloque todas las texturas en el primer frame del viewport raiz.
    pub fn preload_dataset(&mut self, ctx: &egui::Context, dataset: &MidwayDataset) {
        if let Some(recipe) = dataset.recipe_icon_path.as_deref() {
            let _ = self.get(ctx, Some(recipe));
        }
        for hero in dataset.heroes.values() {
            let _ = self.get(ctx, hero.icon_path.as_deref());
        }
        for item in dataset.items.values() {
            let _ = self.get(ctx, item.icon_path.as_deref());
            for route in &item.recipes {
                let _ = self.get(ctx, route.icon_path.as_deref());
            }
        }
        for souvenir in dataset.souvenirs.values() {
            let _ = self.get(ctx, souvenir.icon_path.as_deref());
        }
        for event_item in dataset.event_items.values() {
            let _ = self.get(ctx, event_item.icon_path.as_deref());
        }
    }

    pub fn get(&mut self, ctx: &egui::Context, rel_path: Option<&str>) -> Option<&TextureHandle> {
        let path_str = rel_path?;
        if !self.textures.contains_key(path_str) {
            let loaded = load_png_texture(ctx, &self.root.join(path_str), path_str);
            self.textures.insert(path_str.to_string(), loaded);
        }
        self.textures.get(path_str).and_then(Option::as_ref)
    }
}

// Alto minimo para escribir "Sin imagen" en dos lineas de 12 px; debajo van las iniciales
const MISSING_LABEL_MIN_HEIGHT: f32 = 32.0;

pub struct IconFrame {
    pub border: Color32,
    pub border_width: f32,
    // Los items no armables se atenuan en la imagen; el texto conserva su contraste
    pub dimmed: bool,
}

impl IconFrame {
    pub fn new(border: Color32) -> Self {
        Self {
            border,
            border_width: 1.0,
            dimmed: false,
        }
    }

    pub fn width(mut self, border_width: f32) -> Self {
        self.border_width = border_width;
        self
    }

    pub fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }
}

// Icono sobre base opaca con borde plano (color de categoria o de estado)
pub fn paint_framed_icon(
    painter: &egui::Painter,
    rect: Rect,
    texture: Option<&TextureHandle>,
    fallback_label: &str,
    frame: &IconFrame,
) {
    painter.rect_filled(rect, RADIUS_SM, color::ICON_BASE);

    if let Some(tex) = texture {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let tint = if frame.dimmed {
            color::ICON_DIMMED
        } else {
            Color32::WHITE
        };
        painter.image(tex.id(), rect.shrink(frame.border_width), uv, tint);
    } else if rect.height() >= MISSING_LABEL_MIN_HEIGHT {
        // Valve no publica arte para algunos items del evento: se declara en vez de inventarlo
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            tr("Sin\nimagen", "No\nimage"),
            theme::regular_font(size::CAPTION),
            color::MUTED_FOREGROUND,
        );
    } else {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            extract_initials(fallback_label),
            theme::semibold_font(size::CAPTION),
            color::MUTED_FOREGROUND,
        );
    }

    if frame.border_width > 0.0 {
        painter.rect_stroke(
            rect,
            RADIUS_SM,
            Stroke::new(frame.border_width, frame.border),
            egui::StrokeKind::Inside,
        );
    }
}

pub fn draw_icon_widget(
    ui: &mut egui::Ui,
    icons: &mut IconCache,
    rel_path: Option<&str>,
    fallback_label: &str,
    icon_size: Vec2,
    frame: &IconFrame,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(icon_size, egui::Sense::hover());
    let ctx = ui.ctx().clone();
    let tex = icons.get(&ctx, rel_path);
    paint_framed_icon(ui.painter(), rect, tex, fallback_label, frame);
    response
}

fn load_png_texture(ctx: &egui::Context, file_path: &std::path::Path, rel_path: &str) -> Option<TextureHandle> {
    if !file_path.is_file() {
        warn!("Icono no encontrado: {}", file_path.display());
        return None;
    }
    let bytes = fs::read(file_path)
        .inspect_err(|err| warn!("No se pudo leer {}: {err}", file_path.display()))
        .ok()?;
    let dyn_img = image::load_from_memory_with_format(&bytes, ImageFormat::Png)
        .inspect_err(|err| warn!("PNG invalido en {}: {err}", file_path.display()))
        .ok()?;
    let rgba = dyn_img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color_image = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(rel_path, color_image, egui::TextureOptions::LINEAR))
}


fn extract_initials(label: &str) -> String {
    let initials: String = label
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect();
    if initials.is_empty() {
        "??".to_string()
    } else {
        initials.to_uppercase()
    }
}
