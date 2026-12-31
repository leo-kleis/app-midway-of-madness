use eframe::egui::{self, Align2, Margin, Pos2, Rect, Sense, Stroke, Vec2};

use crate::gsi::GsiStatusKind;
use crate::tree::{hero_matches_query, normalize_query};
use crate::ui::detail::{DetailContext, render_empty, render_item_detail, render_route_bar};
use crate::ui::icons::{IconFrame, paint_framed_icon};
use crate::ui::item_list::{ItemListContext, ItemMark, render_unified_item_list};
use crate::ui::theme::{self, RADIUS, color, size, space};
use crate::ui::widgets::{
    TabStyle, decorate_interactive, paint_truncated, primary_button, search_field, secondary_button, status_dot,
    tabs,
};
use crate::ui::matches::{render_match_detail, render_match_list, sync_match_players};
use crate::ui::checklist::{obtained_souvenirs, set_souvenir_obtained};
use crate::ui::souvenirs::{SouvenirListContext, render_souvenir_detail, render_souvenir_list};
use crate::i18n::{self, tr};
use crate::setup::Language;
use crate::trf;
use crate::ui::updates::{AppUpdateState, UpdateState};
use crate::updater::CURRENT_VERSION;
use crate::ui::{CatalogTab, ChecklistFilter, GsiNotice, ItemListLayout, MainView, MidwayApp, OVERLAY_OPACITY_RANGE};

const APP_LOGO_SIZE: f32 = 24.0;
// Ancho de la barra inferior para que quepa todo, y para que quepa todo menos la pista de F6
const STATUS_BAR_ROOMY_W: f32 = 1260.0;
const STATUS_BAR_COMPACT_W: f32 = 1080.0;
// Lo que ocupan el conteo de arboles fijados y su boton
const STATUS_BAR_PINNED_W: f32 = 220.0;
const HERO_CARD_MIN_W: f32 = 96.0;
const HERO_CARD_MAX_W: f32 = 150.0;
const HERO_PORTRAIT_RATIO: f32 = 9.0 / 16.0;
const HERO_NAME_H: f32 = 24.0;
const HERO_GRID_GAP: f32 = 6.0;
const HERO_PANEL_DEFAULT_W: f32 = 244.0;
const HERO_PANEL_RANGE: (f32, f32) = (200.0, 340.0);
// Ancho para que el arbol compacto de un item como Apice (9 componentes abajo) quepa sin scroll
const DETAIL_PANEL_SHARE: f32 = 0.46;
const DETAIL_PANEL_RANGE: (f32, f32) = (340.0, 600.0);
const LAYOUT_TOGGLE_W: f32 = 140.0;
const OPACITY_SLIDER_W: f32 = 96.0;
const SEARCH_MIN_W: f32 = 160.0;
// Ancho de la barra superior para que titulo, vistas y controles quepan en una fila
const TOP_BAR_ONE_ROW_W: f32 = 1020.0;
const MATCH_LIST_DEFAULT_W: f32 = 420.0;
const MATCH_LIST_RANGE: (f32, f32) = (320.0, 560.0);

pub fn render_main_window(app: &mut MidwayApp, ui: &mut egui::Ui) {
    render_top_bar(app, ui);
    render_notices(app, ui);
    render_status_bar(app, ui);
    match app.main_view {
        MainView::Catalog => {
            render_hero_panel(app, ui);
            render_detail_panel(app, ui);
            render_catalog(app, ui);
        }
        MainView::Builds => {
            render_hero_panel(app, ui);
            crate::ui::builds::render_build_panel(app, ui);
            crate::ui::builds::render_build_picker(app, ui);
        }
        MainView::Matches => render_matches_view(app, ui),
        MainView::Checklist => crate::ui::checklist::render_checklist_view(app, ui),
    }
    crate::ui::whats_new::render_whats_new(app, ui.ctx());
}

fn bar_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(color::SIDEBAR)
        .inner_margin(Margin::symmetric(space::S4 as i8, space::S2 as i8))
}

pub fn status_color(kind: GsiStatusKind) -> egui::Color32 {
    match kind {
        GsiStatusKind::Error => color::DESTRUCTIVE,
        GsiStatusKind::Waiting => color::MUTED_FOREGROUND,
        GsiStatusKind::Connected => color::INFO,
        GsiStatusKind::InMatch => color::SUCCESS,
    }
}

fn render_top_bar(app: &mut MidwayApp, ui: &mut egui::Ui) {
    egui::Panel::top("main_top_bar")
        .frame(bar_frame().stroke(Stroke::new(1.0, color::BORDER)))
        .show(ui, |ui| {
            // En ventanas angostas los controles del overlay bajan a una segunda fila
            let wide = ui.available_width() >= TOP_BAR_ONE_ROW_W;
            ui.horizontal(|ui| {
                ui.set_min_height(size::CONTROL_HEIGHT + space::S1);
                ui.add(egui::Image::new(&app.app_logo).fit_to_exact_size(egui::Vec2::splat(APP_LOGO_SIZE)));
                ui.label(theme::h4("Midway of Madness"));
                ui.add_space(space::S4);
                tabs(
                    ui,
                    TabStyle::Line,
                    &[
                        (tr("Catálogo", "Catalog"), MainView::Catalog),
                        ("Builder", MainView::Builds),
                        (tr("Partidas", "Matches"), MainView::Matches),
                        (tr("Checklist", "Checklist"), MainView::Checklist),
                    ],
                    &mut app.main_view,
                );
                if wide {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        render_top_controls(app, ui);
                    });
                }
            });
            if !wide {
                ui.horizontal(|ui| {
                    ui.set_min_height(size::CONTROL_HEIGHT);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        render_top_controls(app, ui);
                    });
                });
            }
        });
}

// Controles del overlay, de derecha a izquierda
fn render_top_controls(app: &mut MidwayApp, ui: &mut egui::Ui) {
    let button = if app.overlay_visible {
        secondary_button(tr("Ocultar overlay (F6)", "Hide overlay (F6)"))
    } else {
        primary_button(tr("Abrir overlay (F6)", "Open overlay (F6)"))
    };
    if ui.add(button).clicked() {
        app.toggle_overlay();
    }

    ui.add_space(space::S3);
    ui.checkbox(
        &mut app.overlay_auto_on_match,
        theme::body_sm(tr("Abrir al entrar a partida", "Open when a match starts")),
    );

    ui.add_space(space::S3);
    ui.spacing_mut().slider_width = OPACITY_SLIDER_W;
    ui.add(egui::Slider::new(&mut app.overlay_opacity, OVERLAY_OPACITY_RANGE).show_value(false))
        .on_hover_text(tr("Opacidad del fondo del overlay", "Overlay background opacity"));
    ui.label(theme::number(format!("{:.0} %", app.overlay_opacity * 100.0), size::CAPTION));
    ui.label(theme::caption(tr("Opacidad", "Opacity")));
}

enum NoticeTone {
    Info,
    Success,
    Error,
}

#[derive(Clone, Copy)]
enum NoticeAction {
    None,
    UpdateData,
    DismissUpdate,
    InstallGsi,
    DismissGsi,
    InstallAppUpdate,
    CheckAppUpdate,
    DismissAppUpdate,
}

// Avisos bajo la barra superior: version nueva de la app, datos nuevos de Dota y la integracion GSI
fn render_notices(app: &mut MidwayApp, ui: &mut egui::Ui) {
    let in_match = app.gsi_snapshot.in_match;
    let app_update_notice = match &app.app_update {
        // En partida no se ofrece: instalar reinicia la app
        AppUpdateState::Available(update) if in_match => Some((
            NoticeTone::Info,
            trf!(
                "Hay una versión nueva de la app ({}). Podrás instalarla al terminar la partida.",
                "A new version of the app is available ({}). You can install it when the match ends.",
                update.version
            ),
            None,
        )),
        AppUpdateState::Available(update) => Some((
            NoticeTone::Info,
            trf!(
                "Hay una versión nueva de la app: {} (tienes la {}).",
                "A new version of the app is available: {} (you have {}).",
                update.version,
                CURRENT_VERSION
            ),
            Some((tr("Actualizar y reiniciar", "Update and restart"), NoticeAction::InstallAppUpdate)),
        )),
        AppUpdateState::Installing(update, _) => Some((
            NoticeTone::Info,
            trf!(
                "Descargando la versión {}. La app se reiniciará sola.",
                "Downloading version {}. The app will restart by itself.",
                update.version
            ),
            None,
        )),
        AppUpdateState::Failed(update, err) => Some((
            NoticeTone::Error,
            trf!(
                "No se pudo instalar la versión {}: {}",
                "Version {} could not be installed: {}",
                update.version,
                err
            ),
            (!in_match).then_some((tr("Reintentar", "Retry"), NoticeAction::InstallAppUpdate)),
        )),
        AppUpdateState::Latest => Some((
            NoticeTone::Success,
            trf!("Ya tienes la última versión de la app ({}).", "You already have the latest version of the app ({}).", CURRENT_VERSION),
            Some((tr("Cerrar aviso", "Dismiss"), NoticeAction::DismissAppUpdate)),
        )),
        AppUpdateState::CheckFailed(err) => Some((
            NoticeTone::Error,
            trf!("No se pudo buscar una versión nueva de la app: {}", "Could not check for a new version of the app: {}", err),
            Some((tr("Reintentar", "Retry"), NoticeAction::CheckAppUpdate)),
        )),
        AppUpdateState::Checking { .. } | AppUpdateState::UpToDate => None,
    };
    let update_notice = match &app.update {
        // Solo queda en este estado durante una partida: la actualizacion arranca sola al terminar
        UpdateState::Available => Some((
            NoticeTone::Info,
            tr(
                "Hay datos nuevos de Dota 2 o del modo. Se actualizarán solos al terminar la partida.",
                "New Dota 2 or game mode data is available. It will update by itself when the match ends.",
            )
            .to_owned(),
            None,
        )),
        UpdateState::Updating(_) => Some((
            NoticeTone::Info,
            tr(
                "Actualizando datos. Puedes seguir usando la app.",
                "Updating data. You can keep using the app.",
            )
            .to_owned(),
            None,
        )),
        UpdateState::Updated => Some((
            NoticeTone::Success,
            tr("Datos actualizados.", "Data updated.").to_owned(),
            Some((tr("Cerrar aviso", "Dismiss"), NoticeAction::DismissUpdate)),
        )),
        UpdateState::Failed(err) => Some((
            NoticeTone::Error,
            trf!("No se pudieron actualizar los datos: {}", "The data could not be updated: {}", err),
            Some((tr("Reintentar", "Retry"), NoticeAction::UpdateData)),
        )),
        UpdateState::Checking(_) | UpdateState::UpToDate => None,
    };
    let gsi_notice = match &app.gsi_notice {
        GsiNotice::Missing => Some((
            NoticeTone::Info,
            tr(
                "Dota 2 todavía no envía datos de la partida a la app: falta instalar la integración (Game State Integration).",
                "Dota 2 does not send match data to the app yet: the Game State Integration file is not installed.",
            )
            .to_owned(),
            Some((tr("Instalar integración", "Install integration"), NoticeAction::InstallGsi)),
        )),
        GsiNotice::Installed => Some((
            NoticeTone::Success,
            tr(
                "Integración instalada. Reinicia Dota 2 para que empiece a enviar datos.",
                "Integration installed. Restart Dota 2 so it starts sending data.",
            )
            .to_owned(),
            Some((tr("Cerrar aviso", "Dismiss"), NoticeAction::DismissGsi)),
        )),
        GsiNotice::Failed(err) => Some((
            NoticeTone::Error,
            trf!("No se pudo instalar la integración: {}", "The integration could not be installed: {}", err),
            Some((tr("Reintentar", "Retry"), NoticeAction::InstallGsi)),
        )),
        GsiNotice::Hidden => None,
    };
    let notices: Vec<_> = [app_update_notice, update_notice, gsi_notice].into_iter().flatten().collect();
    if notices.is_empty() {
        return;
    }

    let mut action = NoticeAction::None;
    egui::Panel::top("main_notices")
        .frame(bar_frame().fill(color::CARD).stroke(Stroke::new(1.0, color::BORDER)))
        .show(ui, |ui| {
            for (tone, text, button) in &notices {
                ui.horizontal(|ui| {
                    ui.set_min_height(size::CONTROL_HEIGHT);
                    let (dot, word) = match tone {
                        NoticeTone::Info => (color::INFO, tr("Aviso", "Notice")),
                        NoticeTone::Success => (color::SUCCESS, tr("Listo", "Done")),
                        NoticeTone::Error => (color::DESTRUCTIVE, tr("Error", "Error")),
                    };
                    status_dot(ui, dot);
                    ui.label(theme::label(word).color(dot));
                    if matches!(app.update, UpdateState::Updating(_)) && matches!(tone, NoticeTone::Info) && button.is_none() {
                        ui.add(egui::Spinner::new().size(size::BODY).color(color::MUTED_FOREGROUND));
                    }
                    ui.label(theme::body_sm(text.as_str()));
                    if let Some((label, kind)) = button {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(secondary_button(label)).clicked() {
                                action = *kind;
                            }
                        });
                    }
                });
            }
        });

    let ctx = ui.ctx().clone();
    match action {
        NoticeAction::UpdateData => app.start_update(&ctx),
        NoticeAction::DismissUpdate => app.update = UpdateState::UpToDate,
        NoticeAction::InstallGsi => app.install_gsi(),
        NoticeAction::DismissGsi => app.gsi_notice = GsiNotice::Hidden,
        NoticeAction::InstallAppUpdate => app.start_app_update(&ctx),
        NoticeAction::CheckAppUpdate => app.check_app_update(&ctx),
        NoticeAction::DismissAppUpdate => app.app_update = AppUpdateState::UpToDate,
        NoticeAction::None => {}
    }
}

fn render_status_bar(app: &mut MidwayApp, ui: &mut egui::Ui) {
    egui::Panel::bottom("main_status_bar")
        .frame(
            bar_frame()
                .inner_margin(Margin::symmetric(space::S4 as i8, space::S1 as i8))
                .stroke(Stroke::new(1.0, color::BORDER)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // El boton de la barra superior ya nombra F6: en ventanas angostas esta pista cede
                // su lugar a los controles de la derecha
                let pinned_w = if app.pinned_items.is_empty() { 0.0 } else { STATUS_BAR_PINNED_W };
                let room = ui.available_width() - pinned_w;
                let compact = room < STATUS_BAR_COMPACT_W;
                if room >= STATUS_BAR_ROOMY_W {
                    ui.label(theme::caption(tr("F6 muestra u oculta el overlay", "F6 shows or hides the overlay")));
                    ui.add_space(space::S4);
                }
                let clicks = if app.overlay_click_through {
                    tr("F7: los clics pasan al juego", "F7: clicks go to the game")
                } else {
                    tr("F7: los clics van al overlay", "F7: clicks go to the overlay")
                };
                ui.label(theme::caption(clicks));
                ui.add_space(space::S4);
                ui.label(theme::caption(app.hotkey_status.label()));
                ui.add_space(space::S4);
                // Solo la conexion: los datos de la partida estan en el overlay
                let kind = app.gsi_snapshot.status_kind();
                status_dot(ui, status_color(kind));
                let connection = match kind {
                    GsiStatusKind::Error => tr("Sin conexión con Dota 2", "No connection to Dota 2"),
                    GsiStatusKind::Waiting => tr("Esperando a Dota 2", "Waiting for Dota 2"),
                    GsiStatusKind::Connected | GsiStatusKind::InMatch => tr("Dota 2 conectado", "Dota 2 connected"),
                };
                ui.label(theme::caption(connection))
                    .on_hover_text(app.gsi_snapshot.status_summary(&app.gsi_bind));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Idioma de la interfaz y de los nombres de items, heroes y Recuerdos
                    let mut language = i18n::language();
                    let options = [("ES", Language::Spanish), ("EN", Language::English)];
                    tabs(ui, TabStyle::Segmented, &options, &mut language);
                    if language != i18n::language() {
                        app.set_language(language);
                    }
                    if !compact {
                        ui.label(theme::caption(tr("Idioma", "Language")));
                    }

                    ui.add_space(space::S4);
                    let checking = matches!(app.app_update, AppUpdateState::Checking { manual: true, .. });
                    let label = if checking {
                        tr("Buscando…", "Checking…")
                    } else {
                        tr("Buscar actualizaciones", "Check for updates")
                    };
                    if ui.add_enabled(!app.app_update.is_busy(), egui::Button::new(label).small()).clicked() {
                        app.check_app_update(ui.ctx());
                    }
                    let version = trf!("Versión {}", "Version {}", CURRENT_VERSION);
                    let whats_new = ui.small_button(tr("Novedades", "What's new"));
                    if whats_new.clicked() {
                        app.whats_new_open = true;
                    }
                    // Sin espacio para la version, queda al pasar el mouse por el boton
                    if compact {
                        whats_new.on_hover_text(version);
                    } else {
                        ui.label(theme::caption(version));
                    }

                    if !app.pinned_items.is_empty() {
                        ui.add_space(space::S4);
                        if ui.small_button(tr("Cerrar todos", "Close all")).clicked() {
                            app.pinned_items.clear();
                        }
                        let count = app.pinned_items.len();
                        ui.label(theme::caption(if count == 1 {
                            tr("1 árbol fijado", "1 pinned tree").to_owned()
                        } else {
                            trf!("{} árboles fijados", "{} pinned trees", count)
                        }));
                    }
                });
            });
        });
}

fn render_hero_panel(app: &mut MidwayApp, ui: &mut egui::Ui) {
    egui::Panel::left("main_heroes_panel")
        .resizable(true)
        .default_size(HERO_PANEL_DEFAULT_W)
        .min_size(HERO_PANEL_RANGE.0)
        .max_size(HERO_PANEL_RANGE.1)
        .frame(
            egui::Frame::NONE
                .fill(color::SIDEBAR)
                .stroke(Stroke::new(1.0, color::BORDER))
                .inner_margin(Margin::same(space::S3 as i8)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::label(tr("Héroes", "Heroes")));
                ui.label(theme::caption(app.dataset.heroes.len().to_string()));
            });
            ui.add_space(space::S1_5);
            let search_w = ui.available_width();
            search_field(ui, &mut app.hero_search, tr("Buscar héroe", "Search hero"), search_w);
            ui.add_space(space::S2);

            let all_selected = app.selected_hero_id.is_none();
            if ui
                .add_sized(
                    [ui.available_width(), size::CONTROL_HEIGHT],
                    egui::Button::selectable(all_selected, theme::body_sm(tr("Todos los héroes", "All heroes"))),
                )
                .clicked()
            {
                app.selected_hero_id = None;
            }
            ui.add_space(space::S2);

            let query = normalize_query(&app.hero_search);
            let mut heroes: Vec<_> = app
                .dataset
                .heroes
                .values()
                .filter(|h| hero_matches_query(h, &query))
                .collect();
            heroes.sort_by(|a, b| a.display_name.cmp(&b.display_name));

            let mut clicked_hero: Option<String> = None;
            let egui_ctx = ui.ctx().clone();

            egui::ScrollArea::vertical()
                .id_salt("main_heroes_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if heroes.is_empty() {
                        ui.label(theme::caption(tr("Ningún héroe coincide.", "No hero matches.")));
                        return;
                    }
                    let avail = ui.available_width();
                    // Tantas columnas como quepan con el ancho minimo, sin pasar del ancho maximo
                    let fit = ((avail + HERO_GRID_GAP) / (HERO_CARD_MIN_W + HERO_GRID_GAP)).floor();
                    let needed = ((avail + HERO_GRID_GAP) / (HERO_CARD_MAX_W + HERO_GRID_GAP)).ceil();
                    let cols = fit.max(needed).max(1.0) as usize;
                    let card_w = (avail - HERO_GRID_GAP * (cols - 1) as f32) / cols as f32;
                    let portrait = Vec2::new(card_w - space::S1, (card_w - space::S1) * HERO_PORTRAIT_RATIO);
                    let card = Vec2::new(card_w, portrait.y + HERO_NAME_H + space::S0_5);

                    for chunk in heroes.chunks(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = HERO_GRID_GAP;
                            for hero in chunk {
                                let selected = app.selected_hero_id.as_deref() == Some(hero.id.as_str());
                                let (rect, resp) = ui.allocate_exact_size(card, Sense::click());

                                let painter = ui.painter();
                                if selected || resp.hovered() {
                                    painter.rect_filled(rect, RADIUS, color::ACCENT);
                                }
                                if selected {
                                    painter.rect_stroke(rect, RADIUS, Stroke::new(1.5, color::PRIMARY), egui::StrokeKind::Inside);
                                }
                                decorate_interactive(ui, rect, &resp);

                                let portrait_rect = Rect::from_min_size(
                                    Pos2::new(rect.left() + space::S0_5, rect.top() + space::S0_5),
                                    portrait,
                                );
                                let tex = app.icons.get(&egui_ctx, hero.icon_path.as_deref());
                                paint_framed_icon(ui.painter(), portrait_rect, tex, hero.name(), &IconFrame::new(color::BORDER).width(0.0));


                                paint_truncated(
                                    ui.painter(),
                                    Pos2::new(rect.center().x, portrait_rect.bottom() + HERO_NAME_H * 0.5),
                                    Align2::CENTER_CENTER,
                                    hero.name(),
                                    if selected { theme::semibold_font(size::BODY_SM) } else { theme::regular_font(size::BODY_SM) },
                                    color::FOREGROUND,
                                    card_w - space::S2,
                                );

                                if resp.clicked() {
                                    clicked_hero = Some(hero.id.clone());
                                }
                            }
                        });
                        ui.add_space(HERO_GRID_GAP);
                    }
                });

            if let Some(hero_id) = clicked_hero {
                let pool = app.dataset.heroes.get(&hero_id);
                let first_item = pool
                    .and_then(|pool| pool.antiques.first().or_else(|| pool.items.first()))
                    .cloned();
                // Si el Recuerdo abierto no es de este heroe, se abre el primero de los suyos
                let keeps_souvenir = pool.is_some_and(|pool| {
                    app.selected_souvenir_id.as_ref().is_some_and(|id| {
                        pool.souvenirs.contains(id) || pool.flex_souvenirs.contains(id)
                    })
                });
                let first_souvenir = pool.and_then(|pool| pool.souvenirs.first()).cloned();
                app.selected_hero_id = Some(hero_id);
                if let Some(first) = first_item {
                    app.select_main_item(first);
                }
                if !keeps_souvenir {
                    app.selected_souvenir_id = first_souvenir;
                }
            }
        });
}

fn render_detail_panel(app: &mut MidwayApp, ui: &mut egui::Ui) {
    // El detalle crece con la ventana pero nunca aplasta al catalogo
    let target_w = (ui.available_width() * DETAIL_PANEL_SHARE).clamp(DETAIL_PANEL_RANGE.0, DETAIL_PANEL_RANGE.1);
    egui::Panel::right("main_detail_panel")
        .resizable(true)
        .default_size(target_w)
        .min_size(DETAIL_PANEL_RANGE.0)
        .max_size(DETAIL_PANEL_RANGE.1.max(target_w))
        .frame(
            egui::Frame::NONE
                .fill(color::BACKGROUND)
                .stroke(Stroke::new(1.0, color::BORDER))
                .inner_margin(Margin::same(space::S4 as i8)),
        )
        .show(ui, |ui| {
            if app.catalog_tab == CatalogTab::Souvenirs {
                render_souvenir_detail_panel(app, ui);
                return;
            }
            let is_pinned = app.is_pinned(app.selected_item_id.as_deref());
            let in_build = app.selected_hero_id.as_deref().zip(app.selected_item_id.as_deref()).map(
                |(hero_id, item_id)| app.build_of(hero_id).iter().any(|entry| entry.item_id == item_id),
            );
            let active_hero = app
                .selected_hero_id
                .as_deref()
                .and_then(|id| app.dataset.heroes.get(id));
            let scroll_id = app.selected_item_id.clone().unwrap_or_default();

            // El selector de ruta queda fuera del scroll para seguir visible
            render_route_bar(ui, &app.dataset, app.selected_item_id.as_deref(), &mut app.selected_route_index);

            let nav = egui::ScrollArea::vertical()
                .id_salt(("main_detail_scroll", scroll_id))
                .auto_shrink([false, false])
                .show(ui, |ui| match app.selected_item_id.as_deref() {
                    Some(item_id) => render_item_detail(
                        ui,
                        DetailContext {
                            dataset: &app.dataset,
                            icons: &mut app.icons,
                            item_id,
                            route_index: &mut app.selected_route_index,
                            owned_items: &app.gsi_snapshot.owned_items,
                            progress: &app.progress,
                            current_gold: None,
                            active_hero,
                            hero_reachable: &app.cached_reachable_main,
                            is_pinned,
                            in_build,
                            to_buy: None,
                            available: &app.available_items,
                            compact: false,
                            show_match_info: false,
                        },
                    ),
                    None => {
                        render_empty(ui);
                        Default::default()
                    }
                })
                .inner;

            if let Some(next_item) = nav.clicked_item_id {
                app.select_main_item(next_item);
            }
            if let Some(next_hero) = nav.clicked_hero_id {
                app.selected_hero_id = Some(next_hero);
            }
            if let Some((pin_id, route_idx)) = nav.toggle_pin_item {
                app.toggle_pin_item(pin_id, route_idx);
            }
            if let (Some((item_id, route_idx)), Some(hero_id)) = (nav.toggle_build_item, app.selected_hero_id.clone()) {
                if in_build == Some(true) {
                    app.edit_build(&hero_id, |build| {
                        if let Some(position) = build.iter().position(|entry| entry.item_id == item_id) {
                            build.remove(position);
                        }
                    });
                } else {
                    app.add_to_build(&hero_id, item_id, route_idx);
                }
            }
        });
}

fn render_souvenir_detail_panel(app: &mut MidwayApp, ui: &mut egui::Ui) {
    let active_hero = app
        .selected_hero_id
        .as_deref()
        .and_then(|id| app.dataset.heroes.get(id));
    let scroll_id = app.selected_souvenir_id.clone().unwrap_or_default();
    let obtained = app
        .selected_souvenir_id
        .as_ref()
        .is_some_and(|id| obtained_souvenirs(app).contains(id));
    let nav = egui::ScrollArea::vertical()
        .id_salt(("souvenir_detail_scroll", scroll_id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            render_souvenir_detail(
                ui,
                &app.dataset,
                &mut app.icons,
                app.selected_souvenir_id.as_deref(),
                active_hero,
                obtained,
            )
        })
        .inner;
    if let (Some(now_obtained), Some(id)) = (nav.set_obtained, app.selected_souvenir_id.clone()) {
        set_souvenir_obtained(app, &id, now_obtained);
    }
    if let Some(hero_id) = nav.clicked_hero_id {
        app.selected_hero_id = Some(hero_id);
    }
}

fn render_catalog(app: &mut MidwayApp, ui: &mut egui::Ui) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(color::BACKGROUND)
                .inner_margin(Margin::same(space::S4 as i8)),
        )
        .show(ui, |ui| {
            let active_hero = app
                .selected_hero_id
                .as_deref()
                .and_then(|id| app.dataset.heroes.get(id));

            ui.horizontal(|ui| {
                ui.label(theme::h3(tr("Catálogo", "Catalog")));
                let scope = active_hero.map_or_else(
                    || tr("todos los héroes", "all heroes").to_owned(),
                    |h| trf!("para {}", "for {}", h.name()),
                );
                ui.label(theme::body_sm(scope).color(color::MUTED_FOREGROUND));
            });
            ui.add_space(space::S2);
            ui.horizontal(|ui| {
                tabs(
                    ui,
                    TabStyle::Segmented,
                    &[
                        (tr("Items", "Items"), CatalogTab::Items),
                        (tr("Recuerdos", "Souvenirs"), CatalogTab::Souvenirs),
                    ],
                    &mut app.catalog_tab,
                );
            });
            ui.add_space(space::S2);

            // En columnas angostas el selector de vista baja a su propia fila
            let stacked = ui.available_width() < SEARCH_MIN_W + LAYOUT_TOGGLE_W;
            if stacked {
                ui.horizontal(|ui| render_layout_toggle(ui, &mut app.main_list_layout));
                ui.add_space(space::S2);
            }
            ui.horizontal(|ui| {
                let toggle_w = if stacked { 0.0 } else { LAYOUT_TOGGLE_W };
                let search_w = (ui.available_width() - toggle_w).max(space::S6);
                let hint = match app.catalog_tab {
                    CatalogTab::Items => tr("Buscar item en español o inglés", "Search item in English or Spanish"),
                    CatalogTab::Souvenirs => tr("Buscar Recuerdo en español o inglés", "Search souvenir in English or Spanish"),
                };
                search_field(ui, &mut app.item_search, hint, search_w);
                if !stacked {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        render_layout_toggle(ui, &mut app.main_list_layout);
                    });
                }
            });
            if app.catalog_tab == CatalogTab::Souvenirs {
                ui.add_space(space::S2);
                ui.horizontal(|ui| {
                    tabs(
                        ui,
                        TabStyle::Segmented,
                        &[
                            (tr("Todos", "All"), ChecklistFilter::All),
                            (tr("Faltan", "Missing"), ChecklistFilter::Pending),
                            (tr("Obtenidos", "Obtained"), ChecklistFilter::Done),
                        ],
                        &mut app.souvenir_filter,
                    );
                });
            }
            ui.add_space(space::S3);

            if app.catalog_tab == CatalogTab::Souvenirs {
                let obtained = obtained_souvenirs(app);
                let mut souvenir_ctx = SouvenirListContext {
                    dataset: &app.dataset,
                    icons: &mut app.icons,
                    active_hero,
                    selected_id: app.selected_souvenir_id.as_deref(),
                    obtained: &obtained,
                    filter: app.souvenir_filter,
                    search_query: &app.item_search,
                    layout: app.main_list_layout,
                };
                if let Some(clicked) = render_souvenir_list(ui, &mut souvenir_ctx) {
                    app.selected_souvenir_id = Some(clicked);
                }
                return;
            }

            // El catalogo no lleva marcas de la build: van en el overlay, la tienda y los arboles
            let no_marks = std::collections::BTreeSet::new();
            let mut list_ctx = ItemListContext {
                id_prefix: "main",
                dataset: &app.dataset,
                icons: &mut app.icons,
                active_hero,
                hero_reachable: &app.cached_reachable_main,
                progress: &app.progress,
                inventory_order: &app.gsi_snapshot.inventory_order,
                used_items: &app.used_items,
                build_pending: &[],
                marked: &no_marks,
                mark: ItemMark::NONE,
                available: &app.available_items,
                hide_unbuildable: false,
                selected_item_id: app.selected_item_id.as_deref(),
                search_query: &app.item_search,
                layout: app.main_list_layout,
                compact: false,
            };

            if let Some(clicked_item) = render_unified_item_list(ui, &mut list_ctx) {
                app.select_main_item(clicked_item);
            }
        });
}

// Historial de partidas: no depende del heroe elegido, asi que ocupa toda la ventana
fn render_matches_view(app: &mut MidwayApp, ui: &mut egui::Ui) {
    egui::Panel::left("matches_list_panel")
        .resizable(true)
        .default_size(MATCH_LIST_DEFAULT_W)
        .min_size(MATCH_LIST_RANGE.0)
        .max_size(MATCH_LIST_RANGE.1)
        .frame(
            egui::Frame::NONE
                .fill(color::BACKGROUND)
                .stroke(Stroke::new(1.0, color::BORDER))
                .inner_margin(Margin::same(space::S4 as i8)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::h3(tr("Partidas", "Matches")));
                ui.label(theme::body_sm(trf!("{} guardadas", "{} saved", app.matches.len())).color(color::MUTED_FOREGROUND));
            });
            ui.add_space(space::S2);
            let search_w = ui.available_width();
            search_field(ui, &mut app.match_search, tr("Buscar partidas por héroe", "Search matches by hero"), search_w);
            ui.add_space(space::S3);
            if let Some(clicked) = render_match_list(
                ui,
                &app.dataset,
                &mut app.icons,
                &app.matches,
                app.selected_match_id.as_deref(),
                &app.match_search,
            ) {
                app.selected_match_id = Some(clicked);
            }
        });

    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(color::BACKGROUND)
                .inner_margin(Margin::same(space::S4 as i8)),
        )
        .show(ui, |ui| {
            let selected = app
                .selected_match_id
                .as_ref()
                .and_then(|id| app.matches.iter().find(|m| &m.id == id));
            if let Some(record) = selected {
                sync_match_players(&mut app.match_players, &app.env.data_root, record, ui.ctx());
            }
            let players = selected.and_then(|record| app.match_players.get(&record.id));
            let scroll_id = app.selected_match_id.clone().unwrap_or_default();
            let retry_players = egui::ScrollArea::vertical()
                .id_salt(("match_detail_scroll", &scroll_id))
                .auto_shrink([false, false])
                .show(ui, |ui| render_match_detail(ui, &app.dataset, &mut app.icons, selected, players))
                .inner;
            // Sin estado guardado, el proximo frame vuelve a consultar
            if retry_players {
                app.match_players.remove(&scroll_id);
            }
        });
}

pub fn render_layout_toggle(ui: &mut egui::Ui, layout: &mut ItemListLayout) {
    let options = [(tr("Grilla", "Grid"), ItemListLayout::Grid), (tr("Lista", "List"), ItemListLayout::List)];
    tabs(ui, TabStyle::Segmented, &options, layout);
}
