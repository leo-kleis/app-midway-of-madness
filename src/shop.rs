//! Lectura de la tienda de Midway desde la pantalla (Dota no la informa por GSI).
//! Solo para 1920x1080: se copia la franja de la tienda con BitBlt y cada casilla se compara,
//! reducida a una miniatura, con los iconos extraidos de los items.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use image::RgbImage;
use image::imageops::{self, FilterType};
use log::{info, warn};

use crate::models::MidwayDataset;

// Miniatura de comparacion: la proporcion de los iconos de Dota (88x64)
const THUMB_W: u32 = 24;
const THUMB_H: u32 = 18;
// Un icono se acepta si es claramente mejor que el segundo candidato y razonablemente cercano
const MAX_MATCH_DISTANCE: f32 = 28.0;
const MAX_BEST_TO_SECOND_RATIO: f32 = 0.7;
const POLL_EVERY: Duration = Duration::from_millis(250);
// Se muestra con la primera lectura valida; se oculta tras varias seguidas sin tienda (el re-roll
// y la animacion de apertura dan lecturas sueltas fallidas)
const MISSES_BEFORE_HIDING: u8 = 2;
// Columnas que deben seguir a la vista para dar por abierta una tienda con otras tapadas
const MIN_VISIBLE_COLUMNS: usize = 2;
// Muestreo de la franja para notar si cambio algo desde la lectura anterior
const CHANGE_SAMPLE_STEP: usize = 7;

// Franja capturada: cubre las cabeceras de 3 y 4 columnas y las ofertas por tiempo limitado
const CAPTURE_X: i32 = 200;
const CAPTURE_Y: i32 = 180;
const CAPTURE_W: i32 = 1320;
const CAPTURE_H: i32 = 300;

// Icono principal de cada columna (pixeles de pantalla a 1920x1080)
pub const COLUMN_PITCH: i32 = 302;
const HEADER_ICON_TOP: i32 = 183;
const HEADER_ICON_W: i32 = 80;
const HEADER_ICON_H: i32 = 58;
const HEADER_INSET: i32 = 3;
const OFFER_INSET: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenBox {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShopLayout {
    pub columns: usize,
    pub first_center_x: i32,
    offers: &'static [ScreenBox],
    // Espacio libre a la derecha de la tienda (sobre el fondo del mapa), para las mejoras de las
    // ofertas por tiempo limitado: es alto, asi que caben todas
    pub offers_panel_area: ScreenBox,
}

const LAYOUTS: [ShopLayout; 2] = [
    ShopLayout {
        columns: 4,
        first_center_x: 355,
        offers: &[
            ScreenBox { x: 1447, y: 329, w: 50, h: 36 },
            ScreenBox { x: 1447, y: 432, w: 50, h: 36 },
        ],
        offers_panel_area: ScreenBox { x: 1736, y: 130, w: 180, h: 730 },
    },
    ShopLayout {
        columns: 3,
        first_center_x: 505,
        offers: &[ScreenBox { x: 1297, y: 349, w: 63, h: 46 }],
        offers_panel_area: ScreenBox { x: 1586, y: 130, w: 330, h: 730 },
    },
];

impl ShopLayout {
    pub fn column_center(&self, index: usize) -> i32 {
        self.first_center_x + index as i32 * COLUMN_PITCH
    }

    fn header_box(&self, index: usize) -> ScreenBox {
        ScreenBox {
            x: self.column_center(index) - HEADER_ICON_W / 2,
            y: HEADER_ICON_TOP,
            w: HEADER_ICON_W,
            h: HEADER_ICON_H,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopReading {
    pub layout: ShopLayout,
    // Item ofrecido en cada columna, de izquierda a derecha
    pub offered: Vec<String>,
    pub limited_offers: Vec<String>,
    // Donde esta en pantalla el icono de cada oferta por tiempo limitado, en el mismo orden
    pub limited_offer_boxes: Vec<ScreenBox>,
}

impl ShopReading {
    // Donde esta en pantalla el icono del item ofrecido en una columna
    pub fn offered_box(&self, column: usize) -> ScreenBox {
        self.layout.header_box(column)
    }

    // Copias de cada item que se pueden comprar ahora en la tienda
    pub fn for_sale_counts(&self) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        for id in self.offered.iter().chain(&self.limited_offers) {
            *counts.entry(id.clone()).or_insert(0) += 1;
        }
        counts
    }
}

type Thumb = Vec<f32>;

pub struct ShopRecognizer {
    references: Vec<(String, Thumb)>,
}

// Item e icono de cada item con imagen; se arma en el hilo de la UI (barato) y los PNG se
// cargan despues en el hilo del lector
pub fn icon_references(dataset: &MidwayDataset, data_root: &Path) -> Vec<(String, PathBuf)> {
    dataset
        .items
        .values()
        .filter_map(|item| Some((item.id.clone(), data_root.join(item.icon_path.as_deref()?))))
        .collect()
}

impl ShopRecognizer {
    pub fn new(dataset: &MidwayDataset, data_root: &Path) -> Self {
        Self::load(icon_references(dataset, data_root))
    }

    pub fn load(icons: Vec<(String, PathBuf)>) -> Self {
        let references: Vec<(String, Thumb)> = icons
            .into_iter()
            .filter_map(|(id, path)| {
                let icon = image::open(&path)
                    .inspect_err(|err| warn!("Icono ilegible {}: {err}", path.display()))
                    .ok()?
                    .to_rgb8();
                Some((id, thumbnail(&icon)))
            })
            .collect();
        info!("Lector de tienda listo: {} iconos de referencia", references.len());
        Self { references }
    }

    // `previous` es la ultima lectura de esta misma tienda abierta, si la hay
    pub fn read(&self, frame: &RgbImage, previous: Option<&ShopReading>) -> Option<ShopReading> {
        LAYOUTS.iter().find_map(|layout| {
            let seen: Vec<Option<String>> = (0..layout.columns)
                .map(|i| self.identify(frame, layout.header_box(i), HEADER_INSET))
                .collect();
            let offered = match previous.filter(|p| p.layout == *layout) {
                Some(before) if same_shop_partly_covered(&seen, &before.offered) => before.offered.clone(),
                _ => seen.into_iter().collect::<Option<Vec<String>>>()?,
            };
            let (limited_offers, limited_offer_boxes) = layout
                .offers
                .iter()
                .filter_map(|b| self.identify(frame, *b, OFFER_INSET).map(|id| (id, *b)))
                .unzip();
            Some(ShopReading { layout: *layout, offered, limited_offers, limited_offer_boxes })
        })
    }

    fn identify(&self, frame: &RgbImage, screen: ScreenBox, inset: i32) -> Option<String> {
        let x = u32::try_from(screen.x + inset - CAPTURE_X).ok()?;
        let y = u32::try_from(screen.y + inset - CAPTURE_Y).ok()?;
        let w = u32::try_from(screen.w - inset * 2).ok()?;
        let h = u32::try_from(screen.h - inset * 2).ok()?;
        if x + w > frame.width() || y + h > frame.height() {
            return None;
        }
        let crop = imageops::crop_imm(frame, x, y, w, h).to_image();
        let probe = thumbnail(&crop);

        let mut best: Option<(f32, &str)> = None;
        let mut second = f32::MAX;
        for (id, reference) in &self.references {
            let d = distance(&probe, reference);
            match best {
                Some((b, _)) if d >= b => second = second.min(d),
                _ => {
                    if let Some((b, _)) = best {
                        second = second.min(b);
                    }
                    best = Some((d, id));
                }
            }
        }
        let (d, id) = best?;
        (d <= MAX_MATCH_DISTANCE && d <= second * MAX_BEST_TO_SECOND_RATIO).then(|| id.to_owned())
    }
}

// Al pasar el mouse por un item, su descripcion tapa las columnas vecinas. Si las que siguen a
// la vista son las mismas de la lectura anterior, la tienda no cambio: sin esto los paneles se
// ocultaban y volvian a aparecer mientras la tienda seguia abierta
fn same_shop_partly_covered(seen: &[Option<String>], before: &[String]) -> bool {
    let visible = seen.iter().flatten().count();
    visible >= MIN_VISIBLE_COLUMNS
        && seen.len() == before.len()
        && seen.iter().zip(before).all(|(now, old)| now.as_ref().is_none_or(|id| id == old))
}

fn thumbnail(image: &RgbImage) -> Thumb {
    imageops::resize(image, THUMB_W, THUMB_H, FilterType::Triangle)
        .into_raw()
        .into_iter()
        .map(f32::from)
        .collect()
}

fn distance(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32
}

// Iconos de un dataset nuevo, a la espera de que el lector de la tienda los cargue
pub type PendingIcons = Arc<Mutex<Option<Vec<(String, PathBuf)>>>>;

// Lee la tienda cada 250 ms mientras `active` este encendido (en partida de Midway). Si la franja
// capturada no cambio, se reutiliza la lectura anterior sin volver a reconocer iconos
pub fn spawn_shop_watcher(
    icons: Vec<(String, PathBuf)>,
    replacement: PendingIcons,
    active: Arc<AtomicBool>,
    output: Arc<Mutex<Option<ShopReading>>>,
    on_change: impl Fn() + Send + 'static,
) {
    thread::spawn(move || {
        let mut recognizer = ShopRecognizer::load(icons);
        let mut last_signature: Option<u64> = None;
        let mut last_reading: Option<ShopReading> = None;
        // Ultima lectura buena de la tienda que sigue abierta, para completar columnas tapadas
        let mut remembered: Option<ShopReading> = None;
        let mut misses: u8 = 0;
        loop {
            thread::sleep(POLL_EVERY);
            // La app cambio el dataset en caliente: items o iconos nuevos
            if let Some(icons) = replacement.lock().ok().and_then(|mut pending| pending.take()) {
                recognizer = ShopRecognizer::load(icons);
                last_signature = None;
                remembered = None;
            }
            let reading = if active.load(Ordering::Relaxed) {
                capture::screen_region(CAPTURE_X, CAPTURE_Y, CAPTURE_W, CAPTURE_H).and_then(|frame| {
                    let signature = frame_signature(&frame);
                    if last_signature != Some(signature) {
                        last_signature = Some(signature);
                        last_reading = recognizer.read(&frame, remembered.as_ref());
                        if last_reading.is_some() {
                            remembered.clone_from(&last_reading);
                        }
                    }
                    last_reading.clone()
                })
            } else {
                last_signature = None;
                remembered = None;
                None
            };

            let Ok(mut shown) = output.lock() else {
                return;
            };
            let next = match reading {
                Some(r) => {
                    misses = 0;
                    Some(r)
                }
                None if shown.is_some() => {
                    misses = misses.saturating_add(1);
                    if misses < MISSES_BEFORE_HIDING {
                        continue;
                    }
                    // La tienda se cerro: la proxima que se abra no hereda columnas de esta
                    remembered = None;
                    None
                }
                None => continue,
            };
            if *shown != next {
                match &next {
                    Some(r) => info!("Tienda abierta ({} columnas): {:?}, ofertas {:?}", r.layout.columns, r.offered, r.limited_offers),
                    None => info!("Tienda cerrada"),
                }
                *shown = next;
                drop(shown);
                on_change();
            }
        }
    });
}

// Huella barata de la franja (un pixel de cada pocos): si no cambia, la tienda tampoco
fn frame_signature(frame: &RgbImage) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    frame
        .as_raw()
        .iter()
        .step_by(CHANGE_SAMPLE_STEP)
        .fold(FNV_OFFSET, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME))
}

// Las ventanas propias que se dibujan sobre el juego no deben aparecer en la captura
pub fn exclude_windows_from_capture(title_prefixes: &[&str]) {
    capture::exclude_own_windows(title_prefixes);
}

// Quita el contorno que Windows dibuja alrededor de una ventana propia transparente
pub fn remove_window_outline(title_prefix: &str) {
    capture::clip_own_window_frame(title_prefix);
}

#[allow(unsafe_code)]
mod capture {
    use std::collections::HashSet;
    use std::sync::Mutex;

    use image::RgbImage;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        CreateRectRgn, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY,
        SelectObject, SetWindowRgn,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, SetWindowDisplayAffinity,
        WDA_EXCLUDEFROMCAPTURE,
    };
    use windows_sys::core::BOOL;

    const BYTES_PER_PIXEL: usize = 4;
    const TITLE_CAPACITY: usize = 256;
    // Linea que winit deja fuera del area de dibujo, arriba, para que Windows ponga la sombra
    const SHADOW_LINE_PX: i32 = 1;

    // Copia una zona de la pantalla (lo que DWM compone, como una captura normal)
    pub fn screen_region(x: i32, y: i32, w: i32, h: i32) -> Option<RgbImage> {
        let width = usize::try_from(w).ok()?;
        let height = usize::try_from(h).ok()?;
        let mut bgra = vec![0u8; width * height * BYTES_PER_PIXEL];
        // SAFETY: cada handle se crea y libera en este bloque; el buffer tiene el tamano exacto
        // que GetDIBits escribe para un DIB de 32 bits de w x h
        let copied = unsafe {
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                return None;
            }
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, w, h);
            let previous = SelectObject(memory, bitmap);
            let blitted = BitBlt(memory, 0, 0, w, h, screen, x, y, SRCCOPY) != 0;
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            // Alto negativo: filas de arriba hacia abajo
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            SelectObject(memory, previous);
            let lines = if blitted {
                GetDIBits(memory, bitmap, 0, h as u32, bgra.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS)
            } else {
                0
            };
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
            lines == h
        };
        if !copied {
            return None;
        }
        let rgb: Vec<u8> = bgra
            .as_chunks::<BYTES_PER_PIXEL>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect();
        RgbImage::from_raw(w as u32, h as u32, rgb)
    }

    // Ventanas ya marcadas (los handles se reutilizan mientras la ventana exista)
    static EXCLUDED: Mutex<Option<HashSet<usize>>> = Mutex::new(None);

    struct Search {
        pid: u32,
        found: Vec<(HWND, String)>,
    }

    unsafe extern "system" fn collect_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: lparam apunta al Search vivo durante toda la llamada a EnumWindows
        let search = unsafe { &mut *(lparam as *mut Search) };
        let mut pid = 0u32;
        // SAFETY: hwnd viene de EnumWindows y el buffer tiene TITLE_CAPACITY elementos
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == search.pid {
                let mut title = [0u16; TITLE_CAPACITY];
                let len = GetWindowTextW(hwnd, title.as_mut_ptr(), TITLE_CAPACITY as i32);
                let len = usize::try_from(len).unwrap_or(0);
                search.found.push((hwnd, String::from_utf16_lossy(&title[..len])));
            }
        }
        1
    }

    // Ventanas de este proceso con su titulo
    fn own_windows() -> Vec<(HWND, String)> {
        // SAFETY: GetCurrentProcessId no tiene precondiciones
        let mut search = Search { pid: unsafe { GetCurrentProcessId() }, found: Vec::new() };
        // SAFETY: el callback solo usa el puntero a `search` mientras EnumWindows corre
        unsafe {
            EnumWindows(Some(collect_window), &mut search as *mut Search as LPARAM);
        }
        search.found
    }

    // Ventanas a las que ya se les quito el contorno
    static UNFRAMED: Mutex<Option<HashSet<usize>>> = Mutex::new(None);

    // winit pide a Windows una sombra para toda ventana sin decoraciones (y egui no deja
    // apagarla): deja 1 px fuera del area de dibujo y Windows pinta ahi una linea y la sombra
    // alrededor. En una ventana transparente y casi vacia eso se ve como un contorno. Una ventana
    // con region propia no lleva sombra, y la region deja fuera esa linea
    pub fn clip_own_window_frame(title_prefix: &str) {
        let Ok(mut guard) = UNFRAMED.lock() else {
            return;
        };
        let unframed = guard.get_or_insert_with(HashSet::new);
        for (hwnd, title) in own_windows() {
            if !title.starts_with(title_prefix) || unframed.contains(&(hwnd as usize)) {
                continue;
            }
            let mut bounds = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            // SAFETY: hwnd es una ventana viva de este proceso y `bounds` es un RECT valido. Si
            // Windows acepta la region pasa a ser suya; si no, se libera aqui
            let clipped = unsafe {
                if GetWindowRect(hwnd, &mut bounds) == 0 {
                    false
                } else {
                    let region =
                        CreateRectRgn(0, SHADOW_LINE_PX, bounds.right - bounds.left, bounds.bottom - bounds.top);
                    let accepted = SetWindowRgn(hwnd, region, 1) != 0;
                    if !accepted {
                        DeleteObject(region);
                    }
                    accepted
                }
            };
            if clipped {
                unframed.insert(hwnd as usize);
            }
        }
    }

    pub fn exclude_own_windows(title_prefixes: &[&str]) {
        let Ok(mut guard) = EXCLUDED.lock() else {
            return;
        };
        let excluded = guard.get_or_insert_with(HashSet::new);
        for (hwnd, title) in own_windows() {
            if !title_prefixes.iter().any(|p| title.starts_with(p)) || excluded.contains(&(hwnd as usize)) {
                continue;
            }
            // SAFETY: la ventana pertenece a este proceso, como exige la API
            if unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } != 0 {
                excluded.insert(hwnd as usize);
            }
        }
    }
}
