//! Sparse slot allocators, recyclers, and accessors for [`PropertyTrees`].

use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::MaskImage;
use nativeview_tables::transform::Transform2D;

use super::{
    ChunkIdx, ClipNode, ClipSlot, EffectNode, FilterSlot, PropertyTrees, ScrollPropIdx,
    ScrollPropertyNode, TransformNode, CLIP_PATH_NONE, FILTER_SLOT_NONE, MASK_SLOT_NONE,
    TF_HAS_TRANSFORM, TRANSFORM_SLOT_NONE,
};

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
        self.mask_slots.clear();
        self.free_mask_slots.clear();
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

    /// Stores or clears `clip_path` and `border_shape` (+ `border_width`) for `clip_node`.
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

    /// Replaces only the `clip_path` component of `clip_node`'s [`ClipSlot`].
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
    /// retained sparse slots immediately.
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
        Self::set_filter_slot(
            &mut self.filter_slots,
            &mut self.free_filter_slots,
            &mut self.effects[i],
            FilterSlot::default(),
        );
        Self::set_mask_slot(
            &mut self.mask_slots,
            &mut self.free_mask_slots,
            &mut self.effects[i],
            None,
        );
        self.transforms[i] = TransformNode::default();
        self.clips[i] = ClipNode::default();
        self.effects[i] = EffectNode::default();
    }

    /// The filter chains of `eff` (`None` when it has none).
    #[inline]
    pub fn filters(&self, eff: &EffectNode) -> Option<&FilterSlot> {
        (eff.filter_idx != FILTER_SLOT_NONE)
            .then(|| self.filter_slots.get(usize::from(eff.filter_idx)))
            .flatten()
    }

    /// Stores `next` as `eff`'s filter chains (releasing the slot when empty); returns whether
    /// they changed.
    pub fn set_filter_slot(
        slots: &mut Vec<FilterSlot>,
        free: &mut Vec<u16>,
        eff: &mut EffectNode,
        next: FilterSlot,
    ) -> bool {
        let idx = eff.filter_idx;
        let prev = (idx != FILTER_SLOT_NONE)
            .then(|| slots.get(usize::from(idx)).copied())
            .flatten()
            .unwrap_or_default();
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

    /// The `mask-image` of `eff` (`None` when unset).
    #[inline]
    pub fn mask_image(&self, eff: &EffectNode) -> Option<&MaskImage> {
        (eff.mask_idx != MASK_SLOT_NONE)
            .then(|| self.mask_slots.get(usize::from(eff.mask_idx)).and_then(Option::as_ref))
            .flatten()
    }

    /// Stores or clears `next` as `eff`'s `mask-image` slot; returns whether it changed.
    pub fn set_mask_slot(
        slots: &mut Vec<Option<MaskImage>>,
        free: &mut Vec<u16>,
        eff: &mut EffectNode,
        next: Option<MaskImage>,
    ) -> bool {
        let idx = eff.mask_idx;
        let unchanged = match (&next, idx != MASK_SLOT_NONE) {
            (None, false) => true,
            (Some(n), true) => slots.get(usize::from(idx)).and_then(Option::as_ref) == Some(n),
            _ => false,
        };
        if unchanged {
            return false;
        }
        match next {
            None => {
                if idx != MASK_SLOT_NONE {
                    if let Some(slot) = slots.get_mut(usize::from(idx)) {
                        *slot = None;
                        free.push(idx);
                    }
                    eff.mask_idx = MASK_SLOT_NONE;
                }
            }
            Some(mask) => {
                if idx != MASK_SLOT_NONE
                    && let Some(slot) = slots.get_mut(usize::from(idx))
                {
                    *slot = Some(mask);
                } else if let Some(reused) = free.pop()
                    && let Some(slot) = slots.get_mut(usize::from(reused))
                {
                    *slot = Some(mask);
                    eff.mask_idx = reused;
                } else if slots.len() < usize::from(MASK_SLOT_NONE) {
                    eff.mask_idx = slots.len() as u16;
                    slots.push(Some(mask));
                }
            }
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
