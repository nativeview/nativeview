//! Placement of the surfaces around a menu panel, the lifted preview and the accessories, with
//! their intrinsic sizes and the hit rects of interactive accessory subtrees.

use nativeview_abi::InteractionEvent;
use nativeview_context_menu::policy::{CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX, menu_viewport_margin};
use nativeview_context_menu::{
    AccessoryPlacementInput, DEFAULT_ACCESSORY_SIZE, DEFAULT_ACCESSORY_STACK_GAP,
    DEFAULT_PREVIEW_SIZE, DEFAULT_STACK_GAP, MenuAccessory, MenuStackInput, PreviewConfig, PreviewSize,
    StackRect, compute_menu_stack,
};
use nativeview_store::{NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, Interaction, Layout, TextContent};

/// Horizontal padding inside an accessory pill/strip when laying out child hit targets.
const ACCESSORY_PAD_X: f32 = 6.0;
/// Vertical padding inside an accessory pill/strip when laying out child hit targets.
const ACCESSORY_PAD_Y: f32 = 4.0;
/// Gap between laid-out interactive children inside an accessory container.
const ACCESSORY_CHILD_GAP: f32 = 4.0;

/// Laid-out clickable child target inside an interactive [`PlacedAccessory`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedChildHit {
    /// Live scene node ID inside the accessory subtree.
    pub node_id: NodeId,
    /// Left coordinate in surface logical px.
    pub x: f32,
    /// Top coordinate in surface logical px.
    pub y: f32,
    /// Width in logical px.
    pub width: f32,
    /// Height in logical px.
    pub height: f32,
}

impl PlacedChildHit {
    /// Returns `true` when `(px, py)` lies inside this child hit rect.
    #[inline]
    #[must_use]
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }
}

/// Viewport-clamped placement of a custom lifted preview surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedPreview {
    /// Custom scene node rendered as the lifted preview.
    pub node_id: NodeId,
    /// Left coordinate in surface logical px.
    pub x: f32,
    /// Top coordinate in surface logical px.
    pub y: f32,
    /// Width in logical px.
    pub width: f32,
    /// Height in logical px.
    pub height: f32,
    /// Corner radius in logical px.
    pub border_radius: f32,
    /// Optional platter background color override from [`nativeview_context_menu::PreviewConfig`].
    pub background_color: Option<Rgba>,
}

impl PlacedPreview {
    /// Returns `true` when `(px, py)` lies inside this preview rect.
    #[inline]
    #[must_use]
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }

    /// Bounding [`StackRect`].
    #[inline]
    #[must_use]
    pub const fn rect(self) -> StackRect {
        StackRect::new(self.x, self.y, self.width, self.height)
    }
}

/// Viewport-clamped placement of one [`nativeview_context_menu::MenuAccessory`] overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedAccessory {
    /// Live scene node rendered inside this accessory overlay.
    pub node_id: NodeId,
    /// Left coordinate in surface logical px.
    pub x: f32,
    /// Top coordinate in surface logical px.
    pub y: f32,
    /// Width in logical px.
    pub width: f32,
    /// Height in logical px.
    pub height: f32,
    /// Whether this accessory accepts pointer hits (`false` = pointer-events transparent).
    pub interactive: bool,
    /// Laid-out interactive child rects inside this accessory for precise hit routing.
    pub child_hits: Vec<PlacedChildHit>,
}

impl PlacedAccessory {
    /// Returns `true` when `(px, py)` lies inside this accessory rect.
    #[inline]
    #[must_use]
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }

    /// Bounding [`StackRect`].
    #[inline]
    #[must_use]
    pub const fn rect(&self) -> StackRect {
        StackRect::new(self.x, self.y, self.width, self.height)
    }

    /// Resolves the target [`NodeId`] at `(px, py)` inside this accessory (matching a laid-out
    /// child target if present, else falling back to [`Self::node_id`]).
    #[inline]
    #[must_use]
    pub fn hit_target(&self, px: f32, py: f32) -> Option<NodeId> {
        if !self.interactive || !self.contains(px, py) {
            return None;
        }
        if let Some(child) = self.child_hits.iter().find(|c| c.contains(px, py)) {
            return Some(child.node_id);
        }
        Some(self.node_id)
    }
}

/// Result of hit-testing a surface point `(x, y)` against an open context menu stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextMenuHit {
    /// Pointer hit row `index` in the primary menu panel.
    MenuRow(usize),
    /// Pointer hit row `index` in the open cascading submenu panel.
    CascadeRow {
        /// Identifier of the open cascading submenu.
        submenu_id: u32,
        /// Row index inside the cascading submenu panel.
        row_index: usize,
    },
    /// Pointer hit the lifted preview card (`node_id`).
    Preview(NodeId),
    /// Pointer hit an interactive [`PlacedAccessory`], routed to `target_node` inside its subtree.
    Accessory {
        /// Root node ID of the hit accessory overlay.
        accessory_node: NodeId,
        /// Specific interactive node inside the accessory subtree receiving the press.
        target_node: NodeId,
    },
}

/// Rescales/translates previously laid-out child hit rects when a stretched accessory changes size
/// during a store-less relayout (e.g. submenu navigation).
pub(crate) fn rescale_child_hits(
    old: &[PlacedChildHit],
    old_rect: StackRect,
    new_rect: StackRect,
) -> Vec<PlacedChildHit> {
    let old_inner_w = (old_rect.w - ACCESSORY_PAD_X * 2.0).max(1.0);
    let old_inner_h = (old_rect.h - ACCESSORY_PAD_Y * 2.0).max(1.0);
    let new_inner_w = (new_rect.w - ACCESSORY_PAD_X * 2.0).max(1.0);
    let new_inner_h = (new_rect.h - ACCESSORY_PAD_Y * 2.0).max(1.0);
    let sx = new_inner_w / old_inner_w;
    let sy = new_inner_h / old_inner_h;
    old.iter()
        .map(|c| {
            let rel_x = c.x - (old_rect.x + ACCESSORY_PAD_X);
            let rel_y = c.y - (old_rect.y + ACCESSORY_PAD_Y);
            PlacedChildHit {
                node_id: c.node_id,
                x: new_rect.x + ACCESSORY_PAD_X + rel_x * sx,
                y: new_rect.y + ACCESSORY_PAD_Y + rel_y * sy,
                width: (c.width * sx).max(1.0),
                height: (c.height * sy).max(1.0),
            }
        })
        .collect()
}

#[inline]
fn explicit_px(len: nativeview_store::Length) -> Option<f32> {
    let v = len.value();
    (len.is_points() && v.is_finite() && v > 0.0).then_some(v)
}

fn collect_text_metrics(store: &NodeStore, node: NodeId, depth: usize, max_chars: &mut usize, lines: &mut usize) {
    if depth > 6 || !store.is_live(node) {
        return;
    }
    if let Some(tc) = store.try_row::<TextContent>(node) {
        let text = tc.text();
        if !text.is_empty() {
            *max_chars = (*max_chars).max(text.chars().count());
            *lines += 1;
        }
    }
    for &child in store.children(node) {
        collect_text_metrics(store, child, depth + 1, max_chars, lines);
    }
}

/// Estimates logical `(width, height)` for an off-screen `Preview` or `MenuAccessory` node from
/// its explicit `Layout` dimensions or subtree text/child count.
pub(crate) fn estimate_node_size(
    store: &NodeStore,
    node: NodeId,
    fallback: (f32, f32),
) -> (f32, f32) {
    if !store.is_live(node) {
        return fallback;
    }
    let lay = store.try_row::<Layout>(node);
    let mut w = lay
        .as_ref()
        .and_then(|l| explicit_px(l.width()).or_else(|| explicit_px(l.min_width())));
    let mut h = lay
        .as_ref()
        .and_then(|l| explicit_px(l.height()).or_else(|| explicit_px(l.min_height())));

    if w.is_none() || h.is_none() {
        let targets = collect_interactive_targets(store, node);
        let is_row = is_row_container(store, node);
        if !targets.is_empty() && is_row {
            let mut sum_w = ACCESSORY_PAD_X * 2.0;
            for (i, &t) in targets.iter().enumerate() {
                if i > 0 {
                    sum_w += ACCESSORY_CHILD_GAP;
                }
                let mut chars = 0usize;
                let mut lines = 0usize;
                collect_text_metrics(store, t, 0, &mut chars, &mut lines);
                sum_w += (chars.max(1) as f32 * 9.0 + 18.0).max(28.0);
            }
            w.get_or_insert(sum_w.max(fallback.0));
            h.get_or_insert(fallback.1);
        } else {
            let mut max_chars = 0usize;
            let mut lines = 0usize;
            collect_text_metrics(store, node, 0, &mut max_chars, &mut lines);
            if lines > 0 {
                let est_w = (max_chars as f32 * 8.0 + 24.0).clamp(fallback.0.min(120.0), 360.0);
                let est_h = (lines as f32 * 20.0 + 16.0).max(fallback.1);
                w.get_or_insert(est_w);
                h.get_or_insert(est_h);
            }
        }
    }

    (w.unwrap_or(fallback.0), h.unwrap_or(fallback.1))
}

/// Returns `true` when `node` (or its single inner container) uses horizontal flex layout.
pub(crate) fn is_row_container(store: &NodeStore, node: NodeId) -> bool {
    let mut cur = node;
    for _ in 0..3 {
        if let Some(l) = store.try_row::<Layout>(cur) {
            if matches!(l.flex_direction(), FlexDirection::Row | FlexDirection::RowReverse) {
                return true;
            }
            if matches!(l.flex_direction(), FlexDirection::Column | FlexDirection::ColumnReverse) {
                let kids = store.children(cur);
                if kids.len() == 1 {
                    cur = kids[0];
                    continue;
                }
                return false;
            }
        }
        let kids = store.children(cur);
        if kids.len() == 1 {
            cur = kids[0];
        } else {
            break;
        }
    }
    // Default accessory strips without an explicit column direction lay items horizontally.
    store.children(cur).len() > 1
}

/// Collects press-listening nodes inside `root`'s subtree (shallowest interactive layer).
pub(crate) fn collect_interactive_targets(store: &NodeStore, root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    fn visit(store: &NodeStore, node: NodeId, depth: usize, out: &mut Vec<NodeId>) {
        if depth > 6 || !store.is_live(node) {
            return;
        }
        let is_pressable = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.listeners().contains(InteractionEvent::Press));
        if is_pressable {
            out.push(node);
            return;
        }
        for &child in store.children(node) {
            visit(store, child, depth + 1, out);
        }
    }
    for &child in store.children(root) {
        visit(store, child, 1, &mut out);
    }
    out
}

/// Computes non-overlapping child hit rects inside `rect` for an interactive `MenuAccessory`.
pub(crate) fn compute_accessory_child_hits(
    store: &NodeStore,
    acc_node: NodeId,
    rect: StackRect,
) -> Vec<PlacedChildHit> {
    if !store.is_live(acc_node) {
        return Vec::new();
    }
    let targets = collect_interactive_targets(store, acc_node);
    if targets.is_empty() {
        return Vec::new();
    }
    let count = targets.len() as f32;
    let inner_x = rect.x + ACCESSORY_PAD_X;
    let inner_y = rect.y + ACCESSORY_PAD_Y;
    let inner_w = (rect.w - ACCESSORY_PAD_X * 2.0).max(1.0);
    let inner_h = (rect.h - ACCESSORY_PAD_Y * 2.0).max(1.0);

    let mut hits = Vec::with_capacity(targets.len());
    if is_row_container(store, acc_node) {
        let total_gap = ACCESSORY_CHILD_GAP * (count - 1.0);
        let cell_w = ((inner_w - total_gap) / count).max(1.0);
        for (i, node_id) in targets.into_iter().enumerate() {
            let cx = inner_x + (i as f32) * (cell_w + ACCESSORY_CHILD_GAP);
            hits.push(PlacedChildHit {
                node_id,
                x: cx,
                y: inner_y,
                width: cell_w,
                height: inner_h,
            });
        }
    } else {
        let total_gap = ACCESSORY_CHILD_GAP * (count - 1.0);
        let cell_h = ((inner_h - total_gap) / count).max(1.0);
        for (i, node_id) in targets.into_iter().enumerate() {
            let cy = inner_y + (i as f32) * (cell_h + ACCESSORY_CHILD_GAP);
            hits.push(PlacedChildHit {
                node_id,
                x: inner_x,
                y: cy,
                width: inner_w,
                height: cell_h,
            });
        }
    }
    hits
}

/// Computes viewport-clamped `(origin_x, origin_y, preview, accessories)` for a menu with a
/// preview and/or companion accessories.
#[allow(clippy::too_many_arguments)]
pub(crate) fn place_stack_extras(
    store: Option<&NodeStore>,
    custom_preview: Option<(NodeId, PreviewConfig)>,
    accessories_spec: &[MenuAccessory],
    prev_preview: Option<PlacedPreview>,
    prev_accs: &[PlacedAccessory],
    anchor: (f32, f32),
    menu_size: (f32, f32),
    viewport: (f32, f32),
    is_rtl: bool,
) -> (f32, f32, Option<PlacedPreview>, Vec<PlacedAccessory>) {
    let margin = menu_viewport_margin();
    let preview_size = custom_preview.map(|(pv_nid, pv)| {
        let fallback = prev_preview
            .filter(|prev| prev.node_id == pv_nid)
            .map_or(DEFAULT_PREVIEW_SIZE, |prev| (prev.width, prev.height));
        let est = store.map_or(fallback, |s| estimate_node_size(s, pv_nid, DEFAULT_PREVIEW_SIZE));
        let w = if pv.width.is_finite() && pv.width > 0.0 {
            pv.width
        } else if pv.size_mode == PreviewSize::Stretch {
            let avail_vw = (viewport.0 - 2.0 * margin).max(0.0);
            if avail_vw > 0.0 { menu_size.0.max(est.0).min(avail_vw) } else { menu_size.0.max(est.0) }
        } else {
            est.0
        };
        let h = if pv.height.is_finite() && pv.height > 0.0 { pv.height } else { est.1 };
        (w, h)
    });
    let acc_inputs: Vec<AccessoryPlacementInput> = accessories_spec
        .iter()
        .enumerate()
        .map(|(idx, acc)| {
            let prev_sz = prev_accs
                .iter()
                .find(|p| p.node_id == acc.node_id)
                .map_or(DEFAULT_ACCESSORY_SIZE, |p| (p.width, p.height));
            let size = store.map_or(prev_sz, |s| estimate_node_size(s, acc.node_id, DEFAULT_ACCESSORY_SIZE));
            AccessoryPlacementInput {
                key: idx,
                location: acc.location,
                edge: acc.edge,
                alignment: acc.alignment,
                offset_x: acc.offset_x,
                offset_y: acc.offset_y,
                size,
            }
        })
        .collect();
    let stack = compute_menu_stack(&MenuStackInput {
        anchor_point: Some(anchor),
        trigger_rect: None,
        viewport: Some(viewport),
        viewport_margin: margin,
        stack_gap: DEFAULT_STACK_GAP,
        accessory_stack_gap: DEFAULT_ACCESSORY_STACK_GAP,
        menu_size,
        preview_size,
        accessories: &acc_inputs,
        is_rtl,
    });
    let preview = custom_preview.zip(stack.preview).map(|((pv_nid, pv), r)| PlacedPreview {
        node_id: pv_nid,
        x: r.x,
        y: r.y,
        width: r.w,
        height: r.h,
        border_radius: if pv.border_radius.is_finite() && pv.border_radius >= 0.0 {
            pv.border_radius
        } else {
            f32::from(CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX)
        },
        background_color: pv.background_color.map(Rgba),
    });
    let accessories = accessories_spec
        .iter()
        .enumerate()
        .filter_map(|(idx, acc)| {
            let (_, r) = stack.accessories.iter().find(|(k, _)| *k == idx)?;
            let child_hits = if !acc.interactive {
                Vec::new()
            } else if let Some(s) = store {
                compute_accessory_child_hits(s, acc.node_id, *r)
            } else if let Some(old) = prev_accs.iter().find(|p| p.node_id == acc.node_id) {
                rescale_child_hits(&old.child_hits, old.rect(), *r)
            } else {
                Vec::new()
            };
            Some(PlacedAccessory { node_id: acc.node_id, x: r.x, y: r.y, width: r.w, height: r.h, interactive: acc.interactive, child_hits })
        })
        .collect();
    (stack.menu.x, stack.menu.y, preview, accessories)
}
