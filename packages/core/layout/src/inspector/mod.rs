//! Backend-agnostic Visual Layout & Recomposition Inspector data model.
//!
//! Zero backend or UI-framework dependencies. All hot records are fixed-size `Copy`
//! POD types stored in flat, capacity-retaining buffers so:
//! - When disabled, backends hold only `Option<Box<InspectorState>>` (8 B) and layout engines hold
//!   an empty `Vec<ResolvedBoxEdges>` (`capacity() == 0`, 0 B).
//! - When enabled, per-frame tracking and flash decay perform **0 steady-state heap allocations**.

use core::fmt;

use nativeview_abi::ReprEnum;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    BlendMode, Direction, Display, Isolation, Layout as NvLayout, Position, TextContent, Visual,
    is_translucent_opacity,
};

use crate::scene::{StackingStyleSource, ZOrder};
use crate::MAX_TREE_DEPTH;

mod flags;
pub use flags::{InspectorFlags, LayoutWarningFlags, StackingReasonFlags};

/// Default frame lifetime for paint/dirty flash borders (~300 ms at 60 Hz).
pub const DEFAULT_FLASH_TTL: u8 = 18;

/// Hard per-frame cap on active flash rectangles so full-tree rebuilds never blow frame budgets.
pub const MAX_FLASH_RECTS: usize = 256;

/// Exact resolved CSS box-model edges captured opt-in from Taffy (56 B `Copy` POD).
///
/// Edge order is `[top, right, bottom, left]` in logical points, honoring `margin: auto`,
/// percentage edges, and RTL logical edge resolution.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ResolvedBoxEdges {
    /// Resolved outer margins `[top, right, bottom, left]` in logical points.
    pub margin: [f32; 4],
    /// Resolved border thicknesses `[top, right, bottom, left]` in logical points.
    pub border: [f32; 4],
    /// Resolved inner paddings `[top, right, bottom, left]` in logical points.
    pub padding: [f32; 4],
    /// Measured inner content width in logical points.
    pub content_w: f32,
    /// Measured inner content height in logical points.
    pub content_h: f32,
}

const _: () = assert!(core::mem::size_of::<ResolvedBoxEdges>() == 56);

impl ResolvedBoxEdges {
    /// Derives the outer margin box from a node's border box without storing extra coordinates.
    #[inline]
    pub fn margin_box(self, border_box: LayoutRect) -> LayoutRect {
        let [mt, mr, mb, ml] = self.margin;
        let x = border_box.x - ml;
        let y = border_box.y - mt;
        let width = (border_box.width + ml + mr).max(0.0);
        let height = (border_box.height + mt + mb).max(0.0);
        LayoutRect {
            x,
            y,
            width,
            height,
        }
    }

    /// Derives the padding box by insetting `border_box` by `self.border`.
    #[inline]
    pub fn padding_box(self, border_box: LayoutRect) -> LayoutRect {
        let [bt, br, bb, bl] = self.border;
        let bl = bl.max(0.0).min(border_box.width);
        let bt = bt.max(0.0).min(border_box.height);
        let width = (border_box.width - bl - br.max(0.0)).max(0.0);
        let height = (border_box.height - bt - bb.max(0.0)).max(0.0);
        LayoutRect {
            x: border_box.x + bl,
            y: border_box.y + bt,
            width,
            height,
        }
    }

    /// Derives the inner content box by insetting `padding_box` by `self.padding`.
    #[inline]
    pub fn content_box(self, border_box: LayoutRect) -> LayoutRect {
        let pb = self.padding_box(border_box);
        let [pt, pr, pb_e, pl] = self.padding;
        let pl = pl.max(0.0).min(pb.width);
        let pt = pt.max(0.0).min(pb.height);
        let width = (pb.width - pl - pr.max(0.0)).max(0.0);
        let height = (pb.height - pt - pb_e.max(0.0)).max(0.0);
        LayoutRect {
            x: pb.x + pl,
            y: pb.y + pt,
            width,
            height,
        }
    }

    /// Scales resolved edges by `(sx, sy)` (e.g. under a CSS `Transform2D` scale).
    #[inline]
    pub fn scaled(self, sx: f32, sy: f32) -> Self {
        let sx = if sx.is_finite() && sx > 0.0 { sx } else { 1.0 };
        let sy = if sy.is_finite() && sy > 0.0 { sy } else { 1.0 };
        Self {
            margin: [
                self.margin[0] * sy,
                self.margin[1] * sx,
                self.margin[2] * sy,
                self.margin[3] * sx,
            ],
            border: [
                self.border[0] * sy,
                self.border[1] * sx,
                self.border[2] * sy,
                self.border[3] * sx,
            ],
            padding: [
                self.padding[0] * sy,
                self.padding[1] * sx,
                self.padding[2] * sy,
                self.padding[3] * sx,
            ],
            content_w: self.content_w * sx,
            content_h: self.content_h * sy,
        }
    }
}

/// Computes the 4 non-overlapping rectangular ring bands (`[top, right, bottom, left]`)
/// between `outer` and `inner`. Empty sides have `width == 0.0` or `height == 0.0`.
#[inline]
pub fn ring_bands(outer: LayoutRect, inner: LayoutRect) -> [LayoutRect; 4] {
    let top_h = (inner.y - outer.y).max(0.0);
    let bot_y = (inner.y + inner.height).max(outer.y);
    let bot_h = (outer.y + outer.height - bot_y).max(0.0);
    let left_w = (inner.x - outer.x).max(0.0);
    let right_x = (inner.x + inner.width).max(outer.x);
    let right_w = (outer.x + outer.width - right_x).max(0.0);
    let mid_y = inner.y.max(outer.y);
    let mid_h = ((outer.y + outer.height).min(inner.y + inner.height) - mid_y).max(0.0);
    [
        LayoutRect { x: outer.x, y: outer.y, width: outer.width, height: top_h },
        LayoutRect { x: right_x, y: mid_y, width: right_w, height: mid_h },
        LayoutRect { x: outer.x, y: bot_y, width: outer.width, height: bot_h },
        LayoutRect { x: outer.x, y: mid_y, width: left_w, height: mid_h },
    ]
}

/// Computes the 4 non-overlapping margin bands (`[top, right, bottom, left]`) independently from
/// `[top, right, bottom, left]` margin widths so negative margins on one axis never clip or shrink
/// positive margin bands on the perpendicular axis.
#[inline]
pub fn margin_edge_bands(border_box: LayoutRect, margin: [f32; 4]) -> [LayoutRect; 4] {
    let mt = if margin[0].is_finite() { margin[0].max(0.0) } else { 0.0 };
    let mr = if margin[1].is_finite() { margin[1].max(0.0) } else { 0.0 };
    let mb = if margin[2].is_finite() { margin[2].max(0.0) } else { 0.0 };
    let ml = if margin[3].is_finite() { margin[3].max(0.0) } else { 0.0 };
    let full_x = border_box.x - ml;
    let full_w = (border_box.width + ml + mr).max(0.0);
    [
        LayoutRect { x: full_x, y: border_box.y - mt, width: full_w, height: mt },
        LayoutRect { x: border_box.x + border_box.width, y: border_box.y, width: mr, height: border_box.height.max(0.0) },
        LayoutRect { x: full_x, y: border_box.y + border_box.height, width: full_w, height: mb },
        LayoutRect { x: full_x, y: border_box.y, width: ml, height: border_box.height.max(0.0) },
    ]
}

/// Compact CSS-style formatter for `[top, right, bottom, left]` edge quads (`N`, `V/H`, `T/R/B/L`).
#[derive(Debug, Clone, Copy)]
pub struct CompactEdges(pub [f32; 4]);

impl fmt::Display for CompactEdges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [t, r, b, l] = [
            self.0[0].round() as i32,
            self.0[1].round() as i32,
            self.0[2].round() as i32,
            self.0[3].round() as i32,
        ];
        if t == r && r == b && b == l {
            write!(f, "{t}")
        } else if t == b && l == r {
            write!(f, "{t}/{r}")
        } else {
            write!(f, "{t}/{r}/{b}/{l}")
        }
    }
}

/// Fallback on-demand box-edge resolver for layout engines that do not capture resolved Taffy
/// edges (e.g. `YogaLayoutEngine`). Resolves explicit pixel margins/paddings and `Visual::border_width`.
pub fn resolve_fallback_box_edges(
    store: &NodeStore,
    id: NodeId,
    border_box: LayoutRect,
) -> ResolvedBoxEdges {
    let mut edges = ResolvedBoxEdges::default();
    if let Some(l) = store.try_row::<NvLayout>(id) {
        let px = |len: nativeview_store::Length| {
            if len.is_points() {
                let v = len.value();
                if v.is_finite() { v } else { 0.0 }
            } else {
                0.0
            }
        };
        let is_rtl = if l.padding_inline_logical() || l.margin_inline_logical() {
            let mut cur = Some(id);
            let mut rtl = false;
            for _ in 0..MAX_TREE_DEPTH {
                let Some(node) = cur else {
                    break;
                };
                match store
                    .try_row::<NvLayout>(node)
                    .map_or(Direction::Inherit, |r| r.direction())
                {
                    Direction::Ltr => break,
                    Direction::Rtl => {
                        rtl = true;
                        break;
                    }
                    Direction::Inherit => cur = store.parent(node).filter(|&p| p != node),
                }
            }
            rtl
        } else {
            false
        };
        let (mut ml, mut mr) = (px(l.margin_left()), px(l.margin_right()));
        if l.margin_inline_logical() && is_rtl {
            core::mem::swap(&mut ml, &mut mr);
        }
        edges.margin = [
            px(l.margin_top()),
            mr,
            px(l.margin_bottom()),
            ml,
        ];
        let (mut pl, mut pr) = (
            px(l.padding_left()).max(0.0),
            px(l.padding_right()).max(0.0),
        );
        if l.padding_inline_logical() && is_rtl {
            core::mem::swap(&mut pl, &mut pr);
        }
        if l.padding_phys_right().is_finite() && l.padding_phys_right() > 0.0 {
            pr += l.padding_phys_right();
        }
        if l.padding_phys_left().is_finite() && l.padding_phys_left() > 0.0 {
            pl += l.padding_phys_left();
        }
        edges.padding = [
            px(l.padding_top()).max(0.0),
            pr,
            px(l.padding_bottom()).max(0.0),
            pl,
        ];
    }
    if let Some(v) = store.try_row::<Visual>(id) {
        let bb_id = v.box_borders();
        let bb = (!bb_id.is_none())
            .then(|| store.resource::<nativeview_tables::tables::BoxBorders>(bb_id).map(|b| b.to_owned()))
            .flatten();
        let rtl = bb.as_ref().is_some_and(|b| b.logical_inline)
            && nativeview_tables::tables::is_node_rtl(store, id);
        edges.border = nativeview_tables::tables::BoxBorders::resolve_layout_widths(
            v.border_width(),
            v.border_style(),
            bb.as_ref(),
            rtl,
        );
    }
    let cb = edges.content_box(border_box);
    edges.content_w = cb.width;
    edges.content_h = cb.height;
    edges
}

/// Computes `(is_real_sc, effective_z_index, reasons)` for `id`, matching
/// [`crate::classify_node_sc_with_parent_display`].
pub fn compute_stacking_reasons<S: StackingStyleSource>(
    store: &NodeStore,
    style: &S,
    id: NodeId,
    is_top_layer_root: bool,
) -> (bool, Option<ZOrder>, StackingReasonFlags) {
    let box_parent_display = if id == NodeId::ROOT || is_top_layer_root {
        Display::Block
    } else {
        let mut cur = store.parent(id);
        let mut parent_display = Display::Block;
        for _ in 0..MAX_TREE_DEPTH {
            let Some(p) = cur else {
                break;
            };
            if !style.is_display_contents(store, p) {
                parent_display = style.display_of(store, p);
                break;
            }
            cur = store.parent(p).filter(|&gp| gp != p);
        }
        parent_display
    };

    let pos = style.position_of(store, id);
    let parent_is_flex_or_grid = matches!(
        box_parent_display,
        Display::Flex | Display::InlineFlex | Display::Grid
    );
    let eff_z = if pos != Position::Static || parent_is_flex_or_grid {
        style.z_index_of(store, id)
    } else {
        None
    };

    let mut reasons = StackingReasonFlags::NONE;
    if id == NodeId::ROOT {
        reasons = reasons.with(StackingReasonFlags::ROOT);
    }
    if is_top_layer_root {
        reasons = reasons.with(StackingReasonFlags::TOP_LAYER);
    }
    if eff_z.is_some() {
        reasons = reasons.with(StackingReasonFlags::Z_INDEX);
    }
    if pos == Position::Fixed {
        reasons = reasons.with(StackingReasonFlags::FIXED);
    } else if pos == Position::Sticky {
        reasons = reasons.with(StackingReasonFlags::STICKY);
    }
    if is_translucent_opacity(style.opacity_of(store, id)) {
        reasons = reasons.with(StackingReasonFlags::OPACITY);
    }
    if style.has_transform(store, id) {
        reasons = reasons.with(StackingReasonFlags::TRANSFORM);
    }
    if style.isolation_of(store, id) == Isolation::Isolate
        || style.mix_blend_mode_of(store, id) != BlendMode::Normal
        || style.has_mask_image(store, id)
    {
        reasons = reasons.with(StackingReasonFlags::ISOLATION);
    }
    let extra_table_sc = store
        .node_tables(id)
        .intersects(store.stacking_context_tables());
    let is_real_sc = !reasons.is_empty() || extra_table_sc;
    (is_real_sc, eff_z.map(ZOrder), reasons)
}

/// Evaluates diagnostic [`LayoutWarningFlags`] for a laid-out node.
///
/// `ZERO_SIZE_COLLAPSE` and `OVERFLOW_CLIP` compare against untransformed `layout_box` (skipping
/// `OVERFLOW_CLIP` for scroll containers where overflow is expected), while `OFFSCREEN` compares
/// the transformed/scroll-shifted `visual_box` against `viewport`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn compute_layout_warnings(
    store: &NodeStore,
    id: NodeId,
    layout_box: LayoutRect,
    visual_box: LayoutRect,
    edges: ResolvedBoxEdges,
    viewport: Viewport,
    clips_overflow: bool,
    is_scrollable: bool,
) -> LayoutWarningFlags {
    let mut flags = LayoutWarningFlags::NONE;
    let has_content = !store.children(id).is_empty()
        || store
            .try_row::<TextContent>(id)
            .is_some_and(|t| !t.text().is_empty());
    if has_content && (layout_box.width <= 0.0 || layout_box.height <= 0.0) {
        flags = flags.with(LayoutWarningFlags::ZERO_SIZE_COLLAPSE);
    }
    let client = edges.padding_box(layout_box);
    if clips_overflow
        && !is_scrollable
        && (edges.content_w > client.width + 0.5 || edges.content_h > client.height + 0.5)
    {
        flags = flags.with(LayoutWarningFlags::OVERFLOW_CLIP);
    }
    if viewport.width > 0.0
        && viewport.height > 0.0
        && visual_box.width > 0.0
        && visual_box.height > 0.0
        && (visual_box.x + visual_box.width <= 0.0
            || visual_box.y + visual_box.height <= 0.0
            || visual_box.x >= viewport.width
            || visual_box.y >= viewport.height)
    {
        flags = flags.with(LayoutWarningFlags::OFFSCREEN);
    }
    flags
}

/// Classification of the minimal work required to synchronize a scene or inspector frame.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ReprEnum)]
#[repr_enum(fallback = None)]
pub enum SceneDirtyKind {
    /// No visible scene changes occurred.
    #[default]
    None = 0,
    /// Only property-tree inputs (`opacity`, `transform`, `scroll`, or `z_index`) changed.
    CompositeOnly = 1,
    /// One or more nodes need local paint-chunk re-emission (no layout/tree changes).
    PaintOnly = 2,
    /// Tree topology, layout, viewport, or `display: none` changed.
    LayoutOrTree = 3,
}

impl SceneDirtyKind {
    /// Returns a human-readable label for inspector HUDs (`"Clean"`, `"CompositeOnly"`, etc.).
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Clean",
            Self::CompositeOnly => "CompositeOnly",
            Self::PaintOnly => "PaintOnly",
            Self::LayoutOrTree => "LayoutOrTree",
        }
    }
}

/// Stack-allocated per-node inspection snapshot (0 heap allocations).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InspectorNodeSnapshot {
    /// Inspected node identifier.
    pub node_id: NodeId,
    /// Resolved border box in surface coordinates.
    pub border_box: LayoutRect,
    /// Resolved margin, border, padding, and content dimensions.
    pub edges: ResolvedBoxEdges,
    /// `true` if the node establishes a real CSS stacking context.
    pub is_real_sc: bool,
    /// Effective stacking context `z-index`, if applicable.
    pub z_index: Option<ZOrder>,
    /// Bitmask of reasons the node establishes a stacking context.
    pub sc_reason: StackingReasonFlags,
    /// Diagnostic layout anomaly flags for this node.
    pub warnings: LayoutWarningFlags,
    /// Cumulative number of paint re-emissions recorded for this node.
    pub paint_count: u32,
    /// Cumulative number of layout-affecting commits recorded for this node.
    pub layout_count: u32,
    /// Cumulative number of recomposition/dirty commits recorded for this node.
    pub recompose_count: u32,
    /// Raw [`SceneDirtyKind`] discriminant of the node's most recent dirty commit.
    pub last_dirty_kind: u8,
}

impl InspectorNodeSnapshot {
    /// Returns the outer margin rectangle derived from [`Self::border_box`] and [`Self::edges`].
    #[inline]
    pub fn margin_box(&self) -> LayoutRect {
        self.edges.margin_box(self.border_box)
    }

    /// Returns the inner padding rectangle derived from [`Self::border_box`] and [`Self::edges`].
    #[inline]
    pub fn padding_box(&self) -> LayoutRect {
        self.edges.padding_box(self.border_box)
    }

    /// Returns the inner content rectangle derived from [`Self::border_box`] and [`Self::edges`].
    #[inline]
    pub fn content_box(&self) -> LayoutRect {
        self.edges.content_box(self.border_box)
    }

    /// Decodes [`Self::last_dirty_kind`] into a typed [`SceneDirtyKind`].
    #[inline]
    pub fn dirty_kind(&self) -> SceneDirtyKind {
        SceneDirtyKind::from_u8(self.last_dirty_kind)
    }
}

mod heat;
pub use heat::{InspectorHeatTracker, NODE_HEAT_FLASHING, NODE_HEAT_OCCUPIED, NodeHeat};

#[cfg(feature = "devtools")]
pub mod devtools_agent;
#[cfg(feature = "devtools")]
pub use devtools_agent::{
    DevToolsAgent, DevToolsContext, DevToolsEffects, DevToolsStore, NodeHeatInfo,
    compute_node_diagnostics,
};

#[cfg(test)]
mod tests;
