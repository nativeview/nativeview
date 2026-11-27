//! Flat, strictly `Copy` property trees (`TransformNode`, `ClipNode`, `EffectNode`) for
//! [`super::CompositorScene`].
//!
//! Every node struct is plain-old-data with zero heap fields (`[INV:no-noderow-heap-fields]`)
//! addressed via distinct `#[repr(transparent)]` typed handles (`[INV:typed-domain-handles]`).
//! 120 Hz scroll, opacity, and transform animations mutate these tables in O(1) with zero
//! chunk re-emission and zero allocations.

use nve_components::transform::Transform2D;
use nve_engine::LayoutRect;
use nve_store::NodeId as StoreNodeId;

/// Dense index into [`super::CompositorScene::chunks`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ChunkIdx(pub u32);

impl ChunkIdx {
    pub const NONE: Self = Self(u32::MAX);

    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == u32::MAX
    }

    #[inline]
    pub const fn is_some(self) -> bool {
        self.0 != u32::MAX
    }

    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Dense index into [`PropertyTrees::transforms`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TransformId(pub u32);

impl TransformId {
    pub const NONE: Self = Self(u32::MAX);

    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Dense index into [`PropertyTrees::clips`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ClipId(pub u32);

impl ClipId {
    pub const NONE: Self = Self(u32::MAX);

    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Dense index into [`PropertyTrees::effects`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct EffectId(pub u32);

impl EffectId {
    pub const NONE: Self = Self(u32::MAX);

    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

pub(crate) const TF_HAS_TRANSFORM: u8 = 1 << 0;
pub(crate) const TF_HAS_SCROLL: u8 = 1 << 1;
pub(crate) const TF_IS_STICKY: u8 = 1 << 2;

/// Transform, layout origin, scroll, and sticky-offset property node (strictly `Copy` POD).
#[derive(Debug, Clone, Copy)]
pub struct TransformNode {
    pub parent: TransformId,
    pub base_x: f32,
    pub base_y: f32,
    pub width: f32,
    pub height: f32,
    pub sticky_x: f32,
    pub sticky_y: f32,
    /// Visual scroll shift subtracted from descendants (accounts for `virtual_top_spacer`).
    pub scroll_shift_x: f32,
    pub scroll_shift_y: f32,
    /// Raw clamped scroll offset used to position overlay scrollbar thumbs.
    pub scroll_raw_x: f32,
    pub scroll_raw_y: f32,
    /// Content dimensions of a `Scroll` container (for overlay scrollbar thumbs).
    pub content_w: f32,
    pub content_h: f32,
    pub local_transform: Transform2D,
    pub flags: u8,
}

impl Default for TransformNode {
    fn default() -> Self {
        Self {
            parent: TransformId::NONE,
            base_x: 0.0,
            base_y: 0.0,
            width: 0.0,
            height: 0.0,
            sticky_x: 0.0,
            sticky_y: 0.0,
            scroll_shift_x: 0.0,
            scroll_shift_y: 0.0,
            scroll_raw_x: 0.0,
            scroll_raw_y: 0.0,
            content_w: 0.0,
            content_h: 0.0,
            local_transform: Transform2D::IDENTITY,
            flags: 0,
        }
    }
}

impl TransformNode {
    #[inline]
    pub const fn has_transform(&self) -> bool {
        (self.flags & TF_HAS_TRANSFORM) != 0
    }

    #[inline]
    pub const fn has_scroll(&self) -> bool {
        (self.flags & TF_HAS_SCROLL) != 0
    }

    #[inline]
    pub const fn is_sticky(&self) -> bool {
        (self.flags & TF_IS_STICKY) != 0
    }

    #[inline]
    pub const fn size_eq(&self, rect: LayoutRect) -> bool {
        self.width.to_bits() == rect.width.to_bits()
            && self.height.to_bits() == rect.height.to_bits()
    }

    #[inline]
    pub fn set_transform(&mut self, tf: Option<Transform2D>) {
        match tf {
            Some(t) if !t.is_identity() => {
                self.local_transform = t;
                self.flags |= TF_HAS_TRANSFORM;
            }
            _ => {
                self.local_transform = Transform2D::IDENTITY;
                self.flags &= !TF_HAS_TRANSFORM;
            }
        }
    }
}

/// Overflow clipping property node (strictly `Copy` POD).
#[derive(Debug, Clone, Copy)]
pub struct ClipNode {
    pub parent: ClipId,
    pub radius: f32,
    pub clips_children: bool,
}

impl Default for ClipNode {
    fn default() -> Self {
        Self {
            parent: ClipId::NONE,
            radius: 0.0,
            clips_children: false,
        }
    }
}

/// Opacity & CSS visibility property node (strictly `Copy` POD).
#[derive(Debug, Clone, Copy)]
pub struct EffectNode {
    pub parent: EffectId,
    pub opacity: f32,
    pub effective_hidden: bool,
}

impl Default for EffectNode {
    fn default() -> Self {
        Self {
            parent: EffectId::NONE,
            opacity: 1.0,
            effective_hidden: false,
        }
    }
}

/// SoA property-tree storage owned by [`super::CompositorScene`].
#[derive(Debug, Clone, Default)]
pub struct PropertyTrees {
    pub transforms: Vec<TransformNode>,
    pub clips: Vec<ClipNode>,
    pub effects: Vec<EffectNode>,
    /// Live nodes with `Position::Sticky`, refreshed in O(#sticky) when any scroll offset changes.
    pub sticky_chunks: Vec<(StoreNodeId, ChunkIdx)>,
    /// Monotonic counter bumped whenever any property node mutates.
    pub epoch: u64,
}

impl PropertyTrees {
    pub fn clear(&mut self) {
        self.transforms.clear();
        self.clips.clear();
        self.effects.clear();
        self.sticky_chunks.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// Allocates one parallel slot across transform, clip, and effect trees.
    #[inline]
    pub fn push_slot(
        &mut self,
        tf: TransformNode,
        clip: ClipNode,
        effect: EffectNode,
    ) -> (TransformId, ClipId, EffectId) {
        let tid = TransformId(self.transforms.len() as u32);
        let cid = ClipId(self.clips.len() as u32);
        let eid = EffectId(self.effects.len() as u32);
        self.transforms.push(tf);
        self.clips.push(clip);
        self.effects.push(effect);
        (tid, cid, eid)
    }

    #[inline]
    pub fn bump_epoch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }
}
