//! Flat, strictly `Copy` property trees (`TransformNode`, `ClipNode`, `EffectNode`, and sparse
//! `ScrollPropertyNode`) for [`super::CompositorScene`].
//!
//! Every node struct is plain-old-data with zero heap fields (`[INV:no-noderow-heap-fields]`)
//! addressed via distinct `#[repr(transparent)]` typed handles (`[INV:typed-domain-handles]`).
//! `TransformNode`, `ClipNode`, and `EffectNode` are indexed 1:1 by [`ChunkIdx`]; cold scroll
//! fields live in a sparse `scrolls` table addressed by [`ScrollPropIdx`] so hot `TransformNode`
//! fits within a single 64-byte cache line.

use nativeview_engine::LayoutRect;
use nativeview_store::NodeId;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::CornerCurve;
use nativeview_tables::transform::Transform2D;

/// Dense index into [`super::CompositorScene::chunks`] and the parallel 1:1 property arrays
/// (`transforms`, `clips`, `effects`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ChunkIdx(pub u32);

impl ChunkIdx {
    /// Sentinel value representing "no chunk".
    pub const NONE: Self = Self(u32::MAX);

    /// Returns `true` if this index is [`Self::NONE`].
    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == u32::MAX
    }

    /// Returns `true` if this index refers to a valid chunk slot.
    #[inline]
    pub const fn is_some(self) -> bool {
        self.0 != u32::MAX
    }

    /// Returns the raw zero-based slice index.
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Sparse index into [`PropertyTrees::scrolls`] (`NONE` for non-`Scroll` chunks).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ScrollPropIdx(pub u32);

impl ScrollPropIdx {
    /// Sentinel value representing "no scroll property node".
    pub const NONE: Self = Self(u32::MAX);

    /// Returns `true` if this index is [`Self::NONE`].
    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == u32::MAX
    }

    /// Returns `true` if this index refers to a valid scroll node slot.
    #[inline]
    pub const fn is_some(self) -> bool {
        self.0 != u32::MAX
    }

    /// Returns the raw zero-based slice index into [`PropertyTrees::scrolls`].
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

pub(crate) const TF_HAS_TRANSFORM: u8 = 1 << 0;
pub(crate) const TF_IS_STICKY: u8 = 1 << 1;
pub(crate) const TF_IS_TOP_LAYER: u8 = 1 << 2;
pub(crate) const TF_SHOW_SCROLLBARS: u8 = 1 << 3;

/// Sentinel [`TransformNode::transform_idx`] value indicating identity (no sparse transform slot).
pub const TRANSFORM_SLOT_NONE: u16 = u16::MAX;

/// Hot transform, layout origin, and sticky-offset property node (strictly `Copy` POD, <= 32 B).
#[derive(Debug, Clone, Copy)]
pub struct TransformNode {
    /// Unscrolled layout X origin in world coordinates.
    pub base_x: f32,
    /// Unscrolled layout Y origin in world coordinates.
    pub base_y: f32,
    /// Border-box width in logical pixels.
    pub width: f32,
    /// Border-box height in logical pixels.
    pub height: f32,
    /// Dynamic sticky-positioning X offset applied during replay.
    pub sticky_x: f32,
    /// Dynamic sticky-positioning Y offset applied during replay.
    pub sticky_y: f32,
    /// Optional sparse index into [`PropertyTrees::scrolls`] (`ScrollPropIdx::NONE` if non-scroll).
    pub scroll_idx: ScrollPropIdx,
    /// Sparse index into [`PropertyTrees::transform_slots`] ([`TRANSFORM_SLOT_NONE`] when identity).
    pub transform_idx: u16,
    /// Packed `TF_*` property bitflags.
    pub flags: u8,
}

impl Default for TransformNode {
    fn default() -> Self {
        Self {
            base_x: 0.0,
            base_y: 0.0,
            width: 0.0,
            height: 0.0,
            sticky_x: 0.0,
            sticky_y: 0.0,
            scroll_idx: ScrollPropIdx::NONE,
            transform_idx: TRANSFORM_SLOT_NONE,
            flags: 0,
        }
    }
}

impl TransformNode {
    /// Returns `true` if a non-identity 2D/3D transform is active on this node.
    #[inline]
    pub const fn has_transform(&self) -> bool {
        (self.flags & TF_HAS_TRANSFORM) != 0
    }

    /// Returns `true` if this node owns a sparse [`ScrollPropertyNode`].
    #[inline]
    pub const fn has_scroll(&self) -> bool {
        self.scroll_idx.is_some()
    }

    /// Returns `true` if this node uses CSS `position: sticky`.
    #[inline]
    pub const fn is_sticky(&self) -> bool {
        (self.flags & TF_IS_STICKY) != 0
    }

    /// Returns `true` if this node is a top-layer `Overlay` root.
    #[inline]
    pub const fn is_top_layer(&self) -> bool {
        (self.flags & TF_IS_TOP_LAYER) != 0
    }

    /// Returns `true` if this node's `(width, height)` bit patterns match `rect`.
    #[inline]
    pub const fn size_eq(&self, rect: LayoutRect) -> bool {
        self.width.to_bits() == rect.width.to_bits()
            && self.height.to_bits() == rect.height.to_bits()
    }
}

/// Cold scroll geometry & offset state stored sparsely only for `Scroll` containers.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScrollPropertyNode {
    /// Compositor horizontal scroll shift subtracted from descendants (includes overscroll).
    pub scroll_shift_x: f32,
    /// Compositor vertical scroll shift subtracted from descendants (includes virtual spacer + overscroll).
    pub scroll_shift_y: f32,
    /// Raw clamped horizontal scroll offset used to position overlay scrollbar thumbs.
    pub scroll_raw_x: f32,
    /// Raw clamped vertical scroll offset used to position overlay scrollbar thumbs.
    pub scroll_raw_y: f32,
    /// Cached horizontal content extent of the `Scroll` container.
    pub content_w: f32,
    /// Cached vertical content extent of the `Scroll` container.
    pub content_h: f32,
    /// Active horizontal rubber-band overscroll stretch.
    pub overscroll_x: f32,
    /// Active vertical rubber-band overscroll stretch.
    pub overscroll_y: f32,
    /// Scroll container fading-edge length in logical pixels (`0.0` = disabled).
    pub fading_edge_length: f32,
    /// Permitted scroll axes bitmask (`bit 0 = horizontal`, `bit 1 = vertical`).
    pub allow_axes: u8,
}

/// Sentinel [`ClipNode::clip_path_idx`] value indicating no sparse [`ClipSlot`] is attached.
pub const CLIP_PATH_NONE: u16 = u16::MAX;

/// Sparse clip-shape payload stored in [`PropertyTrees::clip_slots`] without growing [`ClipNode`]
/// past 8 bytes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClipSlot {
    /// Optional CSS `clip-path` basic shape.
    pub clip_path: BoxShape,
    /// Optional unified `Visual::border_shape` box shape.
    pub border_shape: BoxShape,
    /// Effective border width in logical pixels (insets overflow clip to inner border edge).
    pub border_width: f32,
}

impl ClipSlot {
    /// Returns `true` when neither `clip_path` nor `border_shape` is active.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.clip_path.is_none() && self.border_shape.is_none()
    }
}

/// Overflow clipping & sparse clip-slot property node (strictly `Copy` POD, <= 8 B, 1:1 with [`ChunkIdx`]).
#[derive(Debug, Clone, Copy)]
pub struct ClipNode {
    /// Corner radius of the clip rectangle in logical pixels.
    pub radius: f32,
    /// Sparse index into [`PropertyTrees::clip_slots`] (`CLIP_PATH_NONE` when unset).
    pub clip_path_idx: u16,
    /// Corner curve geometry (`Circular` arc vs `Continuous` G2 squircle).
    pub corner_curve: CornerCurve,
    /// `true` when descendant painting is clipped to this node's border/padding box.
    pub clips_children: bool,
}

impl Default for ClipNode {
    fn default() -> Self {
        Self {
            radius: 0.0,
            clip_path_idx: CLIP_PATH_NONE,
            corner_curve: CornerCurve::Circular,
            clips_children: false,
        }
    }
}

impl ClipNode {
    /// Returns `true` when this node references a sparse [`ClipSlot`] (`clip-path` and/or `border-shape`).
    #[inline]
    pub const fn has_clip_slot(&self) -> bool {
        self.clip_path_idx != CLIP_PATH_NONE
    }

    /// Alias for [`Self::has_clip_slot`].
    #[inline]
    pub const fn has_clip_path(&self) -> bool {
        self.has_clip_slot()
    }
}

/// Sentinel [`EffectNode::filter_idx`] value: the node has no filter or backdrop filter.
pub const FILTER_SLOT_NONE: u16 = u16::MAX;

/// Lowered `filter` and `backdrop-filter` chains of one node, stored sparsely in
/// [`PropertyTrees::filter_slots`] (most nodes have none).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FilterSlot {
    /// `filter`: applied to the node and its subtree.
    pub content: FilterStages,
    /// `backdrop-filter`: applied to what is painted behind the node, inside its border box.
    pub backdrop: FilterStages,
}

impl FilterSlot {
    /// Whether both chains are no-ops.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.content.is_empty() && self.backdrop.is_empty()
    }

    /// Whole pixels the content filter can move paint outside the node's bounds.
    #[inline]
    pub fn outset_px(&self) -> u16 {
        self.content.paint_outset().ceil().clamp(0.0, f32::from(u16::MAX)) as u16
    }
}

/// Opacity, outline visual-bounds expansion & CSS visibility property node (strictly `Copy` POD, 1:1 with [`ChunkIdx`]).
#[derive(Debug, Clone, Copy)]
pub struct EffectNode {
    /// Group opacity multiplier in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Outward visual/damage bounds inflation in logical pixels caused by `Visual::outline_*`
    /// (`ceil(max(0, outline_offset + outline_width))`) plus the content filter's spill
    /// ([`FilterSlot::outset_px`]); 0 without either.
    pub paint_outset_px: u16,
    /// Effective resolved `visibility: hidden` state after inheritance.
    pub effective_hidden: bool,
    /// Sparse index into [`PropertyTrees::filter_slots`] ([`FILTER_SLOT_NONE`] when unset).
    pub filter_idx: u16,
}

impl Default for EffectNode {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            paint_outset_px: 0,
            effective_hidden: false,
            filter_idx: FILTER_SLOT_NONE,
        }
    }
}

/// Computes the outline part of `EffectNode::paint_outset_px` from a resolved [`nativeview_engine::snapshots::VisualSnapshot`].
#[inline]
pub fn outline_outset_px_of(style: &nativeview_engine::snapshots::VisualSnapshot) -> u16 {
    if style.outline_color.a == 0
        || style.outline_style == nativeview_tables::tables::BorderStyle::None
    {
        return 0;
    }
    let ext = nativeview_tables::tables::outline_outset_extent(style.outline_width, style.outline_offset);
    if ext > 0.0 {
        ext.ceil().min(f32::from(u16::MAX)) as u16
    } else {
        0
    }
}

/// Computes the outward paint-outset contribution of a decoupled focus ring on `id`.
#[inline]
pub fn ring_outset_px_of<L: nativeview_layout::StoreLayoutEngine>(
    store: &nativeview_store::NodeStore,
    layout_scene: &nativeview_layout::LaidOutScene<L>,
    id: NodeId,
) -> u16 {
    let Some(bb) = layout_scene.style_cascade().effective_box_borders(store, id) else {
        return 0;
    };
    if !bb.has_ring() || bb.ring_inset || bb.ring_width <= 0.0 {
        return 0;
    }
    let ext = nativeview_tables::tables::ring_outset_extent(
        bb.ring_width,
        bb.ring_offset_width,
        bb.ring_inset,
    );
    if ext > 0.0 {
        ext.ceil().min(f32::from(u16::MAX)) as u16
    } else {
        0
    }
}

const _: () = assert!(std::mem::size_of::<TransformNode>() <= 32);
const _: () = assert!(std::mem::size_of::<ScrollPropertyNode>() <= 40);
const _: () = assert!(std::mem::size_of::<ClipNode>() <= 8);
const _: () = assert!(std::mem::size_of::<EffectNode>() <= 12);

/// SoA property-tree storage owned by [`super::CompositorScene`].
#[derive(Debug, Clone, Default)]
pub struct PropertyTrees {
    /// Parallel transform/geometry nodes indexed 1:1 by [`ChunkIdx`].
    pub transforms: Vec<TransformNode>,
    /// Parallel overflow-clip nodes indexed 1:1 by [`ChunkIdx`].
    pub clips: Vec<ClipNode>,
    /// Parallel opacity/outline/visibility nodes indexed 1:1 by [`ChunkIdx`].
    pub effects: Vec<EffectNode>,
    /// Sparse scroll state referenced by `TransformNode::scroll_idx`.
    pub scrolls: Vec<ScrollPropertyNode>,
    /// Sparse non-identity 2D/3D transforms referenced by `TransformNode::transform_idx`.
    pub transform_slots: Vec<Transform2D>,
    /// Recycled `transform_slots` indices freed when a node returns to identity or resets.
    pub free_transform_slots: Vec<u16>,
    /// Sparse `clip-path` / `border-shape` slots referenced by `ClipNode::clip_path_idx`.
    pub clip_slots: Vec<ClipSlot>,
    /// Recycled `clip_slots` indices freed when both shapes clear or a chunk resets.
    pub free_clip_slots: Vec<u16>,
    /// Sparse lowered filter chains referenced by `EffectNode::filter_idx`.
    pub filter_slots: Vec<FilterSlot>,
    /// Recycled `filter_slots` indices.
    pub free_filter_slots: Vec<u16>,
    /// Live nodes with `Position::Sticky`, refreshed in O(#sticky) when any scroll offset changes.
    pub sticky_chunks: Vec<(NodeId, ChunkIdx)>,
    /// Live open top-layer `Overlay` chunk roots in document paint order (replayed after root).
    pub top_layer_chunks: Vec<ChunkIdx>,
}

impl PropertyTrees {
    /// Clears all property vectors while retaining allocated capacities.
    pub fn clear(&mut self) {
        self.transforms.clear();
        self.clips.clear();
        self.effects.clear();
        self.scrolls.clear();
        self.transform_slots.clear();
        self.free_transform_slots.clear();
        self.clip_slots.clear();
        self.free_clip_slots.clear();
        self.filter_slots.clear();
        self.free_filter_slots.clear();
        self.sticky_chunks.clear();
        self.top_layer_chunks.clear();
    }

    /// Returns the sparse non-identity [`Transform2D`] of `tf`, or `None` when identity.
    #[inline]
    pub fn local_transform(&self, tf: &TransformNode) -> Option<Transform2D> {
        if tf.transform_idx == TRANSFORM_SLOT_NONE {
            None
        } else {
            self.transform_slots.get(usize::from(tf.transform_idx)).copied()
        }
    }

    /// Returns the sparse [`Transform2D`] of `tf`, or [`Transform2D::IDENTITY`] when unset.
    #[inline]
    pub fn local_transform_or_identity(&self, tf: &TransformNode) -> Transform2D {
        self.local_transform(tf).unwrap_or(Transform2D::IDENTITY)
    }

    /// Stores or clears `next` in `transform_slots` and updates `tf.transform_idx` + `TF_HAS_TRANSFORM`.
    #[inline]
    pub fn set_transform_slot(
        slots: &mut Vec<Transform2D>,
        free: &mut Vec<u16>,
        tf: &mut TransformNode,
        next: Option<Transform2D>,
    ) {
        let active = next.filter(|t| !t.is_identity());
        let idx = tf.transform_idx;
        match active {
            None => {
                if idx != TRANSFORM_SLOT_NONE {
                    if let Some(slot) = slots.get_mut(usize::from(idx)) {
                        *slot = Transform2D::IDENTITY;
                        free.push(idx);
                    }
                    tf.transform_idx = TRANSFORM_SLOT_NONE;
                }
                tf.flags &= !TF_HAS_TRANSFORM;
            }
            Some(val) => {
                if idx != TRANSFORM_SLOT_NONE
                    && let Some(slot) = slots.get_mut(usize::from(idx))
                {
                    *slot = val;
                } else if let Some(reused) = free.pop()
                    && let Some(slot) = slots.get_mut(usize::from(reused))
                {
                    *slot = val;
                    tf.transform_idx = reused;
                } else if slots.len() < usize::from(TRANSFORM_SLOT_NONE) {
                    tf.transform_idx = slots.len() as u16;
                    slots.push(val);
                }
                tf.flags |= TF_HAS_TRANSFORM;
            }
        }
    }

    /// Looks up the sparse [`BoxShape`] for `idx`, returning `None` when unset or out of range.
    #[inline]
    pub fn clip_path(&self, idx: u16) -> Option<&BoxShape> {
        if idx == CLIP_PATH_NONE {
            None
        } else {
            self.clip_slots
                .get(idx as usize)
                .map(|s| &s.clip_path)
                .filter(|s| !s.is_none())
        }
    }

    /// Looks up the sparse `border_shape` and `border_width` for `idx`, returning `None` when unset.
    #[inline]
    pub fn border_shape(&self, idx: u16) -> Option<(&BoxShape, f32)> {
        if idx == CLIP_PATH_NONE {
            None
        } else {
            self.clip_slots
                .get(idx as usize)
                .filter(|s| !s.border_shape.is_none())
                .map(|s| (&s.border_shape, s.border_width))
        }
    }

    /// Returns `(has_clip_path, has_border_shape)` for sparse slot `idx` without borrowing all of `Self`.
    #[inline]
    pub fn slot_flags(clip_slots: &[ClipSlot], idx: u16) -> (bool, bool) {
        if idx == CLIP_PATH_NONE {
            return (false, false);
        }
        clip_slots
            .get(idx as usize)
            .map_or((false, false), |s| (!s.clip_path.is_none(), !s.border_shape.is_none()))
    }

    /// Stores or clears `clip_path` and `border_shape` (+ `border_width`) for `clip_node`,
    /// updating in-place when a slot is already assigned and recycling freed slots immediately so
    /// polygon/path `Arc`s drop without leaking.
    #[inline]
    pub fn set_clip_slot(
        clip_slots: &mut Vec<ClipSlot>,
        free_clip_slots: &mut Vec<u16>,
        clip_node: &mut ClipNode,
        clip_path: Option<BoxShape>,
        border_shape: Option<BoxShape>,
        border_width: f32,
    ) {
        let cp = clip_path.filter(|s| !s.is_none()).unwrap_or(BoxShape::None);
        let bs = border_shape.filter(|s| !s.is_none()).unwrap_or(BoxShape::None);
        let bw = if border_width.is_finite() && border_width > 0.0 {
            border_width
        } else {
            0.0
        };
        if cp.is_none() && bs.is_none() {
            let old = clip_node.clip_path_idx;
            if old != CLIP_PATH_NONE {
                if let Some(slot) = clip_slots.get_mut(old as usize) {
                    *slot = ClipSlot::default();
                    free_clip_slots.push(old);
                }
                clip_node.clip_path_idx = CLIP_PATH_NONE;
            }
            return;
        }
        let next = ClipSlot {
            clip_path: cp,
            border_shape: bs,
            border_width: bw,
        };
        if clip_node.clip_path_idx != CLIP_PATH_NONE
            && let Some(slot) = clip_slots.get_mut(clip_node.clip_path_idx as usize)
        {
            *slot = next;
        } else if let Some(reused) = free_clip_slots.pop()
            && let Some(slot) = clip_slots.get_mut(reused as usize)
        {
            *slot = next;
            clip_node.clip_path_idx = reused;
        } else if clip_slots.len() < usize::from(CLIP_PATH_NONE) {
            clip_node.clip_path_idx = clip_slots.len() as u16;
            clip_slots.push(next);
        }
    }

    /// Replaces only the `clip_path` component of `clip_node`'s [`ClipSlot`], preserving any
    /// existing `border_shape` and `border_width`.
    #[inline]
    pub fn update_clip_path(
        clip_slots: &mut Vec<ClipSlot>,
        free_clip_slots: &mut Vec<u16>,
        clip_node: &mut ClipNode,
        clip_path: Option<BoxShape>,
    ) {
        let (border_shape, border_width) = if clip_node.clip_path_idx != CLIP_PATH_NONE
            && let Some(slot) = clip_slots.get(clip_node.clip_path_idx as usize)
        {
            (
                (!slot.border_shape.is_none()).then(|| slot.border_shape.clone()),
                slot.border_width,
            )
        } else {
            (None, 0.0)
        };
        Self::set_clip_slot(
            clip_slots,
            free_clip_slots,
            clip_node,
            clip_path,
            border_shape,
            border_width,
        );
    }

    /// Appends one parallel slot across transform, clip, and effect trees (1:1 with `ChunkIdx`).
    #[inline]
    pub fn push_slot(&mut self, tf: TransformNode, clip: ClipNode, effect: EffectNode) {
        self.transforms.push(tf);
        self.clips.push(clip);
        self.effects.push(effect);
    }

    /// Resets the transform, clip, and effect slots at `cidx` back to defaults, releasing any
    /// retained `clip_slots` entry immediately.
    #[inline]
    pub fn reset_slot(&mut self, cidx: ChunkIdx) {
        let i = cidx.index();
        let old_tf = self.transforms[i].transform_idx;
        if old_tf != TRANSFORM_SLOT_NONE
            && let Some(slot) = self.transform_slots.get_mut(usize::from(old_tf))
        {
            *slot = Transform2D::IDENTITY;
            self.free_transform_slots.push(old_tf);
        }
        let old_clip = self.clips[i].clip_path_idx;
        if old_clip != CLIP_PATH_NONE
            && let Some(slot) = self.clip_slots.get_mut(old_clip as usize)
        {
            *slot = ClipSlot::default();
            self.free_clip_slots.push(old_clip);
        }
        Self::set_filter_slot(&mut self.filter_slots, &mut self.free_filter_slots, &mut self.effects[i], FilterSlot::default());
        self.transforms[i] = TransformNode::default();
        self.clips[i] = ClipNode::default();
        self.effects[i] = EffectNode::default();
    }

    /// The filter chains of `eff` (`None` when it has none).
    #[inline]
    pub fn filters(&self, eff: &EffectNode) -> Option<&FilterSlot> {
        (eff.filter_idx != FILTER_SLOT_NONE).then(|| self.filter_slots.get(usize::from(eff.filter_idx))).flatten()
    }

    /// Stores `next` as `eff`'s filter chains (releasing the slot when empty); returns whether
    /// they changed.
    pub fn set_filter_slot(slots: &mut Vec<FilterSlot>, free: &mut Vec<u16>, eff: &mut EffectNode, next: FilterSlot) -> bool {
        let idx = eff.filter_idx;
        let prev = (idx != FILTER_SLOT_NONE).then(|| slots.get(usize::from(idx)).copied()).flatten().unwrap_or_default();
        if prev == next {
            return false;
        }
        if next.is_empty() {
            if idx != FILTER_SLOT_NONE {
                slots[usize::from(idx)] = FilterSlot::default();
                free.push(idx);
                eff.filter_idx = FILTER_SLOT_NONE;
            }
        } else if idx != FILTER_SLOT_NONE {
            slots[usize::from(idx)] = next;
        } else if let Some(reused) = free.pop() {
            slots[usize::from(reused)] = next;
            eff.filter_idx = reused;
        } else if slots.len() < usize::from(FILTER_SLOT_NONE) {
            eff.filter_idx = slots.len() as u16;
            slots.push(next);
        }
        true
    }

    /// Appends a [`ScrollPropertyNode`] and returns its sparse [`ScrollPropIdx`].
    #[inline]
    pub fn push_scroll(&mut self, scroll: ScrollPropertyNode) -> ScrollPropIdx {
        let idx = ScrollPropIdx(self.scrolls.len() as u32);
        self.scrolls.push(scroll);
        idx
    }
}
