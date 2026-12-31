//! Ventana "Novedades": que trajo cada version de la app. Se abre desde la barra inferior y, una
//! sola vez, al abrir la app con una version nueva.

use eframe::egui::{self, Color32, Margin, Stroke, Vec2};

use crate::changelog::{Change, ChangeKind, RELEASES, Release};
use crate::i18n::{pick, tr};
use crate::trf;
use crate::ui::MidwayApp;
use crate::ui::matches::format_day;
use crate::ui::theme::{self, RADIUS, color, space};
use crate::ui::widgets::{secondary_button, tier_chip};

const MODAL_WIDTH: f32 = 600.0;
// Parte del alto de la ventana principal que ocupa como maximo; el resto de la lista va con scroll
const MODAL_HEIGHT_SHARE: f32 = 0.75;
const KIND_COLUMN_W: f32 = 64.0;
const BACKDROP_ALPHA: u8 = 160;

pub fn render_whats_new(app: &mut MidwayApp, ctx: &egui::Context) {
    if !app.whats_new_open {
        return;
    }
    let max_height = ctx.content_rect().height() * MODAL_HEIGHT_SHARE;
    let modal = egui::Modal::new(egui::Id::unique("whats_new"))
        .backdrop_color(Color32::from_black_alpha(BACKDROP_ALPHA))
        .frame(
            egui::Frame::NONE
                .fill(color::POPOVER)
                .stroke(Stroke::new(1.0, color::BORDER))
                .corner_radius(RADIUS)
                .inner_margin(Margin::same(space::S4 as i8)),
        )
        .show(ctx, |ui| {
            ui.set_width(MODAL_WIDTH);
            ui.set_max_height(max_height);
            let close = ui
                .horizontal(|ui| {
                    ui.label(theme::h3(tr("Novedades", "What's new")));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(secondary_button(tr("Cerrar", "Close"))).clicked()
                    })
                    .inner
                })
                .inner;
            ui.add_space(space::S2);
            egui::ScrollArea::vertical()
                .id_salt("whats_new_scroll")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    // Aire entre el texto y la barra de scroll
                    ui.set_max_width(ui.available_width() - space::S3);
                    for (index, release) in RELEASES.iter().enumerate() {
                        if index > 0 {
                            ui.add_space(space::S2);
                            ui.separator();
                            ui.add_space(space::S2);
                        }
                        render_release(ui, release);
                    }
                });
            close
        });
    if modal.inner || modal.should_close() {
        app.whats_new_open = false;
    }
}

fn render_release(ui: &mut egui::Ui, release: &Release) {
    ui.horizontal(|ui| {
        ui.label(theme::h4(trf!("Versión {}", "Version {}", release.version)));
        let date = &release.date;
        ui.label(theme::caption(format_day(date.year, date.month, date.day)));
    });
    ui.add_space(space::S1);
    for change in release.changes {
        render_change(ui, change);
    }
}

// Columna fija con el tipo de cambio; el texto ocupa el resto y se parte en lineas
fn render_change(ui: &mut egui::Ui, change: &Change) {
    let (word, tone) = match change.kind {
        ChangeKind::Added => (tr("Nuevo", "New"), color::SUCCESS),
        ChangeKind::Changed => (tr("Cambio", "Change"), color::INFO),
        ChangeKind::Fixed => (tr("Arreglo", "Fix"), color::CHART_2),
    };
    ui.horizontal_top(|ui| {
        ui.allocate_ui(Vec2::new(KIND_COLUMN_W, 0.0), |ui| {
            ui.set_width(KIND_COLUMN_W);
            tier_chip(ui, word, tone);
        });
        ui.vertical(|ui| {
            ui.label(theme::body(pick(change.es, change.en)));
        });
    });
}
