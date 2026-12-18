//! Arbol de crafteo grafico al estilo de Dota: el item arriba y sus componentes debajo,
//! unidos por conectores. La ventana fijada usa la medida completa; el panel de detalle
//! usa una medida compacta que se ajusta a su ancho.

use std::collections::BTreeSet;

use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2};

use crate::models::MidwayDataset;
use crate::i18n::tr;
use crate::tree::CraftTreeNode;
use crate::ui::item_list::BUILD_MARK_WORD;
use crate::ui::icons::{IconCache, IconFrame, paint_framed_icon};
use crate::ui::theme::{self, RADIUS_SM, color, size};
use crate::ui::widgets::{StateWord, decorate_interactive, paint_truncated};

const TREE_PADDING: f32 = 8.0;
const CONNECTOR_WIDTH: f32 = 2.0;
// Contorno oscuro detras de las lineas para que se lean sobre cualquier zona del mapa
const CONNECTOR_OUTLINE_WIDTH: f32 = 5.0;
const ICON_ASPECT: f32 = 0.73;
const ICON_SLOT_MARGIN: f32 = 8.0;
const ROOT_ICON_SCALE: f32 = 1.33;

// Medida compacta: el ancho por componente baja hasta este minimo; por debajo hay scroll
const COMPACT_MIN_SLOT: f32 = 40.0;
const COMPACT_GAP_X: f32 = 3.0;
const COMPACT_LEVEL_GAP: f32 = 18.0;
// Con menos ancho por componente que esto, la placa muestra solo el costo
const COMPACT_NAMES_MIN_SLOT: f32 = 84.0;
const PLATE_WITH_NAME_H: f32 = 38.0;
const PLATE_COST_ONLY_H: f32 = 20.0;
// Separacion entre placas vecinas y margen del texto en la medida compacta: con 40 px de
// ancho cabe un costo de 4 cifras ("2.000") en Geist Mono de 12 px
const COMPACT_PLATE_INSET: f32 = 2.0;

#[derive(Debug, Clone, Copy)]
pub struct TreeGeometry {
    slot_w: f32,
    gap_x: f32,
    root_icon: Vec2,
    child_icon: Vec2,
    plate_h: f32,
    level_gap: f32,
    show_names: bool,
    plate_inset: f32,
    text_size: f32,
    padding: f32,
    connector_width: f32,
    connector_outline: f32,
}

impl TreeGeometry {
    // Ventanas fijadas sobre el juego (medida original, no se ajusta)
    pub const PINNED: Self = Self {
        slot_w: 96.0,
        gap_x: 8.0,
        root_icon: Vec2::new(64.0, 47.0),
        child_icon: Vec2::new(48.0, 35.0),
        plate_h: PLATE_WITH_NAME_H,
        level_gap: 24.0,
        show_names: true,
        plate_inset: 4.0,
        text_size: size::CAPTION,
        padding: TREE_PADDING,
        connector_width: CONNECTOR_WIDTH,
        connector_outline: CONNECTOR_OUTLINE_WIDTH,
    };

    // Misma forma con todo multiplicado (iconos, placas, texto y lineas): la usa la
    // ventana fijada cuando el usuario la agranda o achica
    pub fn scaled(self, factor: f32) -> Self {
        Self {
            slot_w: self.slot_w * factor,
            gap_x: self.gap_x * factor,
            root_icon: self.root_icon * factor,
            child_icon: self.child_icon * factor,
            plate_h: self.plate_h * factor,
            level_gap: self.level_gap * factor,
            show_names: self.show_names,
            plate_inset: self.plate_inset * factor,
            text_size: self.text_size * factor,
            padding: self.padding * factor,
            connector_width: (self.connector_width * factor).max(1.0),
            connector_outline: (self.connector_outline * factor).max(2.0),
        }
    }

    // Panel de detalle: reparte el ancho disponible entre los componentes de la ultima fila
    pub fn fit(root: &CraftTreeNode, available_width: f32) -> Self {
        let leaves = leaf_count(&NodeKind::Item(root)).max(1) as f32;
        let usable = available_width - TREE_PADDING * 2.0 - COMPACT_GAP_X * (leaves - 1.0);
        let slot_w = (usable / leaves).clamp(COMPACT_MIN_SLOT, Self::PINNED.slot_w);
        let child_w = (slot_w - ICON_SLOT_MARGIN).min(Self::PINNED.child_icon.x);
        let root_w = (child_w * ROOT_ICON_SCALE).min(Self::PINNED.root_icon.x);
        let show_names = slot_w >= COMPACT_NAMES_MIN_SLOT;
        Self {
            slot_w,
            gap_x: COMPACT_GAP_X,
            root_icon: Vec2::new(root_w, root_w * ICON_ASPECT),
            child_icon: Vec2::new(child_w, child_w * ICON_ASPECT),
            plate_h: if show_names { PLATE_WITH_NAME_H } else { PLATE_COST_ONLY_H },
            level_gap: COMPACT_LEVEL_GAP,
            show_names,
            plate_inset: COMPACT_PLATE_INSET,
            text_size: size::CAPTION,
            padding: TREE_PADDING,
            connector_width: CONNECTOR_WIDTH,
            connector_outline: CONNECTOR_OUTLINE_WIDTH,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum NodeKind<'a> {
    Item(&'a CraftTreeNode),
    // `buy`: es la receta de un item de la build que falta
    RecipeScroll { cost: u32, used: bool, buy: bool },
}

impl NodeKind<'_> {
    // Lo tienes o quedo dentro de un item que tienes: en ambos casos ya esta comprado
    fn owned(&self) -> bool {
        match self {
            NodeKind::Item(node) => node.owned_in_inventory || node.used_in_owned,
            NodeKind::RecipeScroll { used, .. } => *used,
        }
    }
}

fn children_of<'a>(kind: &NodeKind<'a>) -> Vec<NodeKind<'a>> {
    match kind {
        NodeKind::RecipeScroll { .. } => Vec::new(),
        NodeKind::Item(node) => {
            let mut children: Vec<NodeKind<'a>> = node.children.iter().map(NodeKind::Item).collect();
            let bought = node.owned_in_inventory || node.used_in_owned;
            // La receta de un item ya armado solo se dibuja cuando se ve su arbol
            if node.scroll_cost > 0 && (!bought || !node.children.is_empty()) {
                children.push(NodeKind::RecipeScroll { cost: node.scroll_cost, used: bought, buy: false });
            }
            children
        }
    }
}

fn leaf_count(kind: &NodeKind<'_>) -> usize {
    let children = children_of(kind);
    if children.is_empty() {
        1
    } else {
        children.iter().map(leaf_count).sum()
    }
}

pub struct TreeRenderOptions<'a> {
    pub interactive: bool,
    pub root_unbuildable: bool,
    // Items de la build que faltan: sus nodos llevan la marca azul
    pub to_buy: Option<&'a BTreeSet<String>>,
}

impl TreeRenderOptions<'_> {
    fn is_to_buy(&self, item_id: &str) -> bool {
        self.to_buy.is_some_and(|items| items.contains(item_id))
    }
}

pub fn measure_tree_canvas_size(root: &CraftTreeNode, geometry: &TreeGeometry) -> Vec2 {
    let kind = NodeKind::Item(root);
    let width = subtree_width(&kind, geometry) + geometry.padding * 2.0;
    let depth = tree_depth(&kind);
    let root_h = geometry.root_icon.y + geometry.plate_h;
    let child_h = geometry.child_icon.y + geometry.plate_h;
    let height = root_h
        + depth.saturating_sub(1) as f32 * (child_h + geometry.level_gap)
        + geometry.padding * 2.0;
    Vec2::new(width, height)
}

fn subtree_width(kind: &NodeKind<'_>, geometry: &TreeGeometry) -> f32 {
    let children = children_of(kind);
    if children.is_empty() {
        return geometry.slot_w;
    }
    let total: f32 = children.iter().map(|c| subtree_width(c, geometry)).sum::<f32>()
        + geometry.gap_x * children.len().saturating_sub(1) as f32;
    total.max(geometry.slot_w)
}

fn tree_depth(kind: &NodeKind<'_>) -> usize {
    1 + children_of(kind).iter().map(tree_depth).max().unwrap_or(0)
}

// Devuelve el item del nodo clicado (solo si `options.interactive`)
pub fn render_visual_craft_tree(
    ui: &mut egui::Ui,
    dataset: &MidwayDataset,
    icons: &mut IconCache,
    root: &CraftTreeNode,
    options: &TreeRenderOptions,
    geometry: &TreeGeometry,
) -> Option<String> {
    let canvas_size = measure_tree_canvas_size(root, geometry);
    let (canvas_rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(canvas_size.x), canvas_size.y),
        Sense::hover(),
    );
    let mut draw = GraphicCtx {
        ui,
        dataset,
        icons,
        options,
        geometry,
        clicked: None,
        node_seq: 0,
    };
    draw.subtree(
        NodeKind::Item(root),
        canvas_rect.center().x,
        canvas_rect.top() + geometry.padding,
        0,
    );
    draw.clicked
}

// Arbol compacto para el panel de detalle: cabe en el ancho y, si no alcanza ni con la
// medida minima, se desplaza en horizontal
pub fn render_compact_craft_tree(
    ui: &mut egui::Ui,
    dataset: &MidwayDataset,
    icons: &mut IconCache,
    root: &CraftTreeNode,
    options: &TreeRenderOptions,
) -> Option<String> {
    let geometry = TreeGeometry::fit(root, ui.available_width());
    if measure_tree_canvas_size(root, &geometry).x <= ui.available_width() {
        return render_visual_craft_tree(ui, dataset, icons, root, options, &geometry);
    }
    egui::ScrollArea::horizontal()
        .id_salt(("compact_tree_scroll", &root.item_id))
        .show(ui, |ui| render_visual_craft_tree(ui, dataset, icons, root, options, &geometry))
        .inner
}

struct GraphicCtx<'u, 'd> {
    ui: &'u mut egui::Ui,
    dataset: &'d MidwayDataset,
    icons: &'u mut IconCache,
    options: &'u TreeRenderOptions<'u>,
    geometry: &'u TreeGeometry,
    clicked: Option<String>,
    node_seq: usize,
}

impl GraphicCtx<'_, '_> {
    fn subtree(&mut self, kind: NodeKind<'_>, center_x: f32, top_y: f32, depth: usize) {
        let geo = *self.geometry;
        let icon_size = if depth == 0 { geo.root_icon } else { geo.child_icon };
        let icon_rect = Rect::from_center_size(Pos2::new(center_x, top_y + icon_size.y * 0.5), icon_size);
        let node_bottom = top_y + icon_size.y + geo.plate_h;

        // La receta de un item de la build que falta tambien hay que comprarla
        let parent_to_buy = self.is_marked(&kind);
        let children: Vec<NodeKind<'_>> = children_of(&kind)
            .into_iter()
            .map(|child| match child {
                NodeKind::RecipeScroll { cost, used, .. } => NodeKind::RecipeScroll { cost, used, buy: parent_to_buy && !used },
                item => item,
            })
            .collect();
        if !children.is_empty() {
            let widths: Vec<f32> = children.iter().map(|c| subtree_width(c, &geo)).collect();
            let total: f32 = widths.iter().sum::<f32>() + geo.gap_x * (children.len() - 1) as f32;
            let child_top = node_bottom + geo.level_gap;
            let mid_y = node_bottom + geo.level_gap * 0.5;

            let mut cursor = center_x - total * 0.5;
            let centers: Vec<f32> = widths
                .iter()
                .map(|w| {
                    let c = cursor + w * 0.5;
                    cursor += w + geo.gap_x;
                    c
                })
                .collect();

            // Primero el contorno oscuro, encima la linea visible
            for is_outline in [true, false] {
                let painter = self.ui.painter();
                let width = if is_outline { geo.connector_outline } else { geo.connector_width };
                let base = if is_outline { color::ICON_BASE } else { color::MUTED_FOREGROUND };
                painter.line_segment([Pos2::new(center_x, node_bottom), Pos2::new(center_x, mid_y)], Stroke::new(width, base));
                if let (Some(&first), Some(&last)) = (centers.first(), centers.last()) {
                    painter.line_segment([Pos2::new(first, mid_y), Pos2::new(last, mid_y)], Stroke::new(width, base));
                }
                for (child, &cx) in children.iter().zip(&centers) {
                    let branch = if !is_outline && child.owned() { color::SUCCESS } else { base };
                    painter.line_segment([Pos2::new(cx, mid_y), Pos2::new(cx, child_top)], Stroke::new(width, branch));
                }
            }

            for (child, cx) in children.into_iter().zip(centers) {
                self.subtree(child, cx, child_top, depth + 1);
            }
        }

        self.node(kind, icon_rect, depth);
    }

    // El nodo falta y es parte de la build del heroe
    fn is_marked(&self, kind: &NodeKind<'_>) -> bool {
        match kind {
            NodeKind::Item(node) => {
                !node.owned_in_inventory && !node.used_in_owned && self.options.is_to_buy(&node.item_id)
            }
            NodeKind::RecipeScroll { buy, .. } => *buy,
        }
    }

    fn node(&mut self, kind: NodeKind<'_>, icon_rect: Rect, depth: usize) {
        let geo = *self.geometry;
        let marked = self.is_marked(&kind);
        let egui_ctx = self.ui.ctx().clone();
        let (title, sub, state_word, sub_color, sub_font, frame, icon_path) = match kind {
            NodeKind::RecipeScroll { cost, used, buy } => (
                tr("Receta", "Recipe").to_owned(),
                if used { StateWord::crafted().full.to_owned() } else { theme::format_gold(cost) },
                used.then(StateWord::crafted),
                if used {
                    color::SUCCESS
                } else if buy {
                    color::INFO
                } else {
                    color::FOREGROUND
                },
                if used { theme::semibold_font(geo.text_size) } else { theme::mono_font(geo.text_size) },
                if used {
                    IconFrame::new(color::SUCCESS).width(2.0)
                } else if buy {
                    IconFrame::new(color::INFO).width(2.0)
                } else {
                    IconFrame::new(color::BORDER)
                },
                self.dataset.recipe_icon_path.as_deref(),
            ),
            NodeKind::Item(node) => {
                let entry = self.dataset.items.get(&node.item_id);
                let owned = node.owned_in_inventory || node.used_in_owned;
                let owned_word = if node.used_in_owned { StateWord::crafted() } else { StateWord::inventory() };
                let buy = !owned && self.options.is_to_buy(&node.item_id);
                let frame = if owned {
                    IconFrame::new(color::SUCCESS).width(2.0)
                } else if buy {
                    IconFrame::new(color::INFO).width(2.0)
                } else if depth == 0 && self.options.root_unbuildable {
                    IconFrame::new(color::DESTRUCTIVE).width(2.0)
                } else {
                    IconFrame::new(entry.map_or(color::BORDER, theme::item_tier_color)).width(1.5)
                };
                (
                    node.display_name.clone(),
                    if owned { owned_word.full.to_owned() } else { theme::format_gold(node.cost) },
                    owned.then_some(owned_word),
                    if owned {
                        color::SUCCESS
                    } else if buy {
                        color::INFO
                    } else {
                        color::FOREGROUND
                    },
                    if owned { theme::semibold_font(geo.text_size) } else { theme::mono_font(geo.text_size) },
                    frame,
                    node.icon_path.as_deref().or(entry.and_then(|e| e.icon_path.as_deref())),
                )
            }
        };

        let tex = self.icons.get(&egui_ctx, icon_path);
        paint_framed_icon(self.ui.painter(), icon_rect, tex, &title, &frame);

        let tooltip = if marked { format!("{title}\n{BUILD_MARK_WORD}: {sub}") } else { format!("{title}\n{sub}") };
        let painter = self.ui.painter();

        // Placa opaca bajo el icono: el texto nunca queda sobre el juego transparente
        let plate_w = geo.slot_w - geo.plate_inset;
        let plate = Rect::from_min_size(
            Pos2::new(icon_rect.center().x - plate_w * 0.5, icon_rect.bottom() + 2.0),
            Vec2::new(plate_w, geo.plate_h - 4.0),
        );
        painter.rect_filled(plate, RADIUS_SM, color::POPOVER);
        painter.rect_stroke(plate, RADIUS_SM, Stroke::new(1.0, color::BORDER), egui::StrokeKind::Inside);
        let text_w = plate.width() - geo.plate_inset;
        // La palabra de estado se acorta si la placa es angosta, en vez de cortarse con puntos
        let sub = match state_word {
            Some(word) => word.fitting(painter, sub_font.clone(), text_w).to_owned(),
            None => sub,
        };
        // La marca lleva su palabra junto al oro cuando la placa tiene ancho para las dos
        let sub = if marked {
            let with_word = format!("{BUILD_MARK_WORD} {sub}");
            let fits = painter.layout_no_wrap(with_word.clone(), sub_font.clone(), sub_color).size().x <= text_w;
            if fits { with_word } else { sub }
        } else {
            sub
        };
        if geo.show_names {
            paint_truncated(
                painter,
                Pos2::new(plate.center().x, plate.top() + 2.0),
                Align2::CENTER_TOP,
                &title,
                theme::semibold_font(geo.text_size),
                color::FOREGROUND,
                text_w,
            );
            paint_truncated(
                painter,
                Pos2::new(plate.center().x, plate.bottom() - 2.0),
                Align2::CENTER_BOTTOM,
                &sub,
                sub_font,
                sub_color,
                text_w,
            );
        } else {
            paint_truncated(painter, plate.center(), Align2::CENTER_CENTER, &sub, sub_font, sub_color, text_w);
        }

        if self.options.interactive {
            self.interact(kind, icon_rect.union(plate), depth, &tooltip);
        }
    }

    // Clic para abrir el componente y tooltip con el nombre (la placa compacta solo muestra el costo)
    fn interact(&mut self, kind: NodeKind<'_>, rect: Rect, depth: usize, tooltip: &str) {
        self.node_seq += 1;
        let NodeKind::Item(node) = kind else {
            self.ui
                .interact(rect, self.ui.scope_id().with(("tree_node", self.node_seq)), Sense::hover())
                .on_hover_text(tooltip);
            return;
        };
        let sense = if depth > 0 { Sense::click() } else { Sense::hover() };
        let resp = self
            .ui
            .interact(rect, self.ui.scope_id().with(("tree_node", self.node_seq)), sense);
        if depth > 0 {
            decorate_interactive(self.ui, rect, &resp);
        }
        if resp.clicked() {
            self.clicked = Some(node.item_id.clone());
        }
        resp.on_hover_text(tooltip);
    }
}
