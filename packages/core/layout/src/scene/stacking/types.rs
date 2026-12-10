//! Strictly `Copy` POD types and typed handles for [`super::StackingPlan`].

use nativeview_abi::ColorRgba;
use nativeview_store::NodeId;

/// Dense index into [`super::StackingPlan::scopes`] (`NONE` when absent).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ScopeIdx(pub u32);

impl ScopeIdx {
    /// Sentinel indicating no stacking scope.
    pub const NONE: Self = Self(u32::MAX);

    /// Returns `true` if this index is [`Self::NONE`].
    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == u32::MAX
    }

    /// Returns `true` if this index points to a valid stacking scope.
    #[inline]
    pub const fn is_some(self) -> bool {
        self.0 != u32::MAX
    }

    /// Returns the raw `usize` slot index into [`super::StackingPlan::scopes`].
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// CSS stacking context z-order level (distinct from DOM tree order and array indices).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ZOrder(pub i32);

/// Count of [`StackingItem`] entries in a [`StackingScope`]'s contiguous CSR span.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ItemCount(pub u32);

impl ItemCount {
    /// Zero-item count (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` item count.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Returns the item count as `usize`.
    #[inline]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }

    /// Returns `true` if the span contains zero items.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Per-scope build-time sort flags packed into one byte.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ScopeSortFlags(u8);

impl ScopeSortFlags {
    const NEEDS_SORT: u8 = 1 << 0;
    const HAS_NEG: u8 = 1 << 1;

    #[inline]
    pub(crate) const fn needs_sort(self) -> bool {
        (self.0 & Self::NEEDS_SORT) != 0
    }

    #[inline]
    pub(crate) const fn has_neg(self) -> bool {
        (self.0 & Self::HAS_NEG) != 0
    }

    #[inline]
    pub(crate) fn mark_needs_sort(&mut self) {
        self.0 |= Self::NEEDS_SORT;
    }

    #[inline]
    pub(crate) fn mark_has_neg(&mut self) {
        self.0 |= Self::NEEDS_SORT | Self::HAS_NEG;
    }
}

/// Dense index into [`super::StackingPlan::clips`] (`NONE` when unclipped/unshifted viewport space).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ClipScrollIdx(pub u32);

impl ClipScrollIdx {
    /// Sentinel indicating unclipped, unshifted viewport space.
    pub const NONE: Self = Self(u32::MAX);

    /// Returns `true` if this index is [`Self::NONE`].
    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == u32::MAX
    }

    /// Returns `true` if this index references a [`ClipScrollNode`].
    #[inline]
    pub const fn is_some(self) -> bool {
        self.0 != u32::MAX
    }

    /// Returns the raw `usize` slot index into [`super::StackingPlan::clips`].
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Whether a [`StackingScope`] establishes a real CSS stacking context or an atomic in-flow /
/// positioned-auto pseudo-stacking context (whose positioned/SC descendants still hoist out).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    /// True CSS stacking context containing all descendant z-index layers atomically.
    RealStackingContext = 0,
    /// Atomic in-flow or positioned `z-index: auto` group whose positioned descendants hoist out.
    PseudoStackingContext = 1,
}

/// CSS 2.1 Appendix E stacking layer bucket (ordered back-to-front).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackingBucket {
    /// Step 2: real stacking context with `z_index < 0`.
    NegSc = 0,
    /// Step 3: non-atomic in-flow block background/border.
    InFlowBlock = 1,
    /// Step 5/7: atomic inline/flex/grid pseudo-SC, inline leaf, or split block foreground.
    InFlowInline = 2,
    /// Step 8: positioned `z-index: auto` pseudo-SC or real SC with `z_index == 0`.
    Step8 = 3,
    /// Step 9: real stacking context with `z_index > 0`.
    PosSc = 4,
}

/// Which local paint ops a [`StackingItem`] emits (splits non-atomic block Step 3 vs Step 7).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemPaintPhase {
    /// Emit all background, border, content, and foreground paint ops in one pass.
    Full = 0,
    /// Emit only CSS 2.1 Appendix E Step 3 background/border ops for a split block.
    BgOnly = 1,
    /// Emit only CSS 2.1 Appendix E Step 7 foreground/text ops for a split block.
    FgOnly = 2,
}

/// [`ClipScrollNode::flags`] bit: node clips child painting and hit-testing to its overflow box.
pub const CS_CLIPS: u8 = 1 << 0;
/// [`ClipScrollNode::flags`] bit: node applies a non-zero scroll translation to descendants.
pub const CS_HAS_SCROLL: u8 = 1 << 1;
/// [`ClipScrollNode::flags`] bit: node applies CSS `position: sticky` clamping offset.
pub const CS_IS_STICKY: u8 = 1 << 2;
/// [`ClipScrollNode::flags`] bit: node is rooted in an open top-layer overlay.
pub const CS_IS_TOP_LAYER: u8 = 1 << 3;
/// [`ClipScrollNode::flags`] bit: node applies a non-identity 2D CSS transform.
pub const CS_IS_TRANSFORM: u8 = 1 << 4;
/// [`ClipScrollNode::flags`] bit: node applies a CSS `clip-path` shape clip.
pub const CS_HAS_CLIP_PATH: u8 = 1 << 5;
/// [`ClipScrollNode::flags`] bit: overflow-clipping node also clips descendants to `Visual::border_shape`.
pub const CS_HAS_BORDER_SHAPE: u8 = 1 << 6;

/// One containing-block clip / scroll / sticky / top-layer / transform ancestor node (12 B POD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipScrollNode {
    /// Enclosing ancestor clip/scroll node (`ClipScrollIdx::NONE` for viewport root).
    pub parent: ClipScrollIdx,
    /// Scene node that owns this clip/scroll/transform state.
    pub owner: NodeId,
    /// 1-based depth from `ClipScrollIdx::NONE` (`parent.depth + 1`).
    pub depth: u16,
    /// Bitmask of `CS_*` capability flags.
    pub flags: u8,
}

impl ClipScrollNode {
    /// Returns `true` if [`CS_CLIPS`] is set.
    #[inline]
    pub const fn clips(self) -> bool {
        (self.flags & CS_CLIPS) != 0
    }

    /// Returns `true` if [`CS_HAS_SCROLL`] is set.
    #[inline]
    pub const fn has_scroll(self) -> bool {
        (self.flags & CS_HAS_SCROLL) != 0
    }

    /// Returns `true` if [`CS_IS_STICKY`] is set.
    #[inline]
    pub const fn is_sticky(self) -> bool {
        (self.flags & CS_IS_STICKY) != 0
    }

    /// Returns `true` if [`CS_IS_TOP_LAYER`] is set.
    #[inline]
    pub const fn is_top_layer(self) -> bool {
        (self.flags & CS_IS_TOP_LAYER) != 0
    }

    /// Returns `true` if [`CS_IS_TRANSFORM`] is set.
    #[inline]
    pub const fn is_transform(self) -> bool {
        (self.flags & CS_IS_TRANSFORM) != 0
    }

    /// Returns `true` if [`CS_HAS_CLIP_PATH`] is set.
    #[inline]
    pub const fn has_clip_path(self) -> bool {
        (self.flags & CS_HAS_CLIP_PATH) != 0
    }

    /// Returns `true` if [`CS_HAS_BORDER_SHAPE`] is set.
    #[inline]
    pub const fn has_border_shape(self) -> bool {
        (self.flags & CS_HAS_BORDER_SHAPE) != 0
    }
}

/// [`StackingScope::flags`] bit: scope is the root of an open top-layer overlay.
pub const SCOPE_IS_TOP_LAYER: u8 = 1 << 0;
/// [`StackingScope::flags`] bit: scope owner is a scroll container.
pub const SCOPE_HAS_SCROLL: u8 = 1 << 1;
/// [`StackingScope::flags`] bit: scope owner uses `position: sticky`.
pub const SCOPE_IS_STICKY: u8 = 1 << 2;
/// [`StackingScope::flags`] bit: scope is a modal top-layer overlay.
pub const SCOPE_IS_MODAL: u8 = 1 << 3;
/// [`StackingScope::flags`] bit: scope owner itself clips overflow (`overflow != visible` or `Scroll`).
pub const SCOPE_CLIPS: u8 = 1 << 4;
/// [`StackingScope::flags`] bit: at least one live descendant inside this scope's subtree clips overflow.
pub const SCOPE_HAS_CLIPPING_DESCENDANT: u8 = 1 << 5;
/// [`StackingScope::flags`] bit: scope clips and every descendant in its stacking subtree stays inside its clip.
pub const SCOPE_ALL_DESC_CLIPPED: u8 = 1 << 6;

/// One ordered entry inside a [`StackingScope`]'s item span (24 B Copy POD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackingItem {
    /// Scene node represented by this item.
    pub node_id: NodeId,
    /// Child [`StackingScope`] entered when painting/hitting this item (`ScopeIdx::NONE` if leaf).
    pub child_scope: ScopeIdx,
    /// Active containing-block clip/scroll ancestor for this item.
    pub clip_scroll: ClipScrollIdx,
    /// Effective CSS `z-index` used for sorting within its bucket.
    pub z_index: ZOrder,
    /// Document pre-order tie-breaker for stable CSS paint ordering.
    pub tree_order: u32,
    /// CSS 2.1 Appendix E stacking bucket.
    pub bucket: StackingBucket,
    /// Paint phase (`Full`, `BgOnly`, or `FgOnly`).
    pub paint_phase: ItemPaintPhase,
    /// `true` if this item is effectively `visibility: hidden` (skips self paint/hit).
    pub hidden: bool,
}

impl Default for StackingItem {
    fn default() -> Self {
        Self {
            node_id: NodeId::NULL,
            child_scope: ScopeIdx::NONE,
            clip_scroll: ClipScrollIdx::NONE,
            z_index: ZOrder(0),
            tree_order: 0,
            bucket: StackingBucket::InFlowBlock,
            paint_phase: ItemPaintPhase::Full,
            hidden: false,
        }
    }
}

/// One real stacking context or atomic pseudo-stacking context (32 B Copy POD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackingScope {
    /// Scene node that owns this stacking scope.
    pub node_id: NodeId,
    /// Enclosing parent stacking scope (`ScopeIdx::NONE` for document/top-layer roots).
    pub parent_scope: ScopeIdx,
    /// Clip/scroll ancestor applying to this scope's own background and contents.
    pub clip_scroll: ClipScrollIdx,
    /// Lowest common ancestor clip shared by all descendants in this scope.
    pub min_descendant_clip: ClipScrollIdx,
    /// Starting offset into [`super::StackingPlan::ordered_items`].
    pub items_start: u32,
    /// Number of [`StackingItem`] entries in this scope's CSR span.
    pub items_len: ItemCount,
    /// Relative offset inside `items_start..items_start + items_len` separating Step 2 (`NegSc`)
    /// from Steps 3..9.
    pub neg_end: u32,
    /// Real stacking context vs. atomic pseudo-stacking context.
    pub kind: ScopeKind,
    /// `true` if this scope owner is effectively `visibility: hidden`.
    pub hidden: bool,
    /// `true` if this scope owner carries a non-identity 2D transform.
    pub has_transform: bool,
    /// Bitmask of `SCOPE_*` flags.
    pub flags: u8,
}

impl StackingScope {
    /// Returns `true` if [`SCOPE_IS_TOP_LAYER`] is set.
    #[inline]
    pub const fn is_top_layer(self) -> bool {
        (self.flags & SCOPE_IS_TOP_LAYER) != 0
    }

    /// Returns `true` if [`SCOPE_HAS_SCROLL`] is set.
    #[inline]
    pub const fn has_scroll(self) -> bool {
        (self.flags & SCOPE_HAS_SCROLL) != 0
    }

    /// Returns `true` if [`SCOPE_IS_STICKY`] is set.
    #[inline]
    pub const fn is_sticky(self) -> bool {
        (self.flags & SCOPE_IS_STICKY) != 0
    }

    /// Returns `true` if [`SCOPE_IS_MODAL`] is set.
    #[inline]
    pub const fn is_modal(self) -> bool {
        (self.flags & SCOPE_IS_MODAL) != 0
    }

    /// Returns `true` if [`SCOPE_CLIPS`] is set (scope owner clips its children).
    #[inline]
    pub const fn clips(self) -> bool {
        (self.flags & SCOPE_CLIPS) != 0
    }

    /// Returns `true` if [`SCOPE_HAS_CLIPPING_DESCENDANT`] is set.
    #[inline]
    pub const fn has_clipping_descendant(self) -> bool {
        (self.flags & SCOPE_HAS_CLIPPING_DESCENDANT) != 0
    }

    /// Returns `true` if [`SCOPE_ALL_DESC_CLIPPED`] is set (no descendant escapes this scope's clip).
    #[inline]
    pub const fn all_descendants_clipped_by_self(self) -> bool {
        (self.flags & SCOPE_ALL_DESC_CLIPPED) != 0
    }
}

/// Root scope of one top-layer subtree painted and hit-tested above the document root: an open
/// [`nativeview_tables::Overlay`] or a node promoted at paint time (`OVERRIDE_TOP_LAYER_PROMOTE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopLayerScope {
    /// Root [`ScopeIdx`] of this top-layer subtree.
    pub scope: ScopeIdx,
    /// Top-layer root node ID.
    pub node_id: NodeId,
    /// `true` for a paint-time promoted node (not an `Overlay` root): it keeps its logical DOM
    /// position, so hits inside it bubble past it to its document ancestors.
    pub is_promoted: bool,
    /// `true` when this top-layer overlay is modal (blocks hits to layers behind it).
    pub is_modal: bool,
    /// Viewport scrim painted (and hit-blocking) behind this top layer, if any.
    pub backdrop: Option<ColorRgba>,
}

const _: () = assert!(std::mem::size_of::<ClipScrollNode>() <= 16);
const _: () = assert!(std::mem::size_of::<StackingItem>() <= 24);
const _: () = assert!(std::mem::size_of::<StackingScope>() <= 32);
