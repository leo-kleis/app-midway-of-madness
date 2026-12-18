//! Vista "Checklist": heroes con los que ganaste y Recuerdos conseguidos. Se marcan solos con
//! las victorias del historial y se pueden marcar o desmarcar a mano.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use eframe::egui::{self, Align2, Margin, Pos2, Rect, Sense, Stroke, Vec2};

use crate::history::{MatchRecord, MatchResult};
use crate::i18n::tr;
use crate::models::MidwayDataset;
use crate::tree::{find_hero_by_internal_name, normalize_query};
use crate::trf;
use crate::ui::icons::{IconFrame, paint_framed_icon};
use crate::ui::matches::souvenir_for_modifier;
use crate::ui::theme::{self, RADIUS, color, size, space};
use crate::souvenir_scan::{CollectionScan, UnknownDisc, scan_collection, scan_image, souvenir_icons};
use crate::ui::updates::take;
use crate::ui::widgets::{TabStyle, decorate_interactive, paint_truncated, search_field, secondary_button, tabs};
use crate::ui::{ChecklistFilter, ChecklistTab, MidwayApp};

const CARD_MIN_W: f32 = 128.0;
const CARD_GAP: f32 = 8.0;
const HERO_ICON_RATIO: f32 = 9.0 / 16.0;
// Iconos de item/Recuerdo de Dota (88x64)
const SOUVENIR_ICON_RATIO: f32 = 64.0 / 88.0;
const NAME_H: f32 = 20.0;
const SOURCE_H: f32 = 16.0;
const CHECK_RADIUS: f32 = 9.0;
const SEARCH_W: f32 = 240.0;
// Disco sin reconocer y sus candidatos
const UNKNOWN_DISC_SIZE: f32 = 48.0;
const CANDIDATE_SIZE: Vec2 = Vec2::new(148.0, 40.0);
const CANDIDATE_ICON: Vec2 = Vec2::new(40.0, 29.0);
const CANDIDATES_PER_ROW: usize = 2;

// Disco de la captura que no se pudo identificar, con los Recuerdos mas probables
pub struct UnknownSouvenir {
    texture: egui::TextureHandle,
    candidates: Vec<String>,
}

// De donde viene la captura a analizar
enum CaptureSource {
    File(PathBuf),
    Pasted(Arc<egui::ColorImage>),
}

struct Entry {
    id: String,
    name: String,
    icon_path: Option<String>,
    // Nombre en los dos idiomas, sin mayusculas ni acentos
    search_key: String,
    // Detectado por una victoria del historial
    won: bool,
}

pub fn render_checklist_view(app: &mut MidwayApp, ui: &mut egui::Ui) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(color::BACKGROUND)
                .inner_margin(Margin::same(space::S4 as i8)),
        )
        .show(ui, |ui| {
            apply_finished_import(app, ui.ctx());
            if app.checklist_tab == ChecklistTab::Souvenirs
                && app.souvenir_import.is_none()
                && let Some(image) = pasted_image(ui)
            {
                start_import(app, ui.ctx(), CaptureSource::Pasted(image));
            }
            let entries = match app.checklist_tab {
                ChecklistTab::Heroes => hero_entries(&app.dataset, &app.matches),
                ChecklistTab::Souvenirs => souvenir_entries(&app.dataset, &app.matches),
            };
            let overrides = match app.checklist_tab {
                ChecklistTab::Heroes => app.checklist.heroes.clone(),
                ChecklistTab::Souvenirs => app.checklist.souvenirs.clone(),
            };
            let overrides = &overrides;
            let done_count = entries.iter().filter(|e| is_done(e, overrides)).count();

            ui.horizontal(|ui| {
                ui.label(theme::h3(tr("Checklist", "Checklist")));
                ui.add_space(space::S2);
                tabs(
                    ui,
                    TabStyle::Segmented,
                    &[
                        (tr("Héroes", "Heroes"), ChecklistTab::Heroes),
                        (tr("Recuerdos", "Souvenirs"), ChecklistTab::Souvenirs),
                    ],
                    &mut app.checklist_tab,
                );
                ui.add_space(space::S3);
                ui.label(theme::body_sm(trf!(
                    "{} de {} completados",
                    "{} of {} completed",
                    done_count,
                    entries.len()
                )));
            });
            ui.add_space(space::S1);
            ui.label(theme::caption(match app.checklist_tab {
                ChecklistTab::Heroes => tr(
                    "Se marca solo al ganar una partida con el héroe. Haz clic para marcar o desmarcar a mano.",
                    "Checked automatically when you win a match with the hero. Click to check or uncheck by hand.",
                ),
                ChecklistTab::Souvenirs => tr(
                    "Se marca solo si Dota informa el Recuerdo en una partida ganada, o al leer una captura de tu colección. Haz clic para marcar o desmarcar a mano.",
                    "Checked automatically if Dota reports the souvenir in a won match, or by reading a screenshot of your collection. Click to check or uncheck by hand.",
                ),
            }));
            if app.checklist_tab == ChecklistTab::Souvenirs {
                ui.add_space(space::S2);
                render_import_row(app, ui);
                render_unknown_discs(app, ui);
            }
            ui.add_space(space::S2);
            ui.horizontal(|ui| {
                tabs(
                    ui,
                    TabStyle::Segmented,
                    &[
                        (tr("Todos", "All"), ChecklistFilter::All),
                        (tr("Pendientes", "Pending"), ChecklistFilter::Pending),
                        (tr("Completados", "Completed"), ChecklistFilter::Done),
                    ],
                    &mut app.checklist_filter,
                );
                ui.add_space(space::S3);
                let hint = tr("Buscar en español o inglés", "Search in English or Spanish");
                search_field(ui, &mut app.checklist_search, hint, SEARCH_W);
            });
            ui.add_space(space::S3);

            let query = normalize_query(&app.checklist_search);
            let visible: Vec<&Entry> = entries
                .iter()
                .filter(|e| match app.checklist_filter {
                    ChecklistFilter::All => true,
                    ChecklistFilter::Pending => !is_done(e, overrides),
                    ChecklistFilter::Done => is_done(e, overrides),
                })
                .filter(|e| query.is_empty() || e.search_key.contains(&query))
                .collect();

            let ratio = match app.checklist_tab {
                ChecklistTab::Heroes => HERO_ICON_RATIO,
                ChecklistTab::Souvenirs => SOUVENIR_ICON_RATIO,
            };
            let toggled = render_grid(app, ui, &visible, ratio);
            if let Some((id, auto, now_done)) = toggled {
                let overrides = match app.checklist_tab {
                    ChecklistTab::Heroes => &mut app.checklist.heroes,
                    ChecklistTab::Souvenirs => &mut app.checklist.souvenirs,
                };
                // Si coincide con lo detectado no hace falta guardar la marca a mano
                if now_done == auto {
                    overrides.remove(&id);
                } else {
                    overrides.insert(id, now_done);
                }
            }
        });
}

// Boton para leer una captura de la coleccion de Recuerdos del juego y su resultado
fn render_import_row(app: &mut MidwayApp, ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        let running = app.souvenir_import.is_some();
        let button = secondary_button(tr("Importar captura de la colección", "Import collection screenshot"));
        if ui.add_enabled(!running, button).clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_title(tr("Elige la captura de tus Recuerdos", "Choose your souvenirs screenshot"))
                .add_filter("PNG", &["png"])
                .pick_file()
        {
            start_import(app, ui.ctx(), CaptureSource::File(path));
        }
        // Lo mismo que Ctrl+V: egui entrega la imagen del portapapeles en el proximo frame
        if ui.add_enabled(!running, secondary_button(tr("Pegar captura", "Paste screenshot"))).clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        if running {
            ui.spinner();
            ui.label(theme::caption(tr("Analizando la captura…", "Analyzing the screenshot…")));
        } else if let Some((ok, text)) = &app.souvenir_import_notice {
            let tone = if *ok { color::SUCCESS } else { color::DESTRUCTIVE };
            ui.label(theme::caption(text.as_str()).color(tone));
        } else {
            ui.label(theme::caption(tr(
                "Pega una captura (también con Ctrl+V) o impórtala como PNG. Sirve la pantalla completa con la colección de Recuerdos abierta: los que salen en color se marcan.",
                "Paste a screenshot (Ctrl+V works too) or import it as PNG. A full-screen capture with the souvenir collection open works: the ones in color get checked.",
            )));
        }
    });
}

// Imagen pegada con Ctrl+V en este frame (egui la entrega cuando el portapapeles no trae texto)
fn pasted_image(ui: &egui::Ui) -> Option<Arc<egui::ColorImage>> {
    ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::PasteImage(image) => Some(Arc::clone(image)),
            _ => None,
        })
    })
}

fn start_import(app: &mut MidwayApp, ctx: &egui::Context, source: CaptureSource) {
    let icons = souvenir_icons(&app.dataset, &app.env.data_root);
    let slot = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    let ctx = ctx.clone();
    thread::spawn(move || {
        let result = match source {
            CaptureSource::File(path) => scan_collection(&path, &icons),
            CaptureSource::Pasted(image) => pasted_to_rgb(&image).and_then(|shot| scan_image(&shot, &icons)),
        };
        if let Ok(mut guard) = out.lock() {
            *guard = Some(result);
        }
        ctx.request_repaint();
    });
    app.souvenir_import = Some(slot);
    app.souvenir_import_notice = None;
    app.souvenir_unknown.clear();
}

// egui guarda la imagen con el color multiplicado por la opacidad: si el portapapeles la entrego
// con opacidad cero, el color ya no esta y no hay nada que leer
fn pasted_to_rgb(image: &egui::ColorImage) -> Result<image::RgbImage, String> {
    let empty = || {
        tr(
            "La imagen pegada llegó vacía. Guarda la captura como PNG e impórtala con el botón.",
            "The pasted image arrived empty. Save the screenshot as PNG and import it with the button.",
        )
        .to_owned()
    };
    if image.pixels().iter().all(|pixel| pixel.a() == 0) {
        return Err(empty());
    }
    let rgb: Vec<u8> = image.pixels().iter().flat_map(|pixel| [pixel.r(), pixel.g(), pixel.b()]).collect();
    image::RgbImage::from_raw(image.width() as u32, image.height() as u32, rgb).ok_or_else(empty)
}

// Marca los Recuerdos en color de la captura y deja a la vista los discos que no se reconocieron
fn apply_finished_import(app: &mut MidwayApp, ctx: &egui::Context) {
    let Some(result) = app.souvenir_import.as_ref().and_then(take) else {
        return;
    };
    app.souvenir_import = None;
    app.souvenir_import_notice = Some(match result {
        Ok(scan) => {
            for id in &scan.obtained {
                mark_souvenir_obtained(app, id);
            }
            let summary = import_summary(&scan);
            app.souvenir_unknown = scan
                .unknown
                .into_iter()
                .enumerate()
                .map(|(index, disc)| unknown_souvenir(ctx, index, disc))
                .collect();
            (true, summary)
        }
        Err(err) => (false, err),
    });
}

fn unknown_souvenir(ctx: &egui::Context, index: usize, disc: UnknownDisc) -> UnknownSouvenir {
    let size = [disc.image.width() as usize, disc.image.height() as usize];
    let pixels = egui::ColorImage::from_rgb(size, disc.image.as_raw());
    UnknownSouvenir {
        texture: ctx.load_texture(format!("souvenir_unknown_{index}"), pixels, egui::TextureOptions::LINEAR),
        candidates: disc.candidates,
    }
}

fn mark_souvenir_obtained(app: &mut MidwayApp, id: &str) {
    set_souvenir_obtained(app, id, true);
}

// Marca o desmarca un Recuerdo del checklist, tambien desde el catalogo. Si coincide con lo
// detectado por una victoria no hace falta guardar la marca a mano
pub fn set_souvenir_obtained(app: &mut MidwayApp, id: &str, obtained: bool) {
    let won = souvenir_entries(&app.dataset, &app.matches).iter().any(|e| e.won && e.id == id);
    if obtained == won {
        app.checklist.souvenirs.remove(id);
    } else {
        app.checklist.souvenirs.insert(id.to_owned(), obtained);
    }
}

// Recuerdos obtenidos segun el checklist: detectados por una victoria o marcados a mano
pub fn obtained_souvenirs(app: &MidwayApp) -> BTreeSet<String> {
    souvenir_entries(&app.dataset, &app.matches)
        .into_iter()
        .filter(|entry| is_done(entry, &app.checklist.souvenirs))
        .map(|entry| entry.id)
        .collect()
}

fn import_summary(scan: &CollectionScan) -> String {
    let mut text = if scan.complete {
        trf!(
            "Colección completa leída: {} conseguidos marcados, {} pendientes",
            "Whole collection read: {} obtained checked, {} pending",
            scan.obtained.len(),
            scan.pending_count
        )
    } else {
        trf!(
            "Captura leída: {} conseguidos marcados, {} pendientes en la imagen",
            "Screenshot read: {} obtained checked, {} pending in the image",
            scan.obtained.len(),
            scan.pending_count
        )
    };
    if !scan.unknown.is_empty() {
        text.push_str(&trf!(", {} sin reconocer", ", {} not recognized", scan.unknown.len()));
    }
    text
}

// Discos de la captura que no se reconocieron: su imagen y los Recuerdos mas probables, para
// marcar el que corresponde con un clic
fn render_unknown_discs(app: &mut MidwayApp, ui: &mut egui::Ui) {
    if app.souvenir_unknown.is_empty() {
        return;
    }
    ui.add_space(space::S2);
    ui.label(theme::caption(tr(
        "Discos sin reconocer: elige a qué Recuerdo corresponde cada uno, o márcalo en la lista y descártalo aquí.",
        "Unrecognized discs: pick which souvenir each one is, or check it in the list and dismiss it here.",
    )));
    ui.add_space(space::S1);

    // (disco, Recuerdo elegido): None descarta el disco sin marcar nada
    let mut resolved: Option<(usize, Option<String>)> = None;
    let egui_ctx = ui.ctx().clone();
    egui::ScrollArea::horizontal().id_salt("souvenir_unknown_scroll").show(ui, |ui| {
        ui.horizontal(|ui| {
            for (index, unknown) in app.souvenir_unknown.iter().enumerate() {
                egui::Frame::NONE
                    .fill(color::CARD)
                    .stroke(Stroke::new(1.0, color::BORDER))
                    .corner_radius(RADIUS)
                    .inner_margin(Margin::same(space::S2 as i8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (disc, _) = ui.allocate_exact_size(Vec2::splat(UNKNOWN_DISC_SIZE), Sense::hover());
                            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                            ui.painter().image(unknown.texture.id(), disc, uv, egui::Color32::WHITE);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::splat(space::S1);
                                for row in unknown.candidates.chunks(CANDIDATES_PER_ROW) {
                                    ui.horizontal(|ui| {
                                        for id in row {
                                            let Some(souvenir) = app.dataset.souvenirs.get(id) else {
                                                continue;
                                            };
                                            let tex = app.icons.get(&egui_ctx, souvenir.icon_path.as_deref());
                                            if candidate_button(ui, tex, souvenir.name()) {
                                                resolved = Some((index, Some(id.clone())));
                                            }
                                        }
                                    });
                                }
                                if unknown.candidates.is_empty() {
                                    ui.label(theme::caption(tr("Sin candidatos", "No candidates")));
                                }
                                if ui.add(secondary_button(tr("Descartar", "Dismiss"))).clicked() {
                                    resolved = Some((index, None));
                                }
                            });
                        });
                    });
            }
        });
    });

    if let Some((index, chosen)) = resolved {
        if let Some(id) = chosen {
            mark_souvenir_obtained(app, &id);
        }
        app.souvenir_unknown.remove(index);
    }
}

// Recuerdo candidato: icono y nombre; devuelve si se hizo clic
fn candidate_button(ui: &mut egui::Ui, texture: Option<&egui::TextureHandle>, name: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(CANDIDATE_SIZE, Sense::click());
    let painter = ui.painter();
    painter.rect_filled(rect, RADIUS, if resp.hovered() { color::ACCENT } else { color::SECONDARY });
    painter.rect_stroke(rect, RADIUS, Stroke::new(1.0, color::INPUT), egui::StrokeKind::Inside);
    decorate_interactive(ui, rect, &resp);
    let icon_rect = Rect::from_min_size(
        Pos2::new(rect.left() + space::S1_5, rect.center().y - CANDIDATE_ICON.y * 0.5),
        CANDIDATE_ICON,
    );
    paint_framed_icon(ui.painter(), icon_rect, texture, name, &IconFrame::new(color::BORDER).width(0.0));
    let text_x = icon_rect.right() + space::S2;
    paint_truncated(
        ui.painter(),
        Pos2::new(text_x, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        theme::semibold_font(size::BODY_SM),
        color::FOREGROUND,
        rect.right() - space::S1_5 - text_x,
    );
    let clicked = resp.clicked();
    resp.on_hover_text(name);
    clicked
}

fn is_done(entry: &Entry, overrides: &BTreeMap<String, bool>) -> bool {
    overrides.get(&entry.id).copied().unwrap_or(entry.won)
}

// Devuelve (id, detectado, nuevo estado) de la tarjeta clicada
fn render_grid(app: &mut MidwayApp, ui: &mut egui::Ui, entries: &[&Entry], icon_ratio: f32) -> Option<(String, bool, bool)> {
    let overrides = match app.checklist_tab {
        ChecklistTab::Heroes => app.checklist.heroes.clone(),
        ChecklistTab::Souvenirs => app.checklist.souvenirs.clone(),
    };
    let egui_ctx = ui.ctx().clone();
    let mut toggled = None;
    egui::ScrollArea::vertical()
        .id_salt(("checklist_scroll", app.checklist_tab == ChecklistTab::Heroes))
        .auto_shrink([false, false])
        // La barra siempre ocupa su lugar: si aparece y desaparece, el ancho de las tarjetas
        // cambia, cambia el alto total y la grilla rebota entre dos tamanos
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .show(ui, |ui| {
            if entries.is_empty() {
                ui.label(theme::caption(tr("Nada que mostrar con este filtro.", "Nothing to show with this filter.")));
                return;
            }
            let avail = ui.available_width();
            let cols = (((avail + CARD_GAP) / (CARD_MIN_W + CARD_GAP)).floor() as usize).max(1);
            let card_w = (avail - CARD_GAP * (cols - 1) as f32) / cols as f32;
            let icon = Vec2::new(card_w - space::S2, (card_w - space::S2) * icon_ratio);
            let card = Vec2::new(card_w, icon.y + NAME_H + SOURCE_H + space::S2);

            for row in entries.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = CARD_GAP;
                    for entry in row {
                        let done = is_done(entry, &overrides);
                        let manual = overrides.contains_key(&entry.id);
                        let (rect, resp) = ui.allocate_exact_size(card, Sense::click());
                        let painter = ui.painter();
                        painter.rect_filled(rect, RADIUS, if resp.hovered() { color::ACCENT } else { color::CARD });
                        let border = if done { color::SUCCESS } else { color::BORDER };
                        painter.rect_stroke(rect, RADIUS, Stroke::new(1.0, border), egui::StrokeKind::Inside);
                        decorate_interactive(ui, rect, &resp);

                        let icon_rect = Rect::from_min_size(rect.min + Vec2::splat(space::S1), icon);
                        let tex = app.icons.get(&egui_ctx, entry.icon_path.as_deref());
                        // Lo pendiente va atenuado para que lo completado resalte
                        paint_framed_icon(ui.painter(), icon_rect, tex, &entry.name, &IconFrame::new(color::BORDER).width(0.0).dimmed(!done));
                        paint_check(ui.painter(), icon_rect, done);

                        paint_truncated(
                            ui.painter(),
                            Pos2::new(rect.center().x, icon_rect.bottom() + NAME_H * 0.5 + space::S0_5),
                            Align2::CENTER_CENTER,
                            &entry.name,
                            theme::semibold_font(size::BODY_SM),
                            color::FOREGROUND,
                            card_w - space::S2,
                        );
                        let source = if !done {
                            ""
                        } else if manual {
                            tr("Marcado a mano", "Checked by hand")
                        } else {
                            tr("Victoria", "Victory")
                        };
                        ui.painter().text(
                            Pos2::new(rect.center().x, icon_rect.bottom() + NAME_H + SOURCE_H * 0.5),
                            Align2::CENTER_CENTER,
                            source,
                            theme::regular_font(size::CAPTION),
                            color::MUTED_FOREGROUND,
                        );
                        if resp.clicked() {
                            toggled = Some((entry.id.clone(), entry.won, !done));
                        }
                    }
                });
                ui.add_space(CARD_GAP);
            }
        });
    toggled
}

// Marca en la esquina: circulo vacio pendiente, verde con visto completado
pub fn paint_check(painter: &egui::Painter, icon: Rect, done: bool) {
    let center = Pos2::new(icon.right() - CHECK_RADIUS - space::S1, icon.top() + CHECK_RADIUS + space::S1);
    if done {
        painter.circle_filled(center, CHECK_RADIUS, color::SUCCESS);
        let s = CHECK_RADIUS * 0.5;
        let stroke = Stroke::new(2.0, color::SUCCESS_FOREGROUND);
        painter.line_segment([center + Vec2::new(-s, 0.0), center + Vec2::new(-s * 0.2, s * 0.7)], stroke);
        painter.line_segment([center + Vec2::new(-s * 0.2, s * 0.7), center + Vec2::new(s, -s * 0.7)], stroke);
    } else {
        painter.circle(center, CHECK_RADIUS, color::ICON_BASE, Stroke::new(1.5, color::INPUT));
    }
}

fn won_matches(matches: &[MatchRecord]) -> impl Iterator<Item = &MatchRecord> {
    matches.iter().filter(|m| m.finished && m.result == MatchResult::Win)
}

fn hero_entries(dataset: &MidwayDataset, matches: &[MatchRecord]) -> Vec<Entry> {
    let won: BTreeSet<&str> = won_matches(matches)
        .filter_map(|m| find_hero_by_internal_name(dataset, &m.hero))
        .map(|h| h.id.as_str())
        .collect();
    let mut entries: Vec<Entry> = dataset
        .heroes
        .values()
        .map(|h| Entry {
            id: h.id.clone(),
            name: h.name().to_owned(),
            icon_path: h.icon_path.clone(),
            search_key: h.search_key.clone(),
            won: won.contains(h.id.as_str()),
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

fn souvenir_entries(dataset: &MidwayDataset, matches: &[MatchRecord]) -> Vec<Entry> {
    let won: BTreeSet<&str> = won_matches(matches)
        .flat_map(|m| m.modifiers.iter())
        .filter_map(|modifier| souvenir_for_modifier(dataset, &modifier.name))
        .map(|s| s.id.as_str())
        .collect();
    let mut entries: Vec<Entry> = dataset
        .souvenirs
        .values()
        .map(|s| Entry {
            id: s.id.clone(),
            name: s.name().to_owned(),
            icon_path: s.icon_path.clone(),
            search_key: s.search_key.clone(),
            won: won.contains(s.id.as_str()),
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}
