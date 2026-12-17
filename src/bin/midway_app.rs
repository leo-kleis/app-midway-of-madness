#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::VecDeque;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use eframe::egui;
use global_hotkey::hotkey::{Code, HotKey};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use log::{error, info, warn};
use midway_overlay::gsi::{DEFAULT_GSI_BIND, GsiState, spawn_gsi_listener};
use midway_overlay::history::{HistorySignal, MatchRecorder};
use midway_overlay::i18n::{self, tr};
use midway_overlay::setup::{
    AppConfig, app_data_dir, dataset_path, find_dota_dir, is_valid_dota_dir, load_dataset,
};
use midway_overlay::ui::shell::AppShell;
use midway_overlay::ui::{AppEnvironment, HotkeyAction, HotkeySetup, HotkeyStatus, StartParts, theme};
use midway_overlay::single_instance;
use midway_overlay::updater::finish_previous_update;
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

const APP_ID: &str = "Midway of Madness Overlay";
const WINDOW_TITLE: &str = "Midway of Madness";
const LOG_FILE_NAME: &str = "midway_app.log";
// Info de la app; de las dependencias solo advertencias. wgpu_hal solo errores: el cargador de
// Vulkan avisa por capas huerfanas en el registro de Windows, sin efecto en la app.
// RUST_LOG reemplaza este filtro.
const DEFAULT_LOG_FILTER: &str = "warn,wgpu_hal=error,midway_app=info,midway_overlay=info";
const MAIN_WINDOW_SIZE: [f32; 2] = [1280.0, 800.0];
const MAIN_WINDOW_MIN_SIZE: [f32; 2] = [960.0, 600.0];
const ERROR_WINDOW_SIZE: [f32; 2] = [560.0, 240.0];

fn main() -> eframe::Result {
    let data_root = match app_data_dir() {
        Ok(root) => root,
        Err(message) => {
            init_logging(None);
            error!("{message}");
            return run_error_window(message);
        }
    };
    init_logging(Some(&data_root));
    finish_previous_update();

    // Se mantiene tomado hasta que la app se cierra
    let Some(_instance_lock) = single_instance::acquire(&data_root) else {
        info!("La app ya esta abierta: se trae su ventana al frente y esta instancia se cierra");
        single_instance::focus_existing(WINDOW_TITLE);
        return Ok(());
    };

    let mut config = AppConfig::load(&data_root);
    i18n::set_language(config.language);

    // Sin Dota 2 la app no tiene de donde sacar los datos: si el usuario no lo indica, se cierra
    let Some(dota_dir) = resolve_dota_dir(&mut config, &data_root) else {
        info!("No se eligio una carpeta de Dota 2; la app se cierra");
        return Ok(());
    };

    // Sin dataset (primera vez) o ilegible: la app lo prepara al abrir
    let dataset = if dataset_path(&data_root).is_file() {
        load_dataset(&data_root)
            .inspect_err(|err| warn!("{err}; se volvera a extraer"))
            .ok()
    } else {
        None
    };

    let gsi_bind = env::var("GSI_BIND").unwrap_or_else(|_| DEFAULT_GSI_BIND.to_string());
    let gsi_shared = Arc::new(Mutex::new(GsiState::default()));
    let pending_hotkeys = Arc::new(Mutex::new(VecDeque::new()));

    let history_signal = HistorySignal::default();
    let recorder = MatchRecorder::new(&data_root, history_signal.clone());

    // Donde y de que tamano quedo la ventana la ultima vez
    let (main_pos, main_size) = match config.ui.main_window {
        Some(geo) => (
            Some([geo.x, geo.y]),
            [geo.width.max(MAIN_WINDOW_MIN_SIZE[0]), geo.height.max(MAIN_WINDOW_MIN_SIZE[1])],
        ),
        None => (None, MAIN_WINDOW_SIZE),
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(WINDOW_TITLE)
        .with_icon(theme::app_icon())
        .with_inner_size(main_size)
        .with_min_inner_size(MAIN_WINDOW_MIN_SIZE);
    if let Some(pos) = main_pos {
        viewport = viewport.with_position(pos);
    }

    let native_options = eframe::NativeOptions {
        viewport: viewport
            // La configuracion de OpenGL (con canal alfa) se elige con la ventana raiz y la
            // comparten el overlay y los arboles fijados. Los paneles de la ventana principal
            // la cubren entera, asi que ella se sigue viendo opaca.
            .with_transparent(true),
        // Con wgpu en Windows las ventanas secundarias se mezclan contra blanco: no hay
        // transparencia real. OpenGL (glow) si compone con lo que hay detras.
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        APP_ID,
        native_options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);

            let ctx_for_gsi = cc.egui_ctx.clone();
            spawn_gsi_listener(gsi_bind.clone(), Arc::clone(&gsi_shared), Some(recorder), move || {
                ctx_for_gsi.request_repaint();
            });

            let hotkeys = setup_global_hotkeys(Arc::clone(&pending_hotkeys), cc.egui_ctx.clone());
            let parts = StartParts {
                env: AppEnvironment {
                    data_root,
                    dota_dir,
                    config,
                },
                gsi_shared,
                gsi_bind,
                pending_hotkeys,
                hotkeys,
                history_signal,
            };
            Ok(Box::new(AppShell::new(&cc.egui_ctx, parts, dataset)))
        }),
    )
}

// Ruta guardada, DOTA2_DIR o bibliotecas de Steam; si no aparece, se le pide al usuario
fn resolve_dota_dir(config: &mut AppConfig, data_root: &Path) -> Option<PathBuf> {
    let dota_dir = find_dota_dir(config).or_else(ask_for_dota_dir)?;
    if config.dota_dir.as_deref() != Some(dota_dir.as_path()) {
        config.dota_dir = Some(dota_dir.clone());
        if let Err(err) = config.save(data_root) {
            warn!("No se pudo guardar la ruta de Dota 2: {err}");
        }
    }
    Some(dota_dir)
}

fn ask_for_dota_dir() -> Option<PathBuf> {
    let proceed = MessageDialog::new()
        .set_level(MessageLevel::Info)
        .set_title(WINDOW_TITLE)
        .set_description(tr(
            "No encontramos Dota 2 en las bibliotecas de Steam.\n\nElige la carpeta \"dota 2 beta\" (por ejemplo Steam\\steamapps\\common\\dota 2 beta). Si cancelas, la app se cierra.",
            "Dota 2 was not found in your Steam libraries.\n\nChoose the \"dota 2 beta\" folder (for example Steam\\steamapps\\common\\dota 2 beta). If you cancel, the app closes.",
        ))
        .set_buttons(MessageButtons::OkCancel)
        .show();
    if proceed != MessageDialogResult::Ok {
        return None;
    }
    loop {
        let chosen = FileDialog::new()
            .set_title(tr("Elige la carpeta de Dota 2", "Choose the Dota 2 folder"))
            .pick_folder()?;
        if is_valid_dota_dir(&chosen) {
            return Some(chosen);
        }
        let retry = MessageDialog::new()
            .set_level(MessageLevel::Warning)
            .set_title(WINDOW_TITLE)
            .set_description(tr(
                "Esa carpeta no es Dota 2: falta game\\dota\\pak01_dir.vpk. ¿Quieres elegir otra?",
                "That folder is not Dota 2: game\\dota\\pak01_dir.vpk is missing. Choose another one?",
            ))
            .set_buttons(MessageButtons::OkCancel)
            .show();
        if retry != MessageDialogResult::Ok {
            return None;
        }
    }
}

// En release no hay consola (windows_subsystem), asi que el log va a la carpeta de datos
fn init_logging(data_root: Option<&Path>) {
    let mut builder = env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or(DEFAULT_LOG_FILTER),
    );
    if !cfg!(debug_assertions)
        && let Some(path) = data_root.map(|root| root.join(LOG_FILE_NAME))
        && let Ok(file) = fs::File::create(path)
    {
        builder.target(env_logger::Target::Pipe(Box::new(file)));
    }
    builder.init();
}

fn run_error_window(message: String) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_icon(theme::app_icon())
            .with_inner_size(ERROR_WINDOW_SIZE)
            .with_resizable(false),
        ..Default::default()
    };
    let mut theme_installed = false;
    eframe::run_ui_native(APP_ID, options, move |ui, _frame| {
        if !theme_installed {
            theme::install(ui.ctx());
            theme_installed = true;
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme::color::BACKGROUND)
                    .inner_margin(egui::Margin::same(theme::space::S6 as i8)),
            )
            .show(ui, |ui| {
                ui.label(theme::h3(tr("No se pudo abrir la app", "The app could not start")));
                ui.add_space(theme::space::S2);
                ui.label(theme::body(&message));
                ui.add_space(theme::space::S4);
                if ui.button(tr("Cerrar", "Close")).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
    })
}

fn setup_global_hotkeys(
    pending: Arc<Mutex<VecDeque<HotkeyAction>>>,
    egui_ctx: egui::Context,
) -> HotkeySetup {
    let manager = match GlobalHotKeyManager::new() {
        Ok(m) => m,
        Err(err) => {
            warn!("Hotkeys globales no disponibles: {err}");
            return HotkeySetup {
                manager: None,
                status: HotkeyStatus::Unavailable,
            };
        }
    };

    let hk_toggle = HotKey::new(None, Code::F6);
    let hk_click = HotKey::new(None, Code::F7);

    if let Err(err) = manager.register_all(&[hk_toggle, hk_click]) {
        warn!("No se pudieron registrar F6 y F7: {err}");
        // Si una tecla si quedo registrada, se libera: nadie la escucharia y dejaria de
        // funcionar en las demas aplicaciones
        for hotkey in [hk_toggle, hk_click] {
            let _ = manager.unregister(hotkey);
        }
        return HotkeySetup {
            manager: Some(manager),
            status: HotkeyStatus::Taken,
        };
    }

    let id_toggle = hk_toggle.id();
    let id_click = hk_click.id();

    thread::spawn(move || {
        let receiver = GlobalHotKeyEvent::receiver();
        while let Ok(event) = receiver.recv() {
            if event.state != HotKeyState::Pressed {
                continue;
            }
            let action = if event.id == id_toggle {
                HotkeyAction::ToggleOverlay
            } else if event.id == id_click {
                HotkeyAction::ToggleClickThrough
            } else {
                continue;
            };

            if let Ok(mut queue) = pending.lock() {
                queue.push_back(action);
            }
            egui_ctx.request_repaint();
        }
    });

    HotkeySetup {
        manager: Some(manager),
        status: HotkeyStatus::Active,
    }
}

