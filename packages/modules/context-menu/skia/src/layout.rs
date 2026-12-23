//! Vertical row layout, preview/accessory placement types, intrinsic size estimation, and
//! interactive accessory subtree hit-rect computation for `nativeview-context-menu-skia`.

use nativeview_abi::InteractionEvent;
use nativeview_context_menu::policy::{menu_item_height, menu_separator_height};
use nativeview_context_menu::{MenuRowKind, StackRect};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Interaction, Layout, TextContent};

/// Height of the popup title header row.
const TITLE_HEADER_HEIGHT: f32 = 26.0;
/// Height of an inline section header row.
const SECTION_HEADER_HEIGHT: f32 = 24.0;
/// Extra height of an action row with a subtitle line.
const SUBTITLE_EXTRA_HEIGHT: f32 = 14.0;
/// Horizontal padding inside an accessory pill/strip when laying out child hit targets.
const ACCESSORY_PAD_X: f32 = 6.0;
/// Vertical padding inside an accessory pill/strip when laying out child hit targets.
const ACCESSORY_PAD_Y: f32 = 4.0;
/// Gap between laid-out interactive children inside an accessory container.
const ACCESSORY_CHILD_GAP: f32 = 4.0;

/// Flattened row laid out vertically inside a popup panel.
#[derive(Debug, Clone, PartialEq)]
pub struct SkiaMenuRow {
    /// Vertical offset in panel-local logical px.
    pub y: f32,
    /// Row height in logical px.
    pub height: f32,
    /// Row payload.
    pub kind: MenuRowKind,
}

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

/// Rows of a laid-out panel plus the content extent its width and height derive from.
#[derive(Debug, Default)]
pub(crate) struct PanelLayout {
    pub rows: Vec<SkiaMenuRow>,
    /// Bottom of the last row (panel-local logical px, before bottom padding).
    pub bottom: f32,
    /// Longest label in characters (at least the caller's minimum).
    pub max_chars: usize,
}

/// Stacks `kinds` downwards from `top`. A leading `Header` is the popup title when `titled`.
pub(crate) fn layout_rows(kinds: Vec<MenuRowKind>, top: f32, titled: bool, min_chars: usize) -> PanelLayout {
    let item_h = menu_item_height();
    let mut y = top;
    let mut max_chars = min_chars;
    let mut rows = Vec::with_capacity(kinds.len());
    for (i, kind) in kinds.into_iter().enumerate() {
        let height = match &kind {
            MenuRowKind::Separator => menu_separator_height(),
            MenuRowKind::Header(_) if titled && i == 0 => TITLE_HEADER_HEIGHT,
            MenuRowKind::Header(_) => SECTION_HEADER_HEIGHT,
            MenuRowKind::Action { subtitle: Some(_), .. } => item_h + SUBTITLE_EXTRA_HEIGHT,
            _ => item_h,
        };
        if let Some(title) = kind.title() {
            max_chars = max_chars.max(title.chars().count());
        }
        rows.push(SkiaMenuRow { y, height, kind });
        y += height;
    }
    PanelLayout { rows, bottom: y, max_chars }
}

/// Index of the row of `rows` (laid out from `(origin_x, origin_y)` in a `width` x `height`
/// panel) under surface point `(x, y)`.
pub(crate) fn hit_row(
    rows: &[SkiaMenuRow],
    (origin_x, origin_y, width, height): (f32, f32, f32, f32),
    x: f32,
    y: f32,
) -> Option<usize> {
    if x < origin_x || x > origin_x + width || y < origin_y || y > origin_y + height {
        return None;
    }
    let ly = y - origin_y;
    rows.iter().position(|r| ly >= r.y && ly < r.y + r.height)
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
