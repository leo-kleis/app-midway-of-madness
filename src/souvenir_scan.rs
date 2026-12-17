//! Lee una captura de la coleccion de Recuerdos del juego: una grilla de iconos redondos, primero
//! los conseguidos (en color) y despues los pendientes (en gris), cada grupo en el mismo orden.
//! Sirve la pantalla completa o un recorte de cualquier tamano: la grilla se busca en la imagen,
//! cada icono se compara con los extraidos de los Recuerdos y el orden resuelve lo que la imagen
//! sola no puede (discos sin icono, Recuerdos que comparten icono).

use std::path::{Path, PathBuf};

use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};
use log::debug;

use crate::models::MidwayDataset;

// Miniatura circular de comparacion (N x N, solo los pixeles dentro del circulo)
const THUMB: u32 = 20;
// El juego muestra el centro del icono: el circulo cubre el 85 % del ancho del arte
const ICON_ZOOM: f32 = 0.85;
// Separacion entre iconos a 1920x1080; las medidas en pixeles se escalan con la separacion real
const REFERENCE_PITCH: f32 = 52.0;
// Radio del arte respecto de la separacion entre iconos (14 px cada 52 px)
const ART_RADIUS_TO_PITCH: f32 = 0.27;
// Un pixel es "icono" si se aleja del color de fondo mas que esto (0-255 por canal)
const FOREGROUND_DIFF: i32 = 40;
// Una casilla tiene arte si al menos esta parte del disco se aleja del fondo
const ART_MIN_COVERAGE: f32 = 0.25;
// Los Recuerdos pendientes se ven en gris: casi sin color. El color se mide en bloques grandes
// (el disco reducido a N x N) para que el ruido de la imagen no parezca color
const GREY_MAX_SATURATION: f32 = 0.1;
const SATURATION_BLOCKS: u32 = 4;
// Discos que pueden quedar del lado equivocado al separar conseguidos de pendientes; con mas, la
// imagen no se entiende y es mejor no marcar nada
const MAX_MISPLACED: f32 = 0.1;
// Un disco sin icono (el juego aun no lo cargo) es de un solo tono: la desviacion de su
// luminosidad (0-255) queda bajo esto. En color el disco vacio mide 10 y el icono mas parejo 19;
// en gris, 8 y 10
const FLAT_MAX_DEVIATION_COLOR: f32 = 14.0;
const FLAT_MAX_DEVIATION_GREY: f32 = 9.0;
// Se mide en el interior del disco, lejos del marco
const FLAT_RADIUS: f32 = 0.8;

// Manchas (trozos de imagen distintos del fondo) que pueden ser un icono: lado minimo, proporcion
// casi cuadrada y bastante llenas
const BACKGROUND_CANDIDATES: usize = 3;
const MIN_BLOB_SIDE: usize = 8;
const MAX_BLOB_ASPECT: f32 = 1.4;
const MIN_BLOB_FILL: f32 = 0.45;
// Las manchas de los iconos tienen tamanos parecidos: se prueban clases de tamano [s, s * 1.5]
const SIZE_CLASS_SPREAD: f32 = 1.5;
const SIZE_CLASS_STEP: f32 = 1.25;
// Dos manchas son vecinas de grilla si estan a una separacion, con esta holgura
const LATTICE_TOLERANCE: f32 = 0.2;
const SAME_LINE_TOLERANCE: f32 = 0.3;

// Costo de comparar un disco con un icono: 1 - correlacion (0 identicos, 1 sin relacion)
const UNKNOWN_COST: f32 = 0.5;
// Un disco sin icono no dice que Recuerdo es: cuesta lo mismo con todos y menos que darlo por
// desconocido, asi el orden lo decide cuando en ese lugar solo cabe uno
const FLAT_COST: f32 = 0.25;
// Una identificacion se acepta si la mejor alternativa cuesta al menos esto mas, y ademas al
// menos esta fraccion del costo propio (un calce mediocre necesita mas ventaja)
const MIN_MARGIN: f32 = 0.08;
const MARGIN_TO_COST: f32 = 0.5;
// Un disco con arte que no se parece a su Recuerdo no se marca aunque el orden lo senale
const MAX_ACCEPTED_COST: f32 = 0.3;
// Recuerdos probables que se ofrecen para un disco sin reconocer
const MAX_CANDIDATES: usize = 4;
// Recorte que se muestra de un disco sin reconocer: medio lado respecto de la separacion (con marco)
const UNKNOWN_CROP_TO_PITCH: f32 = 0.45;
// Iconos inconfundibles: corrigen la grilla y delatan si el orden supuesto no se cumple
const CONFIDENT_COST: f32 = 0.2;
const CONFIDENT_MARGIN: f32 = 0.15;
// Si demasiados iconos inconfundibles contradicen el orden, se identifica sin usarlo
const MAX_ORDER_CONFLICTS: f32 = 0.05;
// Busqueda alrededor del centro de cada casilla, en pixeles a la separacion de referencia: amplia
// para corregir la grilla, corta despues, y de nuevo amplia para el arte descentrado
const FIRST_PASS_SEARCH: i32 = 5;
const FIRST_PASS_STEP: usize = 2;
// Para corregir la grilla basta una muestra de discos repartidos por la coleccion
const FIRST_PASS_CELLS: usize = 24;
const SECOND_PASS_SEARCH: i32 = 2;
const RETRY_SEARCH: i32 = 6;

#[derive(Debug, Default)]
pub struct CollectionScan {
    // Recuerdos conseguidos (en color) que se pudieron identificar, sin repetir
    pub obtained: Vec<String>,
    // Discos grises (pendientes)
    pub pending_count: usize,
    // Discos en color que no se pudieron identificar, para que el usuario los marque a mano
    pub unknown: Vec<UnknownDisc>,
    // La captura trae la coleccion entera
    pub complete: bool,
}

#[derive(Debug)]
pub struct UnknownDisc {
    // Recorte del disco tal como sale en la captura
    pub image: RgbImage,
    // Recuerdos mas probables, el mejor primero (puede no haber ninguno)
    pub candidates: Vec<String>,
}

// Todos los Recuerdos en el orden en que el juego los muestra, con su icono si tiene; se arma en
// la UI y los PNG se leen en el hilo que analiza la captura
pub fn souvenir_icons(dataset: &MidwayDataset, data_root: &Path) -> Vec<(String, Option<PathBuf>)> {
    let mut icons: Vec<(String, Option<PathBuf>)> = dataset
        .souvenirs
        .values()
        .map(|s| (s.id.clone(), s.icon_path.as_deref().map(|rel| data_root.join(rel))))
        .collect();
    // El juego ordena por id sin distinguir mayusculas, y ahi "_" va despues de las letras:
    // moonstrider_saddle antes que moon_glaive (visto en una captura con los 184 Recuerdos)
    icons.sort_by_cached_key(|(id, _)| id.to_ascii_uppercase());
    icons
}

pub fn scan_collection(path: &Path, icons: &[(String, Option<PathBuf>)]) -> Result<CollectionScan, String> {
    let shot = image::open(path)
        .map_err(|e| format!("No se pudo abrir la imagen: {e}"))?
        .to_rgb8();
    scan_image(&shot, icons)
}

pub fn scan_image(shot: &RgbImage, icons: &[(String, Option<PathBuf>)]) -> Result<CollectionScan, String> {
    let references = load_references(icons);
    if references.iter().all(|r| r.color.is_none()) {
        return Err("No hay iconos de Recuerdos para comparar.".to_owned());
    }
    let mut grid = find_grid(shot).ok_or("No se encontró una grilla de iconos en la imagen.")?;
    let unit = grid.pitch / REFERENCE_PITCH;
    let radius = grid.pitch * ART_RADIUS_TO_PITCH;
    let panel = grid.panel_background(shot);

    let cells = grid.cells(shot, radius, panel);
    let (obtained_len, misplaced) = obtained_boundary(&cells);
    debug!(
        "Grilla de {} x {} cada {:.1} px desde ({:.0}, {:.0}): {} casillas, {} en color, {} fuera de lugar",
        grid.columns,
        grid.rows,
        grid.pitch,
        grid.x0,
        grid.y0,
        cells.len(),
        obtained_len,
        misplaced
    );
    if misplaced as f32 > cells.len() as f32 * MAX_MISPLACED {
        return Err("No se distinguen los Recuerdos conseguidos (en color) de los pendientes (en gris).".to_owned());
    }

    // Primera pasada: ubicar con precision los iconos inconfundibles y corregir la grilla
    let first_pass = Search::new(FIRST_PASS_SEARCH, FIRST_PASS_STEP, unit);
    let mut anchors_x: Vec<(f32, f32)> = Vec::new();
    let mut anchors_y: Vec<(f32, f32)> = Vec::new();
    let sampling = obtained_len.div_ceil(FIRST_PASS_CELLS).max(1);
    for cell in cells.iter().take(obtained_len).step_by(sampling).filter(|c| c.has_art) {
        let (x, y) = grid.center(cell);
        if let Some((choice, (dx, dy))) = first_pass.best_placement(shot, x, y, radius, &references)
            && choice.is_confident()
        {
            anchors_x.push((cell.column as f32, x + dx));
            anchors_y.push((cell.row as f32, y + dy));
        }
    }
    grid.correct(fit_line(&anchors_x), fit_line(&anchors_y));

    // Segunda pasada: costo de cada disco contra cada Recuerdo
    let near = Search::new(SECOND_PASS_SEARCH, 1, unit);
    let wide = Search::new(RETRY_SEARCH, 1, unit);
    let complete = cells.len() == references.len();
    let costs_of = |cell: &Cell, tone: Tone| {
        let (x, y) = grid.center(cell);
        let flat_below = match tone {
            Tone::Color => FLAT_MAX_DEVIATION_COLOR,
            Tone::Grey => FLAT_MAX_DEVIATION_GREY,
        };
        if luma_deviation(shot, x, y, radius * FLAT_RADIUS).is_none_or(|deviation| deviation < flat_below) {
            return vec![FLAT_COST; references.len()];
        }
        let costs = near.costs(shot, x, y, radius, &references, tone);
        // Algunos Recuerdos tienen el arte descentrado en el circulo: si no calza, se busca mas amplio
        if matches!(tone, Tone::Color) && !Choice::among(&costs).is_confident() {
            wide.costs(shot, x, y, radius, &references, tone)
        } else {
            costs
        }
    };
    let obtained_costs: Vec<Vec<f32>> = cells[..obtained_len].iter().map(|cell| costs_of(cell, Tone::Color)).collect();
    // Los pendientes solo ayudan si la coleccion esta entera: cada Recuerdo va en un grupo u otro
    let pending_costs: Vec<Vec<f32>> = if complete {
        cells[obtained_len..].iter().map(|cell| costs_of(cell, Tone::Grey)).collect()
    } else {
        Vec::new()
    };

    let ordered = align_in_order(&obtained_costs, complete.then_some(&pending_costs), references.len());
    let independent: Vec<Choice> = obtained_costs.iter().map(|costs| Choice::among(costs)).collect();
    let conflicts = ordered
        .iter()
        .zip(&independent)
        .filter(|(by_order, alone)| alone.is_confident() && by_order.best != alone.best)
        .count();
    let confident = independent.iter().filter(|c| c.is_confident()).count();
    // El orden es una observacion del juego, no un dato suyo: si los iconos inconfundibles no lo
    // respetan, cada disco se identifica solo por su imagen
    let order_holds = conflicts as f32 <= confident as f32 * MAX_ORDER_CONFLICTS;
    debug!("{confident} iconos inconfundibles, {conflicts} contradicen el orden (se usa: {order_holds})");

    let mut scan = CollectionScan {
        pending_count: cells.len() - obtained_len,
        complete: complete && order_holds,
        ..CollectionScan::default()
    };
    for (index, (by_order, alone)) in ordered.iter().zip(&independent).enumerate() {
        let choice = if order_holds { by_order } else { alone };
        let contradicted = order_holds && alone.is_confident() && by_order.best != alone.best;
        let accepted = choice.margin >= MIN_MARGIN.max(choice.cost * MARGIN_TO_COST)
            && choice.cost <= MAX_ACCEPTED_COST
            && !contradicted;
        let id = &references[choice.best].id;
        debug!(
            "Disco {index}: {id} costo {:.2} margen {:.2} (solo: {} costo {:.2} margen {:.2}){}",
            choice.cost,
            choice.margin,
            references[alone.best].id,
            alone.cost,
            alone.margin,
            if accepted { "" } else { " -> sin reconocer" }
        );
        if accepted {
            if !scan.obtained.contains(id) {
                scan.obtained.push(id.clone());
            }
            continue;
        }
        // Lo que dice la imagen sola va primero cuando contradice al orden
        let mut candidates: Vec<usize> = if contradicted { vec![alone.best] } else { Vec::new() };
        candidates.extend(choice.candidates.iter().filter(|c| !contradicted || **c != alone.best));
        candidates.truncate(MAX_CANDIDATES);
        let (x, y) = grid.center(&cells[index]);
        scan.unknown.push(UnknownDisc {
            image: crop_around(shot, x, y, grid.pitch * UNKNOWN_CROP_TO_PITCH),
            candidates: candidates.into_iter().map(|c| references[c].id.clone()).collect(),
        });
    }
    Ok(scan)
}

// Los conseguidos van primero y en color; los pendientes despues y en gris. Devuelve cuantos
// discos son conseguidos y cuantos quedan del lado equivocado con el mejor corte (un icono casi
// sin color entre los conseguidos, uno gris con algo de tinte). Los discos sin arte no cuentan
fn obtained_boundary(cells: &[Cell]) -> (usize, usize) {
    let colored_after = |from: usize| cells[from..].iter().filter(|c| c.saturated).count();
    let mut grey_before = 0;
    let mut best = (0, colored_after(0));
    for (index, cell) in cells.iter().enumerate() {
        if cell.has_art && !cell.saturated {
            grey_before += 1;
        }
        let misplaced = grey_before + colored_after(index + 1);
        if misplaced < best.1 {
            best = (index + 1, misplaced);
        }
    }
    best
}

// Mejor Recuerdo para un disco, el costo de su imagen y cuanto mas cuesta la mejor alternativa
#[derive(Debug, Clone)]
struct Choice {
    best: usize,
    cost: f32,
    margin: f32,
    // Los mas probables, el mejor primero
    candidates: Vec<usize>,
}

impl Choice {
    // `totals` es lo que cuesta elegir cada Recuerdo y `unknown` no elegir ninguno; `image_costs`,
    // cuanto se parece el disco a cada uno
    fn pick(totals: &[f32], unknown: f32, image_costs: &[f32]) -> Self {
        let mut ranked: Vec<usize> = (0..totals.len()).filter(|&index| totals[index].is_finite()).collect();
        ranked.sort_by(|&a, &b| totals[a].total_cmp(&totals[b]));
        ranked.truncate(MAX_CANDIDATES.max(2));
        let Some(&best) = ranked.first() else {
            return Self { best: 0, cost: f32::INFINITY, margin: f32::NEG_INFINITY, candidates: ranked };
        };
        let second = ranked.get(1).map_or(f32::INFINITY, |&index| totals[index]).min(unknown);
        // Negativo si conviene mas dejar el disco sin reconocer
        Self { best, cost: image_costs[best], margin: second - totals[best], candidates: ranked }
    }

    // Mirando solo la imagen
    fn among(costs: &[f32]) -> Self {
        Self::pick(costs, UNKNOWN_COST, costs)
    }

    fn is_confident(&self) -> bool {
        self.cost <= CONFIDENT_COST && self.margin >= CONFIDENT_MARGIN
    }
}

// Asigna Recuerdos a los discos respetando el orden del juego: los conseguidos estan ordenados
// por id y, con la coleccion entera (`pending`), los pendientes son exactamente los demas, tambien
// en orden. Devuelve para cada disco conseguido su Recuerdo y el costo extra de la mejor
// asignacion completa que le pone otro (o ninguno)
fn align_in_order(obtained: &[Vec<f32>], pending: Option<&Vec<Vec<f32>>>, reference_count: usize) -> Vec<Choice> {
    let cells = obtained.len();
    let width = cells + 1;
    let at = |reference: usize, cell: usize| reference * width + cell;
    // Dejar el Recuerdo `reference` fuera de los conseguidos cuando ya hay `cell` discos usados:
    // gratis en un recorte; con la coleccion entera ocupa el siguiente disco pendiente
    let skip = |reference: usize, cell: usize| match pending {
        None => 0.0,
        Some(rows) => reference
            .checked_sub(cell)
            .and_then(|index| rows.get(index))
            .map_or(f32::INFINITY, |row| row[reference]),
    };
    let unknown = if pending.is_some() { f32::INFINITY } else { UNKNOWN_COST };

    // forward[r][c]: costo minimo de ubicar los primeros r Recuerdos con c discos resueltos;
    // backward[r][c]: costo minimo de lo que falta desde ese mismo punto
    let mut forward = vec![f32::INFINITY; (reference_count + 1) * width];
    forward[at(0, 0)] = 0.0;
    for reference in 0..=reference_count {
        for cell in 0..=cells {
            let here = forward[at(reference, cell)];
            if !here.is_finite() {
                continue;
            }
            if cell < cells {
                let next = &mut forward[at(reference, cell + 1)];
                *next = next.min(here + unknown);
            }
            if reference < reference_count {
                let next = &mut forward[at(reference + 1, cell)];
                *next = next.min(here + skip(reference, cell));
                if cell < cells {
                    let next = &mut forward[at(reference + 1, cell + 1)];
                    *next = next.min(here + obtained[cell][reference]);
                }
            }
        }
    }
    let mut backward = vec![f32::INFINITY; (reference_count + 1) * width];
    backward[at(reference_count, cells)] = 0.0;
    for reference in (0..=reference_count).rev() {
        for cell in (0..=cells).rev() {
            let mut best = backward[at(reference, cell)];
            if cell < cells {
                best = best.min(unknown + backward[at(reference, cell + 1)]);
            }
            if reference < reference_count {
                best = best.min(skip(reference, cell) + backward[at(reference + 1, cell)]);
                if cell < cells {
                    best = best.min(obtained[cell][reference] + backward[at(reference + 1, cell + 1)]);
                }
            }
            backward[at(reference, cell)] = best;
        }
    }

    (0..cells)
        .map(|cell| {
            // Costo total de la mejor asignacion completa que pone cada Recuerdo en este disco
            let through: Vec<f32> = (0..reference_count)
                .map(|reference| {
                    forward[at(reference, cell)] + obtained[cell][reference] + backward[at(reference + 1, cell + 1)]
                })
                .collect();
            let as_unknown = (0..=reference_count)
                .map(|reference| forward[at(reference, cell)] + unknown + backward[at(reference, cell + 1)])
                .fold(f32::INFINITY, f32::min);
            Choice::pick(&through, as_unknown, &obtained[cell])
        })
        .collect()
}

// Recta (inicio, paso) por minimos cuadrados: posicion = inicio + indice * paso
fn fit_line(points: &[(f32, f32)]) -> Option<(f32, f32)> {
    let n = points.len() as f32;
    let mean_i = points.iter().map(|(i, _)| i).sum::<f32>() / n;
    let mean_p = points.iter().map(|(_, p)| p).sum::<f32>() / n;
    let var_i: f32 = points.iter().map(|(i, _)| (i - mean_i).powi(2)).sum();
    if points.len() < 2 || var_i <= 0.0 {
        return None;
    }
    let step = points.iter().map(|(i, p)| (i - mean_i) * (p - mean_p)).sum::<f32>() / var_i;
    Some((mean_p - step * mean_i, step))
}

// Miniatura de un icono, en color y en gris, con brillo y contraste normalizados
struct Reference {
    id: String,
    color: Option<Vec<f32>>,
    grey: Option<Vec<f32>>,
}

#[derive(Debug, Clone, Copy)]
enum Tone {
    Color,
    Grey,
}

fn load_references(icons: &[(String, Option<PathBuf>)]) -> Vec<Reference> {
    icons
        .iter()
        .map(|(id, path)| {
            let pixels = path.as_deref().and_then(|p| image::open(p).ok()).map(|image| {
                let icon = over_black(&image.to_rgba8());
                // Cuadrado centrado del lado mayor: los iconos apaisados quedan con franjas negras
                // arriba y abajo, como los muestra el juego dentro del circulo
                let side = (icon.width().max(icon.height()) as f32 * ICON_ZOOM).round() as u32;
                let mut square = RgbImage::new(side, side);
                let offset = |len: u32| (i64::from(side) - i64::from(len)) / 2;
                imageops::overlay(&mut square, &icon, offset(icon.width()), offset(icon.height()));
                circle_pixels(&square)
            });
            Reference {
                id: id.clone(),
                color: pixels.as_deref().and_then(|p| normalized(p, Tone::Color)),
                grey: pixels.as_deref().and_then(|p| normalized(p, Tone::Grey)),
            }
        })
        .collect()
}

// Desplazamientos a probar alrededor del centro de una casilla
struct Search {
    offsets: Vec<(f32, f32)>,
}

impl Search {
    fn new(reach: i32, step: usize, unit: f32) -> Self {
        let offsets = (-reach..=reach)
            .step_by(step)
            .flat_map(|dy| (-reach..=reach).step_by(step).map(move |dx| (dx as f32 * unit, dy as f32 * unit)))
            .collect();
        Self { offsets }
    }

    // Costo de cada Recuerdo para el disco: el menor entre los desplazamientos. Un Recuerdo sin
    // icono cuesta lo mismo que dar el disco por desconocido
    fn costs(&self, shot: &RgbImage, cx: f32, cy: f32, radius: f32, references: &[Reference], tone: Tone) -> Vec<f32> {
        let probes: Vec<Vec<f32>> = self
            .offsets
            .iter()
            .filter_map(|&(dx, dy)| normalized(&circle_pixels(&crop_disc(shot, cx + dx, cy + dy, radius)?), tone))
            .collect();
        references
            .iter()
            .map(|reference| {
                let thumb = match tone {
                    Tone::Color => reference.color.as_ref(),
                    Tone::Grey => reference.grey.as_ref(),
                };
                thumb.map_or(UNKNOWN_COST, |thumb| {
                    probes.iter().map(|probe| 1.0 - correlation(probe, thumb)).fold(f32::INFINITY, f32::min)
                })
            })
            .collect()
    }

    // Desplazamiento donde algun Recuerdo calza mejor, y la eleccion en ese punto
    fn best_placement(&self, shot: &RgbImage, cx: f32, cy: f32, radius: f32, references: &[Reference]) -> Option<(Choice, (f32, f32))> {
        self.offsets
            .iter()
            .map(|&offset| {
                let here = Search { offsets: vec![offset] };
                (Choice::among(&here.costs(shot, cx, cy, radius, references, Tone::Color)), offset)
            })
            .min_by(|(a, _), (b, _)| a.cost.total_cmp(&b.cost))
    }
}

// Algunos iconos tienen zonas transparentes; el juego las muestra oscuras, asi que se componen
// sobre negro (convertir a RGB a secas deja el color que guarda el PNG bajo la transparencia)
fn over_black(icon: &image::RgbaImage) -> RgbImage {
    RgbImage::from_fn(icon.width(), icon.height(), |x, y| {
        let [r, g, b, a] = icon.get_pixel(x, y).0;
        let scale = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
        Rgb([scale(r), scale(g), scale(b)])
    })
}

// Grilla regular de casillas: centro de la primera, separacion y cantidad
struct Grid {
    x0: f32,
    y0: f32,
    pitch: f32,
    pitch_y: f32,
    columns: usize,
    rows: usize,
}

struct Cell {
    column: usize,
    row: usize,
    // El disco se distingue del fondo (un disco sin icono pendiente es casi del color de fondo)
    has_art: bool,
    saturated: bool,
}

impl Grid {
    fn center(&self, cell: &Cell) -> (f32, f32) {
        (self.x0 + cell.column as f32 * self.pitch, self.y0 + cell.row as f32 * self.pitch_y)
    }

    // Ajusta la grilla a las rectas (inicio, paso) de los iconos inconfundibles
    fn correct(&mut self, columns: Option<(f32, f32)>, rows: Option<(f32, f32)>) {
        if let Some((start, step)) = columns {
            (self.x0, self.pitch) = (start, step);
        }
        if let Some((start, step)) = rows {
            (self.y0, self.pitch_y) = (start, step);
        }
    }

    // Color de fondo de la ventana de la coleccion: el mas comun dentro de la grilla
    fn panel_background(&self, shot: &RgbImage) -> Rgb<u8> {
        let left = (self.x0 - self.pitch / 2.0).max(0.0) as u32;
        let top = (self.y0 - self.pitch_y / 2.0).max(0.0) as u32;
        let width = (self.columns as f32 * self.pitch) as u32;
        let height = (self.rows as f32 * self.pitch_y) as u32;
        let width = width.min(shot.width().saturating_sub(left));
        let height = height.min(shot.height().saturating_sub(top));
        most_common_colors(&imageops::crop_imm(shot, left, top, width, height).to_image(), 1)
            .first()
            .copied()
            .unwrap_or(Rgb([0; 3]))
    }

    // Casillas en orden de lectura, hasta la ultima con algo dibujado (la ultima fila puede
    // quedar a medias)
    fn cells(&self, shot: &RgbImage, radius: f32, panel: Rgb<u8>) -> Vec<Cell> {
        let mut cells = Vec::new();
        for row in 0..self.rows {
            for column in 0..self.columns {
                let mut cell = Cell { column, row, has_art: false, saturated: false };
                let (x, y) = self.center(&cell);
                if let Some(crop) = crop_disc(shot, x, y, radius) {
                    cell.has_art = coverage(&crop, panel) >= ART_MIN_COVERAGE;
                    cell.saturated = cell.has_art && saturation(&crop) >= GREY_MAX_SATURATION;
                }
                cells.push(cell);
            }
        }
        let used = cells.iter().rposition(|c| c.has_art).map_or(0, |i| i + 1);
        cells.truncate(used);
        cells
    }
}

// Mancha de pixeles distintos del fondo: centro y lado mayor de su caja
#[derive(Debug, Clone, Copy)]
struct Blob {
    x: f32,
    y: f32,
    side: f32,
}

// La grilla con mas iconos entre los fondos posibles y las clases de tamano de mancha
fn find_grid(shot: &RgbImage) -> Option<Grid> {
    let mut best: Option<(usize, Grid)> = None;
    for background in most_common_colors(shot, BACKGROUND_CANDIDATES) {
        let mut blobs = icon_like_blobs(shot, background);
        blobs.sort_by(|a, b| a.side.total_cmp(&b.side));
        let Some(largest) = blobs.last().map(|b| b.side) else {
            continue;
        };
        let mut smallest = MIN_BLOB_SIDE as f32;
        while smallest <= largest {
            let class: Vec<Blob> = blobs
                .iter()
                .filter(|b| b.side >= smallest && b.side <= smallest * SIZE_CLASS_SPREAD)
                .copied()
                .collect();
            if let Some((members, grid)) = lattice(&class)
                && best.as_ref().is_none_or(|(count, _)| members > *count)
            {
                best = Some((members, grid));
            }
            smallest *= SIZE_CLASS_STEP;
        }
    }
    best.map(|(_, grid)| grid)
}

// Manchas con forma de icono: casi cuadradas y bastante llenas
fn icon_like_blobs(shot: &RgbImage, background: Rgb<u8>) -> Vec<Blob> {
    let (w, h) = (shot.width() as usize, shot.height() as usize);
    let mut pending: Vec<bool> = shot.pixels().map(|p| differs(*p, background)).collect();
    let mut stack = Vec::new();
    let mut found = Vec::new();
    for start in 0..pending.len() {
        if !pending[start] {
            continue;
        }
        pending[start] = false;
        stack.push(start);
        let (mut left, mut right, mut top, mut bottom, mut area) = (w, 0, h, 0, 0usize);
        while let Some(at) = stack.pop() {
            let (x, y) = (at % w, at / w);
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
            area += 1;
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let neighbor = ny * w + nx;
                    if pending[neighbor] {
                        pending[neighbor] = false;
                        stack.push(neighbor);
                    }
                }
            }
        }
        let (bw, bh) = (right - left + 1, bottom - top + 1);
        let (short, long) = (bw.min(bh), bw.max(bh));
        if short >= MIN_BLOB_SIDE
            && long as f32 <= short as f32 * MAX_BLOB_ASPECT
            && area as f32 >= (bw * bh) as f32 * MIN_BLOB_FILL
        {
            found.push(Blob {
                x: (left + right) as f32 / 2.0,
                y: (top + bottom) as f32 / 2.0,
                side: long as f32,
            });
        }
    }
    found
}

// Mayor grupo de manchas que forman una grilla regular: cantidad de manchas y la grilla
fn lattice(blobs: &[Blob]) -> Option<(usize, Grid)> {
    let pitch = typical_gap(blobs, |b| (b.x, b.y))?;
    let pitch_y = typical_gap(blobs, |b| (b.y, b.x)).unwrap_or(pitch);
    let near = |delta: f32, target: f32| (delta - target).abs() <= pitch * LATTICE_TOLERANCE;

    // Se recorre cada grupo de vecinas dando a cada mancha su columna y fila
    let mut position: Vec<Option<(i32, i32)>> = vec![None; blobs.len()];
    let mut best: Vec<usize> = Vec::new();
    for start in 0..blobs.len() {
        if position[start].is_some() {
            continue;
        }
        position[start] = Some((0, 0));
        let mut group = vec![start];
        let mut next = 0;
        while let Some(&current) = group.get(next) {
            next += 1;
            let (column, row) = position[current].unwrap_or((0, 0));
            for (other, blob) in blobs.iter().enumerate() {
                if position[other].is_some() {
                    continue;
                }
                let (dx, dy) = (blob.x - blobs[current].x, blob.y - blobs[current].y);
                let step = if near(dx.abs(), pitch) && near(dy, 0.0) {
                    (dx.signum() as i32, 0)
                } else if near(dy.abs(), pitch_y) && near(dx, 0.0) {
                    (0, dy.signum() as i32)
                } else {
                    continue;
                };
                position[other] = Some((column + step.0, row + step.1));
                group.push(other);
            }
        }
        if group.len() > best.len() {
            best = group;
        }
    }

    let placed: Vec<(i32, i32, Blob)> = best
        .iter()
        .filter_map(|&index| position[index].map(|(column, row)| (column, row, blobs[index])))
        .collect();
    let first_column = placed.iter().map(|p| p.0).min()?;
    let first_row = placed.iter().map(|p| p.1).min()?;
    let columns = (placed.iter().map(|p| p.0).max()? - first_column + 1) as usize;
    let rows = (placed.iter().map(|p| p.1).max()? - first_row + 1) as usize;
    if columns < 2 {
        return None;
    }
    let xs: Vec<(f32, f32)> = placed.iter().map(|p| ((p.0 - first_column) as f32, p.2.x)).collect();
    let ys: Vec<(f32, f32)> = placed.iter().map(|p| ((p.1 - first_row) as f32, p.2.y)).collect();
    let mean = |points: &[(f32, f32)]| points.iter().map(|p| p.1).sum::<f32>() / points.len() as f32;
    let (x0, pitch) = fit_line(&xs).unwrap_or((mean(&xs), pitch));
    let (y0, pitch_y) = fit_line(&ys).unwrap_or((mean(&ys), pitch_y));
    Some((placed.len(), Grid { x0, y0, pitch, pitch_y, columns, rows }))
}

// Separacion mas comun entre manchas vecinas de una misma linea: mediana de la distancia de cada
// mancha a la siguiente. `axes` da (posicion a lo largo de la linea, posicion transversal)
fn typical_gap(blobs: &[Blob], axes: impl Fn(&Blob) -> (f32, f32)) -> Option<f32> {
    let mut gaps: Vec<f32> = blobs
        .iter()
        .filter_map(|blob| {
            let (along, across) = axes(blob);
            blobs
                .iter()
                .map(|other| (axes(other), other.side.max(blob.side)))
                .filter(|((a, c), side)| *a - along >= *side && (*c - across).abs() <= *side * SAME_LINE_TOLERANCE)
                .map(|((a, _), _)| a - along)
                .min_by(f32::total_cmp)
        })
        .collect();
    gaps.sort_by(f32::total_cmp);
    gaps.get(gaps.len() / 2).copied()
}

fn differs(pixel: Rgb<u8>, background: Rgb<u8>) -> bool {
    pixel.0.iter().zip(background.0).any(|(c, b)| (i32::from(*c) - i32::from(b)).abs() > FOREGROUND_DIFF)
}

// Colores mas comunes (cuantizados), de mas a menos frecuente y distintos entre si: candidatos a
// fondo de la ventana de la coleccion
fn most_common_colors(image: &RgbImage, limit: usize) -> Vec<Rgb<u8>> {
    const BUCKET: u8 = 8;
    let mut counts = std::collections::HashMap::new();
    for p in image.pixels() {
        *counts.entry(p.0.map(|c| c / BUCKET)).or_insert(0u32) += 1;
    }
    let mut ranked: Vec<([u8; 3], u32)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut colors: Vec<Rgb<u8>> = Vec::new();
    for (bucket, _) in ranked {
        let color = Rgb(bucket.map(|c| c * BUCKET + BUCKET / 2));
        if colors.iter().all(|known| differs(color, *known)) {
            colors.push(color);
            if colors.len() == limit {
                break;
            }
        }
    }
    colors
}

// Cuadrado de medio lado `half` centrado en (cx, cy), recortado a los bordes de la imagen
fn crop_around(shot: &RgbImage, cx: f32, cy: f32, half: f32) -> RgbImage {
    let left = (cx - half).round().max(0.0) as u32;
    let top = (cy - half).round().max(0.0) as u32;
    let right = ((cx + half).round().max(0.0) as u32).min(shot.width());
    let bottom = ((cy + half).round().max(0.0) as u32).min(shot.height());
    imageops::crop_imm(shot, left, top, right.saturating_sub(left), bottom.saturating_sub(top)).to_image()
}

fn crop_disc(shot: &RgbImage, cx: f32, cy: f32, radius: f32) -> Option<RgbImage> {
    let x = (cx - radius).round();
    let y = (cy - radius).round();
    let side = (radius * 2.0).round();
    if x < 0.0 || y < 0.0 || x + side > shot.width() as f32 || y + side > shot.height() as f32 || side < 4.0 {
        return None;
    }
    Some(imageops::crop_imm(shot, x as u32, y as u32, side as u32, side as u32).to_image())
}

// Parte del recorte que se aleja del color de fondo
fn coverage(crop: &RgbImage, background: Rgb<u8>) -> f32 {
    let differing = crop.pixels().filter(|p| differs(**p, background)).count();
    differing as f32 / (crop.width() * crop.height()).max(1) as f32
}

// Color del recorte: croma total sobre brillo total de sus bloques, asi los bloques oscuros casi
// no pesan
fn saturation(crop: &RgbImage) -> f32 {
    let blocks = imageops::resize(crop, SATURATION_BLOCKS, SATURATION_BLOCKS, FilterType::Triangle);
    let (mut chroma, mut value) = (0.0f32, 0.0f32);
    for p in blocks.pixels() {
        let max = f32::from(*p.0.iter().max().unwrap_or(&0));
        let min = f32::from(*p.0.iter().min().unwrap_or(&0));
        chroma += max - min;
        value += max;
    }
    if value == 0.0 { 0.0 } else { chroma / value }
}

// Pixeles de la miniatura que caen dentro del circulo
fn circle_pixels(image: &RgbImage) -> Vec<[f32; 3]> {
    let small = imageops::resize(image, THUMB, THUMB, FilterType::Triangle);
    let half = THUMB as f32 / 2.0;
    let limit = (half - 1.0) * (half - 1.0);
    small
        .enumerate_pixels()
        .filter(|(x, y, _)| {
            let dx = *x as f32 - half + 0.5;
            let dy = *y as f32 - half + 0.5;
            dx * dx + dy * dy <= limit
        })
        .map(|(_, _, p)| p.0.map(f32::from))
        .collect()
}

// Valores con media cero y norma uno, para que el brillo y el contraste de la captura no cambien
// la comparacion. En gris se usa la luminosidad. Sin variacion no hay nada que comparar
fn normalized(pixels: &[[f32; 3]], tone: Tone) -> Option<Vec<f32>> {
    let mut values: Vec<f32> = match tone {
        Tone::Color => pixels.iter().flatten().copied().collect(),
        Tone::Grey => pixels.iter().map(luma).collect(),
    };
    let norm = center(&mut values);
    if norm <= f32::EPSILON {
        return None;
    }
    values.iter_mut().for_each(|v| *v /= norm);
    Some(values)
}

fn luma(pixel: &[f32; 3]) -> f32 {
    const WEIGHTS: [f32; 3] = [0.299, 0.587, 0.114];
    pixel.iter().zip(WEIGHTS).map(|(c, weight)| c * weight).sum()
}

// Cuanto varia la luminosidad (0-255) dentro del disco centrado en (cx, cy)
fn luma_deviation(shot: &RgbImage, cx: f32, cy: f32, radius: f32) -> Option<f32> {
    let mut values: Vec<f32> = circle_pixels(&crop_disc(shot, cx, cy, radius)?).iter().map(luma).collect();
    let count = values.len().max(1) as f32;
    Some(center(&mut values) / count.sqrt())
}

// Resta la media y devuelve la norma de lo que queda
fn center(values: &mut [f32]) -> f32 {
    let mean = values.iter().sum::<f32>() / values.len().max(1) as f32;
    values.iter_mut().for_each(|v| *v -= mean);
    values.iter().map(|v| v * v).sum::<f32>().sqrt()
}

fn correlation(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
