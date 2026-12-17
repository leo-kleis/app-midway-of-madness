//! Una sola instancia de la app por carpeta de datos: dos a la vez se disputarian el puerto de
//! Dota, los atajos F6 y F7 y los archivos de configuracion e historial.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use log::warn;

const LOCK_FILE_NAME: &str = "midway_app.lock";
// Sin compartir: mientras una instancia lo tiene abierto, nadie mas puede abrirlo
const SHARE_NONE: u32 = 0;
// Codigo de Windows cuando otro proceso tiene el archivo abierto sin compartir
const ERROR_SHARING_VIOLATION: i32 = 32;

// Mantiene tomado el archivo de bloqueo. Windows lo suelta al cerrarse el proceso, aunque
// termine de forma abrupta
pub struct InstanceLock {
    _file: Option<File>,
}

// `None` si ya hay otra instancia usando esta carpeta de datos
pub fn acquire(data_root: &Path) -> Option<InstanceLock> {
    let opened = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(SHARE_NONE)
        .open(data_root.join(LOCK_FILE_NAME));
    match opened {
        Ok(file) => Some(InstanceLock { _file: Some(file) }),
        Err(err) if is_held_by_another(&err) => None,
        Err(err) => {
            // Sin poder crear el archivo no se puede saber si hay otra instancia: la app sigue
            warn!("No se pudo crear el bloqueo de instancia unica: {err}");
            Some(InstanceLock { _file: None })
        }
    }
}

fn is_held_by_another(err: &io::Error) -> bool {
    err.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
}

// Trae al frente la ventana de la instancia que ya esta abierta
pub fn focus_existing(window_title: &str) {
    window::bring_to_front(window_title);
}

#[allow(unsafe_code)]
mod window {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    pub fn bring_to_front(title: &str) {
        let wide_title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: el titulo termina en cero y vive durante la llamada; los handles nulos se descartan
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), wide_title.as_ptr());
            if hwnd.is_null() {
                return;
            }
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
    }
}
