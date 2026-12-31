//! Pestana "Partidas": historial grabado desde Game State Integration.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2};
use jiff::Timestamp;
use serde_json::Value;

use crate::history::{
    EVENT_CLOCK_KEY, FRAGILE_EGG, HERO_SLOT_COUNT, ItemEvent, ItemEventKind, MatchRecord, MatchResult, local_parts,
    system_message,
};
use crate::i18n::{is_english, tr};
use crate::models::{HeroPool, MidwayDataset, SouvenirEntry, fold_for_search};
use crate::opendota::{FetchError, MatchPlayers, PublicPlayer, load_cached};
use crate::tree::{find_hero_by_internal_name, normalize_query};
use crate::trf;
use crate::ui::icons::{IconCache, IconFrame, draw_icon_widget, paint_framed_icon};
use crate::ui::theme::{self, RADIUS, color, size, space};
use crate::ui::updates::{PlayersState, spawn_players_fetch, take};
use crate::ui::widgets::{
    decorate_interactive, paint_status_tag, paint_truncated, secondary_button, section_card, status_tag,
};

const ROW_H: f32 = 52.0;
const ROW_PORTRAIT: Vec2 = Vec2::new(64.0, 36.0);
const HEADER_PORTRAIT: Vec2 = Vec2::new(96.0, 54.0);
const TIMELINE_ICON: Vec2 = Vec2::new(32.0, 23.0);
// Casillas del inventario con la proporcion de los iconos de Dota (88x64)
const INVENTORY_SLOT: Vec2 = Vec2::new(66.0, 48.0);
const BACKPACK_SLOT: Vec2 = Vec2::new(55.0, 40.0);
const INVENTORY_COLUMNS: usize = 3;
const MAIN_SLOT_COUNT: usize = 6;
const SLOT_GAP: f32 = 4.0;
const RIGHT_COLUMN_W: f32 = 150.0;
const MONTHS_ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const RELIC_MARKER: &str = "dark_carnival_relic_";
// Dota informa el Fragmento de Aghanim como un efecto permanente del heroe
const AGHANIMS_SHARD_MODIFIER: &str = "modifier_item_aghanims_shard";
const AGHANIMS_SHARD_ITEM: &str = "item_aghanims_shard";
// Una partida en curso todavia no tiene datos publicos: se consulta al terminar o, si quedo
// incompleta, pasado este tiempo desde su ultimo dato
const PUBLIC_DATA_SETTLE_SECS: i64 = 5 * 60;
const PLAYER_ITEM_SLOT: Vec2 = Vec2::new(44.0, 32.0);
// Dota puede informar el armado y la desaparicion de los componentes en paquetes seguidos
const CRAFT_CLOCK_TOLERANCE: i64 = 1;

pub fn format_date(unix: i64) -> String {
    let Some(t) = local_parts(unix) else {
        return String::new();
    };
    let day = format_day(t.year, t.month, t.day);
    if is_english() {
        let (hour12, suffix) = match t.hour {
            0 => (12, "AM"),
            1..=11 => (t.hour, "AM"),
            12 => (12, "PM"),
            h => (h - 12, "PM"),
        };
        format!("{day}, {hour12}:{:02} {suffix}", t.minute)
    } else {
        format!("{day}, {:02}:{:02}", t.hour, t.minute)
    }
}

// Fecha sin hora: "30 dic 2026" o "Dec 30, 2026"
pub fn format_day(year: i16, month: i8, day: i8) -> String {
    let month = (month.clamp(1, 12) - 1) as usize;
    if is_english() {
        format!("{} {day}, {year}", MONTHS_EN[month])
    } else {
        format!("{day} {} {year}", MONTHS_ES[month])
    }
}

fn format_clock(secs: i64) -> String {
    let secs = secs.max(0);
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub fn hero_display(dataset: &MidwayDataset, record: &MatchRecord) -> (String, Option<String>) {
    match find_hero_by_internal_name(dataset, &record.hero) {
        Some(hero) => (hero.name().to_owned(), hero.icon_path.clone()),
        None => (record.hero.trim_start_matches("npc_dota_hero_").replace('_', " "), None),
    }
}

// (texto, color de relleno, color del texto) del estado de la partida
fn result_tag(record: &MatchRecord) -> (&'static str, egui::Color32, egui::Color32) {
    if !record.finished {
        return (tr("Incompleta", "Incomplete"), color::SECONDARY, color::FOREGROUND);
    }
    match record.result {
        MatchResult::Win => (tr("Victoria", "Victory"), color::SUCCESS, color::SUCCESS_FOREGROUND),
        MatchResult::Loss => (tr("Derrota", "Defeat"), color::DESTRUCTIVE, color::DESTRUCTIVE_FOREGROUND),
        MatchResult::Unknown => (tr("Sin resultado", "No result"), color::SECONDARY, color::FOREGROUND),
    }
}

pub fn render_match_list(
    ui: &mut egui::Ui,
    dataset: &MidwayDataset,
    icons: &mut IconCache,
    matches: &[MatchRecord],
    selected_id: Option<&str>,
    search: &str,
) -> Option<String> {
    let query = normalize_query(search);
    let visible: Vec<&MatchRecord> = matches
        .iter()
        .filter(|m| {
            // El heroe se busca por su nombre en los dos idiomas; uno que ya no esta en los
            // datos, por el nombre con que se muestra
            query.is_empty()
                || match find_hero_by_internal_name(dataset, &m.hero) {
                    Some(hero) => hero.search_key.contains(&query),
                    None => fold_for_search(&hero_display(dataset, m).0).contains(&query),
                }
        })
        .collect();

    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt("match_list_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if matches.is_empty() {
                ui.add_space(space::S4);
                ui.label(theme::body(tr("Todavía no hay partidas guardadas.", "No matches saved yet.")));
                ui.label(theme::caption(tr(
                    "Se registran solas cuando juegas Midway of Madness con la app abierta.",
                    "They are recorded automatically when you play Midway of Madness with the app open.",
                )));
                return;
            }
            if visible.is_empty() {
                ui.add_space(space::S4);
                ui.label(theme::body(tr("Ninguna partida coincide con la búsqueda.", "No match fits the search.")));
                return;
            }
            ui.label(theme::caption(trf!("{} partidas", "{} matches", visible.len())));
            ui.add_space(space::S1);
            let egui_ctx = ui.ctx().clone();
            for record in visible {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
                let selected = selected_id == Some(record.id.as_str());
                let painter = ui.painter();
                if selected || resp.hovered() {
                    painter.rect_filled(rect, RADIUS, color::ACCENT);
                }
                if selected {
                    painter.rect_stroke(rect, RADIUS, Stroke::new(1.5, color::PRIMARY), egui::StrokeKind::Inside);
                }
                decorate_interactive(ui, rect, &resp);

                let (hero_name, hero_icon) = hero_display(dataset, record);
                let portrait = Rect::from_min_size(
                    Pos2::new(rect.left() + space::S1_5, rect.center().y - ROW_PORTRAIT.y * 0.5),
                    ROW_PORTRAIT,
                );
                let tex = icons.get(&egui_ctx, hero_icon.as_deref());
                paint_framed_icon(ui.painter(), portrait, tex, &hero_name, &IconFrame::new(color::BORDER).width(0.0));

                let text_x = portrait.right() + space::S2;
                let text_w = rect.right() - RIGHT_COLUMN_W - text_x;
                paint_truncated(
                    ui.painter(),
                    Pos2::new(text_x, rect.center().y - 1.0),
                    Align2::LEFT_BOTTOM,
                    &hero_name,
                    theme::semibold_font(size::BODY_SM),
                    color::FOREGROUND,
                    text_w,
                );
                paint_truncated(
                    ui.painter(),
                    Pos2::new(text_x, rect.center().y + 1.0),
                    Align2::LEFT_TOP,
                    &trf!(
                        "{}, duró {}",
                        "{}, lasted {}",
                        format_date(record.started_at),
                        format_clock(record.duration_secs)
                    ),
                    theme::regular_font(size::CAPTION),
                    color::MUTED_FOREGROUND,
                    text_w,
                );

                let (label, fill, fg) = result_tag(record);
                let right = rect.right() - space::S2;
                paint_status_tag(ui.painter(), Pos2::new(right, rect.center().y - 1.0), Align2::RIGHT_BOTTOM, label, fill, fg);
                ui.painter().text(
                    Pos2::new(right, rect.center().y + 3.0),
                    Align2::RIGHT_TOP,
                    trf!("{} de oro", "{} gold", theme::format_gold(record.gold_earned)),
                    theme::mono_font(size::CAPTION),
                    color::MUTED_FOREGROUND,
                );

                if resp.clicked() {
                    clicked = Some(record.id.clone());
                }
            }
        });
    clicked
}

// Trae los jugadores de la partida: recoge una consulta terminada, usa lo ya guardado o, si la
// partida termino y nunca se consulto, la pide a OpenDota
pub fn sync_match_players(
    states: &mut HashMap<String, PlayersState>,
    data_root: &Path,
    record: &MatchRecord,
    ctx: &egui::Context,
) {
    let finished = match states.get(&record.id) {
        Some(PlayersState::Loading(slot)) => take(slot),
        _ => None,
    };
    if let Some(result) = finished {
        let state = match result {
            Ok(players) => PlayersState::Ready(players),
            Err(err) => PlayersState::Failed(err),
        };
        states.insert(record.id.clone(), state);
    }
    if states.contains_key(&record.id) {
        return;
    }
    // Sin id de partida (partidas locales de prueba) no hay nada que consultar
    let Some(match_id) = record.game_match_id.clone() else {
        return;
    };
    if let Some(cached) = load_cached(data_root, &record.id) {
        states.insert(record.id.clone(), PlayersState::Ready(cached));
        return;
    }
    let settled = record.finished || Timestamp::now().as_second() - record.ended_at > PUBLIC_DATA_SETTLE_SECS;
    if settled {
        let job = spawn_players_fetch(data_root.to_path_buf(), record.id.clone(), match_id, ctx.clone());
        states.insert(record.id.clone(), PlayersState::Loading(job));
    }
}

// Devuelve true si el usuario pidio volver a consultar los jugadores
pub fn render_match_detail(
    ui: &mut egui::Ui,
    dataset: &MidwayDataset,
    icons: &mut IconCache,
    record: Option<&MatchRecord>,
    players: Option<&PlayersState>,
) -> bool {
    let Some(record) = record else {
        ui.add_space(space::S6);
        ui.label(theme::h4(tr("Elige una partida", "Pick a match")));
        ui.label(theme::caption(tr(
            "Verás los items en el orden en que los conseguiste, el oro ganado y los eventos registrados.",
            "You will see the items in the order you got them, the gold earned and the recorded events.",
        )));
        return false;
    };
    let names = PlayerNames::new(record, dataset, players);
    let mut retry_players = false;

    let (hero_name, hero_icon) = hero_display(dataset, record);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::S3;
        draw_icon_widget(ui, icons, hero_icon.as_deref(), &hero_name, HEADER_PORTRAIT, &IconFrame::new(color::BORDER).width(0.0));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::S1;
            ui.label(theme::h3(&hero_name));
            ui.label(theme::caption(format_date(record.started_at)));
            ui.horizontal(|ui| {
                let (label, fill, fg) = result_tag(record);
                status_tag(ui, label, fill, fg);
                ui.label(theme::body_sm(trf!("Duración {}", "Duration {}", format_clock(record.duration_secs))));
            });
        });
    });
    ui.add_space(space::S3);

    section_card(ui, tr("Resumen", "Summary"), |ui| {
        let rows: Vec<(&str, String)> = vec![
            (tr("Nivel del héroe", "Hero level"), record.hero_level.to_string()),
            // En este modo se juega contra el entorno: solo las muertes dicen algo
            (tr("Muertes", "Deaths"), record.deaths.to_string()),
            (tr("Oro ganado (sin ventas)", "Gold earned (excluding sales)"), theme::format_gold(record.gold_earned)),
            (tr("Oro por minuto", "Gold per minute"), record.gpm.to_string()),
            (tr("Experiencia por minuto", "Experience per minute"), record.xpm.to_string()),
            (tr("Últimos golpes / denegados", "Last hits / denies"), format!("{} / {}", record.last_hits, record.denies)),
        ];
        egui::Grid::new(("match_summary", &record.id))
            .num_columns(2)
            .spacing([space::S3, space::S1])
            .show(ui, |ui| {
                for (label, value) in rows {
                    ui.label(theme::body_sm(label).color(color::MUTED_FOREGROUND));
                    ui.label(theme::number(value, size::BODY_SM));
                    ui.end_row();
                }
                if let Some(game_id) = &record.game_match_id {
                    ui.label(theme::body_sm(tr("ID de la partida en Dota", "Dota match ID")).color(color::MUTED_FOREGROUND));
                    ui.label(theme::number(game_id, size::BODY_SM));
                    ui.end_row();
                }
                // El icono va siempre con su nombre y el momento en que se consiguio
                if let Some(shard) = record.modifiers.iter().find(|m| m.name == AGHANIMS_SHARD_MODIFIER) {
                    let (name, icon) = item_visual(dataset, AGHANIMS_SHARD_ITEM);
                    ui.label(theme::body_sm(tr("Efecto activo", "Active effect")).color(color::MUTED_FOREGROUND));
                    ui.horizontal(|ui| {
                        let egui_ctx = ui.ctx().clone();
                        let (rect, _) = ui.allocate_exact_size(TIMELINE_ICON, Sense::hover());
                        let tex = icons.get(&egui_ctx, icon);
                        paint_framed_icon(ui.painter(), rect, tex, &name, &IconFrame::new(color::BORDER));
                        ui.label(theme::body_sm(&name));
                        ui.label(theme::caption(trf!("desde {}", "since {}", format_clock(shard.clock))));
                    });
                    ui.end_row();
                }
            });
    });
    ui.add_space(space::S2);

    if let Some(state) = players {
        retry_players = render_players(ui, dataset, icons, &names, state);
        ui.add_space(space::S2);
    }

    if !record.items.is_empty() {
        section_card(ui, tr("Historial de items", "Item history"), |ui| {
            let combined_into = match_crafted_components(dataset, &record.items);
            let egui_ctx = ui.ctx().clone();
            for (idx, event) in record.items.iter().enumerate() {
                // Los componentes combinados se muestran dentro de la linea del item armado
                if combined_into.contains_key(&idx) || is_hidden_item(dataset, &event.item) {
                    continue;
                }
                let item = dataset.items.get(&event.item);
                let (name, icon) = item_visual(dataset, &event.item);
                // Lo que ya no esta en el inventario va atenuado
                let gone = matches!(event.kind, ItemEventKind::Removed | ItemEventKind::Lost);
                let (kind, kind_color) = match event.kind {
                    ItemEventKind::Acquired => (String::new(), color::FOREGROUND),
                    ItemEventKind::Crafted => {
                        let parts: Vec<String> = combined_into
                            .iter()
                            .filter(|(_, target)| **target == idx)
                            .map(|(&part, _)| part)
                            .collect::<BTreeSet<usize>>()
                            .into_iter()
                            .map(|part| item_display_name(dataset, &record.items[part].item))
                            .collect();
                        let label = if parts.is_empty() {
                            tr("Armado", "Crafted").to_owned()
                        } else {
                            trf!("Armado con {}", "Crafted from {}", join_names(&parts))
                        };
                        (label, color::SUCCESS)
                    }
                    // Partidas guardadas antes de distinguir que paso con el huevo
                    ItemEventKind::Removed if event.item == FRAGILE_EGG => {
                        (tr("Entregado o perdido", "Delivered or lost").to_owned(), color::MUTED_FOREGROUND)
                    }
                    ItemEventKind::Removed => (tr("Vendido o usado", "Sold or used").to_owned(), color::MUTED_FOREGROUND),
                    ItemEventKind::Delivered => {
                        let label = match event.reward_gold {
                            Some(gold) => trf!("Entregado: +{} de oro", "Delivered: +{} gold", theme::format_gold(gold)),
                            None => tr("Entregado", "Delivered").to_owned(),
                        };
                        (label, color::SUCCESS)
                    }
                    ItemEventKind::Lost => (tr("Perdido", "Lost").to_owned(), color::DESTRUCTIVE),
                };
                ui.horizontal(|ui| {
                    ui.label(theme::number(format_clock(event.clock), size::CAPTION).color(color::MUTED_FOREGROUND));
                    let frame = if gone {
                        IconFrame::new(color::BORDER).dimmed(true)
                    } else {
                        IconFrame::new(item.map_or(color::BORDER, theme::item_tier_color))
                    };
                    let (rect, _) = ui.allocate_exact_size(TIMELINE_ICON, Sense::hover());
                    let tex = icons.get(&egui_ctx, icon);
                    paint_framed_icon(ui.painter(), rect, tex, &name, &frame);
                    let name_color = if gone { color::MUTED_FOREGROUND } else { color::FOREGROUND };
                    ui.label(theme::body_sm(&name).color(name_color));
                    if !kind.is_empty() {
                        ui.add(egui::Label::new(theme::caption(kind).color(kind_color)).wrap());
                    }
                });
            }
        });
        ui.add_space(space::S2);
    }

    let slots = final_hero_slots(record);
    if slots.iter().any(|id| !id.is_empty()) {
        section_card(ui, tr("Inventario al final", "Final inventory"), |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(SLOT_GAP);
            let egui_ctx = ui.ctx().clone();
            for row in slots.chunks(INVENTORY_COLUMNS).take(MAIN_SLOT_COUNT / INVENTORY_COLUMNS) {
                ui.horizontal(|ui| {
                    for id in row {
                        paint_inventory_slot(ui, &egui_ctx, dataset, icons, id, INVENTORY_SLOT, false);
                    }
                });
            }
            ui.add_space(space::S1);
            ui.label(theme::caption(tr("Mochila", "Backpack")));
            ui.horizontal(|ui| {
                for id in &slots[MAIN_SLOT_COUNT..] {
                    paint_inventory_slot(ui, &egui_ctx, dataset, icons, id, BACKPACK_SLOT, true);
                }
            });
        });
        ui.add_space(space::S2);
    }

    if !record.events.is_empty() {
        section_card(ui, tr("Eventos", "Events"), |ui| {
            for event in &record.events {
                let kind = event_label(&names, event);
                // Las partidas guardadas antes de EVENT_CLOCK_KEY solo traen game_time
                let time = event
                    .get(EVENT_CLOCK_KEY)
                    .or_else(|| event.get("game_time"))
                    .and_then(Value::as_i64)
                    .map(format_clock)
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label(theme::number(time, size::CAPTION).color(color::MUTED_FOREGROUND));
                    ui.label(theme::body_sm(kind));
                });
            }
        });
        ui.add_space(space::S2);
    }

    if !record.chat.is_empty() {
        section_card(ui, tr("Chat", "Chat"), |ui| {
            for line in &record.chat {
                ui.horizontal_top(|ui| {
                    ui.label(theme::number(format_clock(line.clock), size::CAPTION).color(color::MUTED_FOREGROUND));
                    ui.label(theme::caption(names.label(line.player_id)));
                    ui.add(egui::Label::new(theme::body_sm(&line.message)).wrap());
                });
            }
        });
    }
    retry_players
}

// Partidas grabadas antes de guardar las casillas: se reparten en orden
fn final_hero_slots(record: &MatchRecord) -> Vec<String> {
    let mut slots = if record.final_slots.is_empty() {
        record.final_items.iter().take(HERO_SLOT_COUNT).cloned().collect()
    } else {
        record.final_slots.clone()
    };
    slots.resize(HERO_SLOT_COUNT, String::new());
    slots
}

// Una casilla como en Dota: vacia se ve como hueco oscuro; la mochila va atenuada
fn paint_inventory_slot(
    ui: &mut egui::Ui,
    egui_ctx: &egui::Context,
    dataset: &MidwayDataset,
    icons: &mut IconCache,
    id: &str,
    slot_size: Vec2,
    backpack: bool,
) {
    let (rect, resp) = ui.allocate_exact_size(slot_size, Sense::hover());
    if id.is_empty() || is_hidden_item(dataset, id) {
        ui.painter().rect(rect, RADIUS, color::MUTED, Stroke::new(1.0, color::BORDER), egui::StrokeKind::Inside);
        return;
    }
    let item = dataset.items.get(id);
    let (name, icon) = item_visual(dataset, id);
    let tex = icons.get(egui_ctx, icon);
    let frame = IconFrame::new(item.map_or(color::BORDER, theme::item_tier_color)).dimmed(backpack);
    paint_framed_icon(ui.painter(), rect, tex, &name, &frame);
    resp.on_hover_text(name);
}

// Como se nombra a cada jugador de una partida. Dota solo informa el nombre del jugador local;
// los demas salen de los datos publicos de la partida, si ya se consultaron
struct PlayerNames<'a> {
    record: &'a MatchRecord,
    dataset: &'a MidwayDataset,
    players: Option<&'a MatchPlayers>,
    // Numero del jugador local en eventos y chat
    local: Option<i64>,
}

impl<'a> PlayerNames<'a> {
    fn new(record: &'a MatchRecord, dataset: &'a MidwayDataset, state: Option<&'a PlayersState>) -> Self {
        let players = match state {
            Some(PlayersState::Ready(players)) => Some(players),
            _ => None,
        };
        // Las partidas antiguas no guardaron bien tu numero: se deduce por tu heroe
        let local = record.local_player_id.or_else(|| {
            let hero_id = find_hero_by_internal_name(dataset, &record.hero)?.numeric_id?;
            let mut with_hero = players?.players.iter().filter(|p| p.hero_id == hero_id);
            let only = with_hero.next()?;
            with_hero.next().is_none().then_some(only.player_id)
        });
        Self { record, dataset, players, local }
    }

    fn player(&self, player_id: i64) -> Option<&'a PublicPlayer> {
        self.players?.players.iter().find(|p| p.player_id == player_id)
    }

    fn hero(&self, player: &PublicPlayer) -> Option<&'a HeroPool> {
        self.dataset.heroes.values().find(|h| h.numeric_id == Some(player.hero_id))
    }

    // Tu nombre; el nombre publico de los demas, su heroe si no lo comparten, o su numero
    fn label(&self, player_id: i64) -> String {
        if Some(player_id) == self.local && !self.record.player_name.is_empty() {
            return self.record.player_name.clone();
        }
        let player = self.player(player_id);
        if let Some(name) = player.and_then(|p| p.name.as_deref()) {
            return name.to_owned();
        }
        if Some(player_id) == self.local {
            return tr("Tú", "You").to_owned();
        }
        match player.and_then(|p| self.hero(p)) {
            Some(hero) => hero.name().to_owned(),
            None => trf!("Jugador {}", "Player {}", player_id + 1),
        }
    }
}

// Jugadores de la partida segun OpenDota: heroe, nombre, numeros e items finales. Devuelve true
// si se pidio reintentar la consulta
fn render_players(
    ui: &mut egui::Ui,
    dataset: &MidwayDataset,
    icons: &mut IconCache,
    names: &PlayerNames<'_>,
    state: &PlayersState,
) -> bool {
    let mut retry = false;
    section_card(ui, tr("Jugadores", "Players"), |ui| match state {
        PlayersState::Loading(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::caption(tr("Consultando OpenDota…", "Asking OpenDota…")));
            });
        }
        PlayersState::Failed(err) => {
            let reason = match err {
                FetchError::NotAvailable => tr(
                    "OpenDota todavía no tiene esta partida. Suele aparecer unos minutos después de terminar.",
                    "OpenDota does not have this match yet. It usually shows up a few minutes after it ends.",
                ),
                FetchError::RateLimited => tr(
                    "OpenDota recibió demasiadas consultas. Prueba de nuevo en un minuto.",
                    "OpenDota got too many requests. Try again in a minute.",
                ),
                FetchError::Other(_) => tr(
                    "No se pudo consultar OpenDota. Revisa tu conexión a internet.",
                    "OpenDota could not be reached. Check your internet connection.",
                ),
            };
            ui.add(egui::Label::new(theme::caption(reason)).wrap());
            ui.add_space(space::S1);
            if ui.add(secondary_button(tr("Reintentar", "Retry"))).clicked() {
                retry = true;
            }
        }
        PlayersState::Ready(data) => {
            let mut players: Vec<&PublicPlayer> = data.players.iter().collect();
            players.sort_by_key(|p| p.player_id);
            for player in players {
                render_player(ui, dataset, icons, names, player);
                ui.add_space(space::S2);
            }
            ui.add(
                egui::Label::new(theme::caption(tr(
                    "Datos públicos de OpenDota. Quien no comparte sus partidas aparece con el nombre de su héroe.",
                    "Public data from OpenDota. Players who do not share their matches appear under their hero's name.",
                )))
                .wrap(),
            );
        }
    });
    retry
}

fn render_player(
    ui: &mut egui::Ui,
    dataset: &MidwayDataset,
    icons: &mut IconCache,
    names: &PlayerNames<'_>,
    player: &PublicPlayer,
) {
    let hero = names.hero(player);
    let hero_name = hero.map_or_else(|| tr("Héroe desconocido", "Unknown hero").to_owned(), |h| h.name().to_owned());
    let egui_ctx = ui.ctx().clone();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        let icon = hero.and_then(|h| h.icon_path.as_deref());
        draw_icon_widget(ui, icons, icon, &hero_name, ROW_PORTRAIT, &IconFrame::new(color::BORDER).width(0.0));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::S1;
            ui.horizontal(|ui| {
                let name = names.label(player.player_id);
                // Sin nombre publico el jugador ya se nombra por su heroe: no se repite
                let named_by_hero = name == hero_name;
                ui.label(theme::strong(name, size::BODY_SM));
                if Some(player.player_id) == names.local {
                    status_tag(ui, tr("Tú", "You"), color::SECONDARY, color::FOREGROUND);
                }
                let detail = if named_by_hero { tr("Sin nombre público", "No public name") } else { hero_name.as_str() };
                ui.label(theme::caption(detail));
            });
            ui.label(theme::caption(trf!(
                "Nivel {} · {} muertes · patrimonio de {} de oro",
                "Level {} · {} deaths · net worth {} gold",
                player.level,
                player.deaths,
                theme::format_gold(player.net_worth)
            )));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SLOT_GAP;
                for (numeric_ids, backpack) in [(&player.items, false), (&player.backpack, true)] {
                    for numeric_id in numeric_ids {
                        let id = dataset.item_numeric_ids.get(numeric_id).map_or("", String::as_str);
                        paint_inventory_slot(ui, &egui_ctx, dataset, icons, id, PLAYER_ITEM_SLOT, backpack);
                    }
                    ui.add_space(space::S1);
                }
            });
        });
    });
}

// Texto de un evento, con el jugador al que le paso. Los de sistema traen su tipo y sus
// jugadores en `data`
fn event_label(names: &PlayerNames<'_>, event: &Value) -> String {
    let player = |source: &Value, key: &str| {
        source.get(key).and_then(Value::as_i64).filter(|id| *id >= 0).map(|id| names.label(id))
    };
    let Some(message) = system_message(event) else {
        let kind = event.get("event_type").and_then(Value::as_str).unwrap_or_default();
        return match (kind, player(event, "sender_player_id"), player(event, "receiver_player_id")) {
            ("tip", Some(sender), Some(receiver)) => {
                trf!("{} le dio una propina a {}", "{} tipped {}", sender, receiver)
            }
            _ => kind.replace('_', " "),
        };
    };
    let kind = message.get("type").and_then(Value::as_str).unwrap_or_default();
    let first = player(&message, "playerid1");
    let second = player(&message, "playerid2");
    match (kind, first, second) {
        ("CHAT_MESSAGE_HERO_KILL", Some(victim), Some(killer)) => {
            trf!("{} murió a manos de {}", "{} was killed by {}", victim, killer)
        }
        ("CHAT_MESSAGE_HERO_KILL", Some(victim), None) => trf!("{} murió", "{} died", victim),
        ("CHAT_MESSAGE_HERO_KILL", None, _) => tr("Muerte de un héroe", "Hero killed").to_owned(),
        ("CHAT_MESSAGE_ITEM_PURCHASE", buyer, _) => {
            // El evento nombra el item comprado por su id numerico
            let item = message
                .get("value")
                .and_then(Value::as_u64)
                .and_then(|id| u32::try_from(id).ok())
                .and_then(|id| names.dataset.item_numeric_ids.get(&id))
                .map(|id| item_display_name(names.dataset, id));
            match (buyer, item) {
                (Some(buyer), Some(item)) => trf!("{} compró {}", "{} bought {}", buyer, item),
                (Some(buyer), None) => trf!("{} compró un item", "{} bought an item", buyer),
                (None, _) => tr("Compra de un item", "Item purchase").to_owned(),
            }
        }
        ("CHAT_MESSAGE_DISCONNECT_WAIT_FOR_RECONNECT", Some(who), _) => {
            trf!("{} se desconectó", "{} disconnected", who)
        }
        ("CHAT_MESSAGE_RECONNECT", Some(who), _) => trf!("{} volvió a la partida", "{} reconnected", who),
        (other, who, _) => {
            let label = other.trim_start_matches("CHAT_MESSAGE_").replace('_', " ").to_lowercase();
            match who {
                Some(who) => format!("{who}: {label}"),
                None => label,
            }
        }
    }
}

// Nombre e icono de un item de una partida: del catalogo o, si no esta ahi (el Huevo fragil), de
// los items del evento
// Items que el juego trae sin icono (definiciones a medio hacer): la app no los muestra
fn is_hidden_item(dataset: &MidwayDataset, id: &str) -> bool {
    match (dataset.items.get(id), dataset.event_items.get(id)) {
        (Some(item), _) => item.icon_path.is_none(),
        (None, Some(item)) => item.icon_path.is_none(),
        (None, None) => false,
    }
}

fn item_visual<'a>(dataset: &'a MidwayDataset, id: &str) -> (String, Option<&'a str>) {
    if let Some(item) = dataset.items.get(id) {
        (item.name().to_owned(), item.icon_path.as_deref())
    } else if let Some(item) = dataset.event_items.get(id) {
        (item.name().to_owned(), item.icon_path.as_deref())
    } else {
        (id.trim_start_matches("item_").replace('_', " "), None)
    }
}

fn item_display_name(dataset: &MidwayDataset, id: &str) -> String {
    item_visual(dataset, id).0
}

fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} {} {}", rest.join(", "), tr("y", "and"), last),
    }
}

// Todo lo que puede terminar dentro de un item, en cualquiera de sus rutas y niveles
fn item_ingredients(dataset: &MidwayDataset, item_id: &str, out: &mut BTreeSet<String>) {
    let Some(item) = dataset.items.get(item_id) else {
        return;
    };
    for route in &item.recipes {
        for comp in &route.components {
            if out.insert(comp.clone()) {
                item_ingredients(dataset, comp, out);
            }
        }
    }
}

// Para cada item que desaparece justo cuando se arma otro del que es ingrediente, el indice
// del evento de armado al que pertenece. Lo que no calza queda como vendido o usado
fn match_crafted_components(dataset: &MidwayDataset, events: &[ItemEvent]) -> HashMap<usize, usize> {
    let mut combined = HashMap::new();
    for (crafted_idx, crafted) in events.iter().enumerate() {
        if crafted.kind != ItemEventKind::Crafted {
            continue;
        }
        let mut ingredients = BTreeSet::new();
        item_ingredients(dataset, &crafted.item, &mut ingredients);
        for (idx, event) in events.iter().enumerate() {
            if event.kind == ItemEventKind::Removed
                && (event.clock - crafted.clock).abs() <= CRAFT_CLOCK_TOLERANCE
                && ingredients.contains(&event.item)
                && !combined.contains_key(&idx)
            {
                combined.insert(idx, crafted_idx);
            }
        }
    }
    combined
}

// "modifier_item_dark_carnival_relic_eldwurms_heart" -> nombre del Recuerdo, si existe
pub fn souvenir_for_modifier<'a>(dataset: &'a MidwayDataset, modifier: &str) -> Option<&'a SouvenirEntry> {
    let start = modifier.find(RELIC_MARKER)?;
    let relic = &modifier[start..];
    dataset
        .souvenirs
        .values()
        .find(|s| s.id.ends_with(relic) || relic.starts_with(s.id.trim_start_matches("item_")))
}
