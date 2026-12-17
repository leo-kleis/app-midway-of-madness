//! Actualizacion de la app desde las versiones publicadas en GitHub: revisa si hay una mas nueva
//! y, cuando el usuario lo pide, descarga el ejecutable, lo deja en el lugar del actual y
//! reinicia la app.

use std::env;
use std::fs;
use std::io;
use std::path::Path;
use std::process::{self, Command};

use log::{info, warn};
use ureq::http::header::CONTENT_LENGTH;
use ureq::{Agent, ResponseExt};

use crate::freshness::USER_AGENT;

const RELEASES_HOST: &str = "github.com";
// Repositorio publico donde se publican las versiones (dueno/nombre)
const REPOSITORY: &str = "leo-kleis/app-midway-of-madness";
// Nombre del ejecutable adjunto a cada version
const RELEASE_ASSET: &str = "midway_app.exe";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const TAG_PREFIX: char = 'v';
const EXE_MAX_BYTES: u64 = 256 * 1024 * 1024;
// Todo ejecutable de Windows empieza con estas dos letras
const EXE_SIGNATURE: &[u8] = b"MZ";
// Nombres del ejecutable nuevo mientras se descarga y del anterior mientras termina de cerrarse
const NEW_EXE_EXTENSION: &str = "new.exe";
const OLD_EXE_EXTENSION: &str = "old.exe";
// La app recien actualizada arranca con esta marca seguida del id de proceso de la anterior, y
// espera a que esa termine de cerrarse (suelta el puerto de Dota y los atajos F6 y F7)
const AFTER_UPDATE_FLAG: &str = "--after-update";

#[derive(Debug, Clone)]
pub struct AvailableUpdate {
    pub version: String,
    download_url: String,
}

// La ultima version publicada, si es mas nueva que la que esta corriendo. Se lee de la pagina
// publica de versiones, que redirige a la mas reciente: la API de GitHub solo admite 60
// consultas anonimas por hora por conexion, compartidas con cualquier otro programa del equipo
pub fn check_latest(agent: &Agent) -> Result<Option<AvailableUpdate>, String> {
    let url = format!("https://{RELEASES_HOST}/{REPOSITORY}/releases/latest");
    let response = agent
        .head(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|err| err.to_string())?;
    let latest = response.get_uri();
    // Sin versiones publicadas la pagina no redirige a ninguna
    let tag_path = format!("/{REPOSITORY}/releases/tag/");
    let Some(tag) = latest.path().strip_prefix(&tag_path).filter(|_| latest.host() == Some(RELEASES_HOST))
    else {
        return Ok(None);
    };

    let version = tag.trim_start_matches(TAG_PREFIX).to_owned();
    let is_newer = match (parse_version(&version), parse_version(CURRENT_VERSION)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    };
    Ok(is_newer.then(|| AvailableUpdate {
        version,
        download_url: format!("https://{RELEASES_HOST}/{REPOSITORY}/releases/download/{tag}/{RELEASE_ASSET}"),
    }))
}

// "1.2.3" (con o sin sufijo de prelanzamiento o de compilacion) -> (1, 2, 3)
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let core = text.trim().split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

// Descarga la version y la deja en el lugar del ejecutable actual. Un ejecutable en uso no se
// puede reemplazar pero si renombrar: el actual queda al lado, con otro nombre, hasta el proximo
// arranque
pub fn install(agent: &Agent, update: &AvailableUpdate) -> Result<(), String> {
    let current = env::current_exe().map_err(|err| err.to_string())?;
    let incoming = current.with_extension(NEW_EXE_EXTENSION);
    let previous = current.with_extension(OLD_EXE_EXTENSION);

    let mut response = agent
        .get(&update.download_url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|err| err.to_string())?;
    let declared_size = response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    let bytes = response
        .body_mut()
        .with_config()
        .limit(EXE_MAX_BYTES)
        .read_to_vec()
        .map_err(|err| err.to_string())?;
    // Una descarga cortada o una pagina de error en vez del ejecutable no deben instalarse
    let truncated = declared_size.is_some_and(|size| size != bytes.len() as u64);
    if truncated || !bytes.starts_with(EXE_SIGNATURE) {
        return Err(format!("descarga incompleta o no valida ({} bytes)", bytes.len()));
    }
    fs::write(&incoming, &bytes).map_err(|err| err.to_string())?;

    remove_if_present(&previous);
    fs::rename(&current, &previous).map_err(|err| err.to_string())?;
    if let Err(err) = fs::rename(&incoming, &current) {
        // Sin el nuevo en su lugar, el actual vuelve al suyo
        if let Err(undo) = fs::rename(&previous, &current) {
            warn!("No se pudo restaurar el ejecutable anterior: {undo}");
        }
        return Err(err.to_string());
    }
    info!("Version {} instalada en {}", update.version, current.display());
    Ok(())
}

// Arranca el ejecutable recien instalado; quien llama debe cerrar esta instancia
pub fn restart() -> io::Result<()> {
    Command::new(env::current_exe()?)
        .arg(AFTER_UPDATE_FLAG)
        .arg(process::id().to_string())
        .spawn()
        .map(|_| ())
}

// Al arrancar: si la app viene de actualizarse, espera a que la instancia anterior termine de
// cerrarse, y borra el ejecutable anterior que haya quedado al lado
pub fn finish_previous_update() {
    let mut args = env::args();
    if args.any(|arg| arg == AFTER_UPDATE_FLAG)
        && let Some(previous_pid) = args.next().and_then(|pid| pid.parse().ok())
    {
        process_wait::wait_for_exit(previous_pid);
    }
    if let Ok(current) = env::current_exe() {
        remove_if_present(&current.with_extension(OLD_EXE_EXTENSION));
        remove_if_present(&current.with_extension(NEW_EXE_EXTENSION));
    }
}

#[allow(unsafe_code)]
mod process_wait {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

    const HANDOFF_TIMEOUT_MS: u32 = 15_000;

    pub fn wait_for_exit(pid: u32) {
        // SAFETY: el handle se abre y se cierra en este bloque; si el proceso ya termino, no se abre
        unsafe {
            let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !handle.is_null() {
                WaitForSingleObject(handle, HANDOFF_TIMEOUT_MS);
                CloseHandle(handle);
            }
        }
    }
}

fn remove_if_present(path: &Path) {
    if path.exists()
        && let Err(err) = fs::remove_file(path)
    {
        warn!("No se pudo borrar {}: {err}", path.display());
    }
}
