//! Envoltura de la app: la primera vez (sin dataset) prepara los datos con una pantalla de
//! espera y despues entrega el control a `MidwayApp`. Un solo bucle de eventos para todo.

use eframe::egui::{self, Margin};

use crate::i18n::tr;
use crate::models::MidwayDataset;
use crate::ui::theme::{self, color, space};
use crate::ui::updates::{ExtractionResult, JobSlot, spawn_extraction, take};
use crate::ui::widgets::{primary_button, secondary_button};
use crate::ui::{MidwayApp, StartParts};

const SPINNER_SIZE: f32 = 28.0;
const MESSAGE_MAX_WIDTH: f32 = 520.0;

enum Stage {
    Preparing(JobSlot<ExtractionResult>),
    Ready(Box<MidwayApp>),
    Failed(String),
}

pub struct AppShell {
    stage: Stage,
    // Se entregan a MidwayApp cuando hay datos; se conservan si la preparacion falla
    parts: Option<StartParts>,
}

impl AppShell {
    pub fn new(ctx: &egui::Context, parts: StartParts, dataset: Option<MidwayDataset>) -> Self {
        match dataset {
            Some(dataset) => Self {
                stage: Stage::Ready(Box::new(MidwayApp::new(ctx, dataset, parts))),
                parts: None,
            },
            None => {
                let slot = spawn_extraction(parts.env.data_root.clone(), parts.env.dota_dir.clone(), ctx.clone());
                Self {
                    stage: Stage::Preparing(slot),
                    parts: Some(parts),
                }
            }
        }
    }

    fn retry(&mut self, ctx: &egui::Context) {
        if let Some(parts) = &self.parts {
            let slot = spawn_extraction(parts.env.data_root.clone(), parts.env.dota_dir.clone(), ctx.clone());
            self.stage = Stage::Preparing(slot);
        }
    }
}

impl eframe::App for AppShell {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Stage::Ready(app) = &mut self.stage {
            app.save_prefs_now();
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Stage::Ready(app) = &mut self.stage {
            app.logic(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Stage::Preparing(slot) = &self.stage
            && let Some(result) = take(slot)
        {
            self.stage = match (result, self.parts.take()) {
                (Ok(dataset), Some(parts)) => Stage::Ready(Box::new(MidwayApp::new(&ctx, dataset, parts))),
                (Ok(_), None) => Stage::Failed(tr("Faltan datos de arranque.", "Startup data is missing.").to_owned()),
                (Err(err), parts) => {
                    self.parts = parts;
                    Stage::Failed(err)
                }
            };
        }

        match &mut self.stage {
            Stage::Ready(app) => app.ui(ui, frame),
            Stage::Preparing(_) => render_preparing(ui),
            Stage::Failed(err) => {
                let err = err.clone();
                if render_failed(ui, &err) {
                    self.retry(&ctx);
                }
            }
        }
    }
}

fn centered(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(color::BACKGROUND).inner_margin(Margin::same(space::S6 as i8)))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.3);
                ui.set_max_width(MESSAGE_MAX_WIDTH);
                content(ui);
            });
        });
}

fn render_preparing(ui: &mut egui::Ui) {
    centered(ui, |ui| {
        ui.add(egui::Spinner::new().size(SPINNER_SIZE).color(color::PRIMARY));
        ui.add_space(space::S4);
        ui.label(theme::h3(tr("Preparando los datos", "Preparing the data")));
        ui.add_space(space::S2);
        ui.label(theme::body(tr(
            "Leyendo tu instalación de Dota 2 y descargando el pool de items. La primera vez tarda alrededor de un minuto.",
            "Reading your Dota 2 installation and downloading the item pool. The first time takes about a minute.",
        )).color(color::MUTED_FOREGROUND));
    });
}

// Devuelve true si el usuario pidio reintentar
fn render_failed(ui: &mut egui::Ui, err: &str) -> bool {
    let mut retry = false;
    centered(ui, |ui| {
        ui.label(theme::h3(tr("No se pudieron preparar los datos", "The data could not be prepared")));
        ui.add_space(space::S2);
        ui.label(theme::body(err).color(color::MUTED_FOREGROUND));
        ui.add_space(space::S2);
        ui.label(theme::caption(tr(
            "Revisa tu conexión a internet: un archivo se descarga del repositorio GameTracking-Dota2.",
            "Check your internet connection: one file is downloaded from the GameTracking-Dota2 repository.",
        )));
        ui.add_space(space::S4);
        ui.horizontal(|ui| {
            if ui.add(primary_button(tr("Reintentar", "Retry"))).clicked() {
                retry = true;
            }
            if ui.add(secondary_button(tr("Cerrar", "Close"))).clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    });
    retry
}
