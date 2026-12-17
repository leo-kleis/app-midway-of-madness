#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::io::Read;
use std::path::Path;

use log::{info, warn};
use serde_json::Value;
use tiny_http::{Response, Server};

const DEFAULT_BIND_ADDR: &str = "127.0.0.1:3000";
const CAPTURES_DIR: &str = "data/gsi_captures";
const MAX_PAYLOAD_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default, PartialEq, Eq)]
struct StateFingerprint {
    game_state: String,
    custom_game: String,
    hero_name: String,
    items_summary: Vec<String>,
    top_keys: Vec<String>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let bind_addr = env::var("GSI_BIND").unwrap_or_else(|_| DEFAULT_BIND_ADDR.to_string());
    let dump_all = env::args().any(|arg| arg == "--all");

    fs::create_dir_all(CAPTURES_DIR)?;
    let server = Server::http(&bind_addr)
        .map_err(|e| format!("No se pudo iniciar servidor GSI en {bind_addr}: {e}"))?;

    info!("Escuchando Dota 2 GSI en http://{bind_addr}/");
    info!("Las capturas se guardaran en {CAPTURES_DIR}/");
    if dump_all {
        info!("Modo --all activo: guardando cada payload recibido");
    } else {
        info!("Guardando al cambiar estado, heroe, items o claves (usa --all para guardar todos)");
    }

    // Continuar la numeracion para no pisar capturas de sesiones anteriores
    let mut counter = last_capture_number(Path::new(CAPTURES_DIR));
    let mut last_fingerprint: Option<StateFingerprint> = None;

    for mut request in server.incoming_requests() {
        let mut body = String::new();
        let read_res = request
            .as_reader()
            .take(MAX_PAYLOAD_BYTES)
            .read_to_string(&mut body);

        let _ = request.respond(Response::from_string("ok"));

        match read_res {
            Err(err) => {
                warn!("Error leyendo body HTTP: {err}");
                continue;
            }
            Ok(read) if read as u64 >= MAX_PAYLOAD_BYTES => {
                warn!("Payload de {read} bytes supera el limite de {MAX_PAYLOAD_BYTES}; se descarta");
                continue;
            }
            Ok(_) => {}
        }
        if body.trim().is_empty() {
            continue;
        }

        let parsed: Value = match serde_json::from_str(&body) {
            Ok(v) => v,
            Err(err) => {
                warn!("Payload no es JSON valido: {err}");
                continue;
            }
        };

        let fp = build_fingerprint(&parsed);
        let changed = last_fingerprint.as_ref() != Some(&fp);

        if dump_all || changed {
            counter += 1;
            let file_path = Path::new(CAPTURES_DIR).join(format!("capture_{counter:04}.json"));
            let pretty = serde_json::to_string_pretty(&parsed)?;
            if let Err(err) = fs::write(&file_path, pretty) {
                warn!("No se pudo guardar {}: {err}", file_path.display());
                continue;
            }

            print_summary(counter, &parsed, &fp, &file_path);
            last_fingerprint = Some(fp);
        }
    }

    Ok(())
}

fn last_capture_number(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|e| {
                    e.file_name()
                        .to_str()?
                        .strip_prefix("capture_")?
                        .strip_suffix(".json")?
                        .parse::<u64>()
                        .ok()
                })
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn build_fingerprint(v: &Value) -> StateFingerprint {
    let game_state = get_str(v, &["map", "game_state"]).unwrap_or_default();
    let custom_game = get_str(v, &["map", "customgamename"]).unwrap_or_default();
    let hero_name = get_str(v, &["hero", "name"]).unwrap_or_default();

    let mut top_keys: Vec<String> = v
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    top_keys.sort();

    let items_summary = extract_items_list(v);

    StateFingerprint {
        game_state,
        custom_game,
        hero_name,
        items_summary,
        top_keys,
    }
}

fn extract_items_list(v: &Value) -> Vec<String> {
    let mut items = Vec::new();
    let Some(obj) = v.get("items").and_then(Value::as_object) else {
        return items;
    };

    for (slot, entry) in obj {
        if let Some(name) = entry.get("name").and_then(Value::as_str)
            && name != "empty"
            && !name.is_empty()
        {
            items.push(format!("{slot}:{name}"));
        }
    }
    items.sort();
    items
}

fn print_summary(counter: u64, v: &Value, fp: &StateFingerprint, path: &Path) {
    let map_name = get_str(v, &["map", "name"]).unwrap_or_else(|| "-".to_string());
    let gold = v
        .get("player")
        .and_then(|p| p.get("gold"))
        .and_then(Value::as_i64)
        .map(|g| g.to_string())
        .unwrap_or_else(|| "-".to_string());
    let hero_lvl = v
        .get("hero")
        .and_then(|h| h.get("level"))
        .and_then(Value::as_i64)
        .map(|l| l.to_string())
        .unwrap_or_else(|| "-".to_string());

    println!("\n--- Captura #{counter} -> {} ---", path.display());
    println!("  claves top-level : {:?}", fp.top_keys);
    println!(
        "  mapa             : {} | custom={} | state={}",
        map_name,
        if fp.custom_game.is_empty() {
            "-"
        } else {
            &fp.custom_game
        },
        if fp.game_state.is_empty() {
            "-"
        } else {
            &fp.game_state
        }
    );
    println!(
        "  heroe            : {} (lvl {}) | oro={}",
        if fp.hero_name.is_empty() {
            "-"
        } else {
            &fp.hero_name
        },
        hero_lvl,
        gold
    );
    if fp.items_summary.is_empty() {
        println!("  items            : (ninguno)");
    } else {
        println!("  items            : {}", fp.items_summary.join(", "));
    }
}

fn get_str(v: &Value, path: &[&str]) -> Option<String> {
    let mut cur = v;
    for key in path {
        cur = cur.get(*key)?;
    }
    cur.as_str().map(str::to_string)
}
