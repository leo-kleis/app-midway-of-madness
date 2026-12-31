//! Recuerdos (Souvenirs): listado por heroe o completo, y su detalle con afijos por nivel.

use std::collections::BTreeSet;

use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2, collapsing_header::CollapsingState};

use crate::models::{HeroPool, MidwayDataset, SouvenirEntry};
use crate::i18n::tr;
use crate::trf;
use crate::tree::normalize_query;
use crate::ui::{ChecklistFilter, ItemListLayout};
use crate::ui::checklist::paint_check;
use crate::ui::detail::{hero_chip_grid, render_ability_paragraph};
use crate::ui::icons::{IconCache, IconFrame, draw_icon_widget, paint_framed_icon};
use crate::ui::theme::{self, RADIUS, color, size, space};
use crate::ui::widgets::{
    decorate_interactive, paint_status_tag, paint_truncated, secondary_button, section_card, status_tag, tier_chip,
};

const GRID_ICON: Vec2 = Vec2::new(64.0, 47.0);
// Mas ancha que la celda de items: aqui el nombre importa mas que el costo
const GRID_CELL_W: f32 = 104.0;
const GRID_NAME_H: f32 = 20.0;
const GRID_GAP: f32 = 4.0;
const LIST_ICON: Vec2 = Vec2::new(40.0, 29.0);
const LIST_ROW_H: f32 = 40.0;
const SWATCH_SIZE: f32 = 8.0;
const HEADER_ICON: Vec2 = Vec2::new(72.0, 53.0);
const AFFIX_LEVEL_COL_W: f32 = 44.0;
const AFFIX_LABEL_MIN_W: f32 = 96.0;

pub struct SouvenirListContext<'a> {
    pub dataset: &'a MidwayDataset,
    pub icons: &'a mut IconCache,
    pub active_hero: Option<&'a HeroPool>,
    pub selected_id: Option<&'a str>,
    // Recuerdos obtenidos segun el checklist
    pub obtained: &'a BTreeSet<String>,
    pub filter: ChecklistFilter,
    pub search_query: &'a str,
    pub layout: ItemListLayout,
}

// Lo que el usuario hizo en el detalle de un Recuerdo
#[derive(Default)]
pub struct SouvenirDetailNav {
    pub clicked_hero_id: Option<String>,
    // Nuevo estado pedido para la marca de obtenido
    pub set_obtained: Option<bool>,
}

struct Section<'a> {
    key: &'static str,
    title: String,
    swatch: egui::Color32,
    // Los que pasan el filtro de obtenidos
    entries: Vec<&'a SouvenirEntry>,
    // Cuentas de la seccion antes de aplicar ese filtro
    obtained: usize,
    total: usize,
}

impl<'a> Section<'a> {
    fn new(
        key: &'static str,
        title: String,
        swatch: egui::Color32,
        mut entries: Vec<&'a SouvenirEntry>,
        ctx: &SouvenirListContext<'_>,
    ) -> Self {
        let is_obtained = |s: &SouvenirEntry| ctx.obtained.contains(&s.id);
        let total = entries.len();
        let obtained = entries.iter().filter(|s| is_obtained(s)).count();
        entries.retain(|s| match ctx.filter {
            ChecklistFilter::All => true,
            ChecklistFilter::Pending => !is_obtained(s),
            ChecklistFilter::Done => is_obtained(s),
        });
        sort_by_name(&mut entries);
        Self { key, title, swatch, entries, obtained, total }
    }
}

pub fn render_souvenir_list(ui: &mut egui::Ui, ctx: &mut SouvenirListContext<'_>) -> Option<String> {
    let query = normalize_query(ctx.search_query);
    let matches = |s: &&SouvenirEntry| query.is_empty() || s.search_key.contains(&query);
    let collect = |ids: &[String]| -> Vec<&SouvenirEntry> {
        ids.iter().filter_map(|id| ctx.dataset.souvenirs.get(id)).filter(matches).collect()
    };

    let sections = match ctx.active_hero {
        Some(hero) => vec![
            Section::new(
                "own",
                trf!("Recuerdos de {}", "{} souvenirs", hero.name()),
                color::PRIMARY,
                collect(&hero.souvenirs),
                ctx,
            ),
            Section::new(
                "flex",
                tr("Recuerdos generales", "General souvenirs").to_owned(),
                color::MUTED_FOREGROUND,
                collect(&hero.flex_souvenirs),
                ctx,
            ),
        ],
        None => vec![Section::new(
            "all",
            tr("Todos los Recuerdos", "All souvenirs").to_owned(),
            color::PRIMARY,
            ctx.dataset.souvenirs.values().filter(matches).collect(),
            ctx,
        )],
    };

    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt("souvenir_list_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if sections.iter().all(|s| s.total == 0) {
                ui.add_space(space::S4);
                ui.label(theme::body(tr("Ningún Recuerdo coincide con la búsqueda.", "No souvenir matches the search.")));
                ui.label(theme::caption(tr("Prueba con el nombre en español o en inglés.", "Try the name in English or Spanish.")));
                return;
            }
            for section in &sections {
                if section.total == 0 {
                    continue;
                }
                if let Some(id) = render_section(ui, ctx, section) {
                    clicked = Some(id);
                }
                ui.add_space(space::S3);
            }
        });
    clicked
}

fn sort_by_name(entries: &mut [&SouvenirEntry]) {
    entries.sort_by_cached_key(|s| s.name().to_lowercase());
}

fn render_section(ui: &mut egui::Ui, ctx: &mut SouvenirListContext<'_>, section: &Section<'_>) -> Option<String> {
    let mut clicked = None;
    let id = ui.make_persistent_id(("souvenir_section", section.key));
    CollapsingState::load_with_default_open(ui.ctx(), id, true)
        .show_header(ui, |ui| {
            let (swatch, _) = ui.allocate_exact_size(Vec2::splat(SWATCH_SIZE), Sense::hover());
            ui.painter().rect_filled(swatch, 1.0, section.swatch);
            ui.label(theme::strong(&section.title, size::BODY_SM));
            ui.label(theme::caption(trf!("{} de {} obtenidos", "{} of {} obtained", section.obtained, section.total)));
        })
        .body(|ui| {
            ui.add_space(space::S1);
            // La seccion solo queda vacia por el filtro: sin resultados de busqueda no se dibuja
            if section.entries.is_empty() {
                ui.label(theme::caption(if ctx.filter == ChecklistFilter::Pending {
                    tr("No te falta ninguno.", "None missing.")
                } else {
                    tr("Todavía no tienes ninguno.", "None obtained yet.")
                }));
                return;
            }
            clicked = match ctx.layout {
                ItemListLayout::Grid => render_grid(ui, ctx, &section.entries),
                ItemListLayout::List => render_rows(ui, ctx, &section.entries),
            };
        });
    clicked
}

fn cell_background(ui: &egui::Ui, rect: Rect, hovered: bool, selected: bool) {
    let painter = ui.painter();
    if selected || hovered {
        painter.rect_filled(rect, RADIUS, color::ACCENT);
    }
    if selected {
        painter.rect_stroke(rect, RADIUS, Stroke::new(1.5, color::PRIMARY), egui::StrokeKind::Inside);
    }
}

fn render_grid(ui: &mut egui::Ui, ctx: &mut SouvenirListContext<'_>, entries: &[&SouvenirEntry]) -> Option<String> {
    let cell = Vec2::new(GRID_CELL_W, GRID_ICON.y + GRID_NAME_H + space::S2);
    let cols = (((ui.available_width() + GRID_GAP) / (cell.x + GRID_GAP)).floor() as usize).max(1);
    let egui_ctx = ui.ctx().clone();
    let mut clicked = None;

    for chunk in entries.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GRID_GAP;
            for souvenir in chunk {
                let (rect, resp) = ui.allocate_exact_size(cell, Sense::click());
                let selected = ctx.selected_id == Some(souvenir.id.as_str());
                cell_background(ui, rect, resp.hovered(), selected);
                decorate_interactive(ui, rect, &resp);

                let icon_rect = Rect::from_min_size(
                    Pos2::new(rect.center().x - GRID_ICON.x * 0.5, rect.top() + space::S1),
                    GRID_ICON,
                );
                let obtained = ctx.obtained.contains(&souvenir.id);
                let tex = ctx.icons.get(&egui_ctx, souvenir.icon_path.as_deref());
                paint_framed_icon(ui.painter(), icon_rect, tex, souvenir.name(), &icon_frame(obtained));
                // El verde va con el mismo simbolo que usa el checklist, no solo con color
                if obtained {
                    paint_check(ui.painter(), icon_rect, true);
                }
                if exclusive_hero(ctx.dataset, souvenir).is_some() {
                    paint_status_tag(
                        ui.painter(),
                        icon_rect.left_bottom() + Vec2::new(2.0, -2.0),
                        Align2::LEFT_BOTTOM,
                        tr("Exclusivo", "Exclusive"),
                        color::SECONDARY,
                        color::FOREGROUND,
                    );
                }
                paint_truncated(
                    ui.painter(),
                    Pos2::new(rect.center().x, icon_rect.bottom() + GRID_NAME_H * 0.5 + 2.0),
                    Align2::CENTER_CENTER,
                    souvenir.name(),
                    theme::regular_font(size::CAPTION),
                    color::FOREGROUND,
                    cell.x - space::S1,
                );

                if resp.clicked() {
                    clicked = Some(souvenir.id.clone());
                }
                let hover = if obtained {
                    format!("{}\n{}", souvenir.name(), tr("Obtenido", "Obtained"))
                } else {
                    souvenir.name().to_owned()
                };
                resp.on_hover_text(hover);
            }
        });
        ui.add_space(GRID_GAP);
    }
    clicked
}

fn render_rows(ui: &mut egui::Ui, ctx: &mut SouvenirListContext<'_>, entries: &[&SouvenirEntry]) -> Option<String> {
    let egui_ctx = ui.ctx().clone();
    let mut clicked = None;
    for souvenir in entries {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), LIST_ROW_H), Sense::click());
        let selected = ctx.selected_id == Some(souvenir.id.as_str());
        cell_background(ui, rect, resp.hovered(), selected);
        decorate_interactive(ui, rect, &resp);

        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + space::S1_5, rect.center().y - LIST_ICON.y * 0.5),
            LIST_ICON,
        );
        let obtained = ctx.obtained.contains(&souvenir.id);
        let tex = ctx.icons.get(&egui_ctx, souvenir.icon_path.as_deref());
        paint_framed_icon(ui.painter(), icon_rect, tex, souvenir.name(), &icon_frame(obtained));

        let text_x = icon_rect.right() + space::S2;
        let text_w = rect.right() - space::S2 - text_x;
        paint_truncated(
            ui.painter(),
            Pos2::new(text_x, rect.center().y - 1.0),
            Align2::LEFT_BOTTOM,
            souvenir.name(),
            theme::semibold_font(size::BODY_SM),
            color::FOREGROUND,
            text_w,
        );
        paint_truncated(
            ui.painter(),
            Pos2::new(text_x, rect.center().y + 1.0),
            Align2::LEFT_TOP,
            &if obtained {
                format!("{} · {}", tr("Obtenido", "Obtained"), ownership_summary(ctx.dataset, souvenir))
            } else {
                ownership_summary(ctx.dataset, souvenir)
            },
            theme::regular_font(size::CAPTION),
            if obtained { color::SUCCESS } else { color::MUTED_FOREGROUND },
            text_w,
        );

        if resp.clicked() {
            clicked = Some(souvenir.id.clone());
        }
    }
    clicked
}

fn icon_frame(obtained: bool) -> IconFrame {
    if obtained {
        IconFrame::new(color::SUCCESS).width(2.0)
    } else {
        IconFrame::new(color::CHART_4)
    }
}

fn ownership_summary(dataset: &MidwayDataset, souvenir: &SouvenirEntry) -> String {
    if let Some(hero) = exclusive_hero(dataset, souvenir) {
        return trf!("Exclusivo de {}", "Exclusive to {}", hero.name());
    }
    let own = souvenir.hero_ids.len();
    let flex = souvenir.flex_hero_ids.len();
    match (own, flex) {
        (0, f) => trf!("General en {} héroes", "General for {} heroes", f),
        (o, 0) => trf!("En el set de {} héroes", "In the set of {} heroes", o),
        (o, f) => trf!("En el set de {} héroes y general en {}", "In the set of {} heroes, general for {}", o, f),
    }
}

// Un Recuerdo es exclusivo si solo un heroe lo tiene, en su set y en ningun pool general
fn exclusive_hero<'a>(dataset: &'a MidwayDataset, souvenir: &SouvenirEntry) -> Option<&'a HeroPool> {
    match (souvenir.hero_ids.as_slice(), souvenir.flex_hero_ids.is_empty()) {
        ([only], true) => dataset.heroes.get(only),
        _ => None,
    }
}

// `obtained`: el Recuerdo elegido esta marcado en el checklist
pub fn render_souvenir_detail(
    ui: &mut egui::Ui,
    dataset: &MidwayDataset,
    icons: &mut IconCache,
    souvenir_id: Option<&str>,
    active_hero: Option<&HeroPool>,
    obtained: bool,
) -> SouvenirDetailNav {
    let mut nav = SouvenirDetailNav::default();
    let Some(souvenir) = souvenir_id.and_then(|id| dataset.souvenirs.get(id)) else {
        ui.add_space(space::S6);
        ui.label(theme::h4(tr("Elige un Recuerdo", "Pick a souvenir")));
        ui.label(theme::caption(tr("Verás su efecto, sus afijos por nivel y qué héroes lo tienen.", "You will see its effect, its affixes per level and which heroes have it.")));
        return nav;
    };

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::S3;
        draw_icon_widget(
            ui,
            icons,
            souvenir.icon_path.as_deref(),
            souvenir.name(),
            HEADER_ICON,
            &IconFrame::new(color::CHART_4).width(1.5),
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::S1;
            ui.add(egui::Label::new(theme::h3(souvenir.name())).wrap());
            if !souvenir.name().eq_ignore_ascii_case(souvenir.alternate_name()) {
                ui.label(theme::caption(souvenir.alternate_name()));
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = space::S1_5;
                tier_chip(ui, tr("Recuerdo", "Souvenir"), color::CHART_4);
                if obtained {
                    status_tag(ui, tr("Obtenido", "Obtained"), color::SUCCESS, color::SUCCESS_FOREGROUND);
                }
                if let Some(hero) = active_hero {
                    let relation = if exclusive_hero(dataset, souvenir).is_some_and(|h| h.id == hero.id) {
                        Some(trf!("Exclusivo de {}", "Exclusive to {}", hero.name()))
                    } else if souvenir.hero_ids.contains(&hero.id) {
                        Some(trf!("Del set de {}", "In {}'s set", hero.name()))
                    } else if souvenir.flex_hero_ids.contains(&hero.id) {
                        Some(trf!("Recuerdo general de {}", "General souvenir of {}", hero.name()))
                    } else {
                        None
                    };
                    if let Some(relation) = relation {
                        tier_chip(ui, &relation, color::MUTED_FOREGROUND);
                    }
                }
            });
        });
    });
    ui.add_space(space::S3);

    let mark_text = if obtained {
        tr("Quitar marca de obtenido", "Unmark as obtained")
    } else {
        tr("Marcar como obtenido", "Mark as obtained")
    };
    if ui
        .add(secondary_button(mark_text))
        .on_hover_text(tr("Es la misma marca de la pestaña Checklist", "It is the same mark as in the Checklist tab"))
        .clicked()
    {
        nav.set_obtained = Some(!obtained);
    }
    ui.add_space(space::S3);

    if !souvenir.description().is_empty() {
        section_card(ui, tr("Efecto", "Effect"), |ui| {
            for paragraph in souvenir.description().lines().map(str::trim).filter(|l| !l.is_empty()) {
                render_ability_paragraph(ui, paragraph);
                ui.add_space(space::S1);
            }
        });
        ui.add_space(space::S2);
    }

    if !souvenir.bonuses().is_empty() {
        section_card(ui, tr("Valores base", "Base values"), |ui| {
            egui::Grid::new(("souvenir_bonus_grid", &souvenir.id))
                .num_columns(2)
                .spacing([space::S3, space::S1])
                .show(ui, |ui| {
                    for bonus in souvenir.bonuses() {
                        ui.label(theme::number(&bonus.value, size::BODY_SM));
                        ui.add(egui::Label::new(theme::body_sm(&bonus.label)).wrap());
                        ui.end_row();
                    }
                });
        });
        ui.add_space(space::S2);
    }

    if !souvenir.affixes.is_empty() {
        section_card(ui, tr("Afijos por nivel", "Affixes per level"), |ui| {
            ui.label(theme::caption(tr("Lo que suma cada afijo al Recuerdo en cada nivel.", "What each affix adds to the souvenir at each level.")));
            ui.add_space(space::S2);
            render_affix_table(ui, souvenir);
        });
        ui.add_space(space::S2);
    }

    if !souvenir.hero_ids.is_empty() {
        let title = match exclusive_hero(dataset, souvenir) {
            Some(hero) => trf!("Exclusivo de {}", "Exclusive to {}", hero.name()),
            None => trf!("En el set de {} héroes", "In the set of {} heroes", souvenir.hero_ids.len()),
        };
        section_card(ui, &title, |ui| {
            let active = active_hero.map(|h| h.id.as_str());
            if let Some(hero) = hero_chip_grid(ui, dataset, icons, &souvenir.hero_ids, active) {
                nav.clicked_hero_id = Some(hero);
            }
        });
        ui.add_space(space::S2);
    }
    if !souvenir.flex_hero_ids.is_empty() {
        let title = trf!("Recuerdo general de {} héroes", "General souvenir of {} heroes", souvenir.flex_hero_ids.len());
        section_card(ui, &title, |ui| {
            let active = active_hero.map(|h| h.id.as_str());
            if let Some(hero) = hero_chip_grid(ui, dataset, icons, &souvenir.flex_hero_ids, active) {
                nav.clicked_hero_id = Some(hero);
            }
        });
    }
    nav
}

fn render_affix_table(ui: &mut egui::Ui, souvenir: &SouvenirEntry) {
    let levels = souvenir
        .affixes
        .iter()
        .flat_map(|a| a.stats.iter().map(|s| s.levels.len()))
        .max()
        .unwrap_or(0);

    // La columna del nombre toma el ancho que dejan las columnas de nivel; sin esto el
    // Grid la angosta y parte las palabras letra a letra
    let label_w = (ui.available_width() - levels as f32 * (AFFIX_LEVEL_COL_W + space::S2))
        .max(AFFIX_LABEL_MIN_W);

    egui::Grid::new(("affix_grid", &souvenir.id))
        .num_columns(levels + 1)
        .spacing([space::S2, space::S1])
        .striped(false)
        .show(ui, |ui| {
            label_cell(ui, label_w, theme::label(tr("Valor", "Value")));
            for level in 1..=levels {
                right_aligned(ui, theme::label(trf!("Nv {}", "Lv {}", level)));
            }
            ui.end_row();

            for (index, affix) in souvenir.affixes.iter().enumerate() {
                for stat in &affix.stats {
                    label_cell(ui, label_w, theme::body_sm(stat.label()));
                    for level in 0..levels {
                        let value = stat.levels.get(level).map_or("", String::as_str);
                        let text = theme::number(value, size::BODY_SM).color(if is_zero(value) {
                            color::MUTED_FOREGROUND
                        } else {
                            color::FOREGROUND
                        });
                        right_aligned(ui, text);
                    }
                    ui.end_row();
                }
                // Fila vacia entre afijos distintos (egui no admite add_space dentro de un Grid)
                if index + 1 < souvenir.affixes.len() {
                    ui.label("");
                    ui.end_row();
                }
            }
        });
}

fn label_cell(ui: &mut egui::Ui, width: f32, text: egui::RichText) {
    ui.allocate_ui_with_layout(
        Vec2::new(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            ui.add(egui::Label::new(text).wrap());
        },
    );
}

fn right_aligned(ui: &mut egui::Ui, text: egui::RichText) {
    ui.allocate_ui_with_layout(
        Vec2::new(AFFIX_LEVEL_COL_W, size::BODY_SM + space::S1),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| ui.label(text),
    );
}

fn is_zero(value: &str) -> bool {
    value
        .trim_matches(|c: char| c == '+' || c == '%' || c.is_whitespace())
        .parse::<f64>()
        .is_ok_and(|n| n == 0.0)
}
