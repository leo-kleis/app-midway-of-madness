#![forbid(unsafe_code)]

// CLI del extractor: genera el dataset en la carpeta de datos de la app (o en --out <dir>)

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use log::{error, info};
use midway_overlay::extractor::{ExtractOptions, run};
use midway_overlay::setup::{AppConfig, app_data_dir, find_dota_dir};

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let args: Vec<String> = env::args().collect();
    let skip_icons = args.iter().any(|a| a == "--no-icons");
    let out_dir = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);

    let root = match out_dir.map_or_else(app_data_dir, Ok) {
        Ok(root) => root,
        Err(err) => {
            error!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let config = AppConfig::load(&root);
    let dota_dir = find_dota_dir(&config);

    match run(&ExtractOptions { root: root.clone(), dota_dir, skip_icons }) {
        Ok(summary) => {
            info!(
                "Listo en {}: {} items y {} Recuerdos",
                root.display(),
                summary.items,
                summary.souvenirs
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            error!("La extraccion fallo: {err}");
            ExitCode::FAILURE
        }
    }
}
