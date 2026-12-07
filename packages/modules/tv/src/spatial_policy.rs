//! Composable [`FocusTraversalPolicy`] decorator wiring [`SpatialFocusEngine`] into
//! `nativeview-layout`'s unified focus-traversal seam.

use nativeview_layout::{
    FocusMove, FocusTraversalCtx, FocusTraversalOutcome, FocusTraversalPolicy, FocusTraverseFlags,
    TabOrderPolicy,
};
use nativeview_store::{NodeId, NodeStore};

use crate::action::FocusDirection;
use crate::geometry::SpatialRect;
use crate::spatial_focus::{SpatialFocusEngine, SpatialFocusGroupId, SpatialFocusNode};

const EMPTY_OVERRIDE_SLOT: u32 = u32::MAX;

/// Optional per-node spatial focus overrides (group membership and explicit directional neighbors).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpatialFocusOverrides {
    /// Optional logical focus group for bounded LRU focus restoration.
    pub group: Option<SpatialFocusGroupId>,
    /// Explicit directional neighbors indexed by [`FocusDirection::slot`]; [`NodeId::NULL`] means
    /// geometric search.
    pub next: [NodeId; 4],
}

impl SpatialFocusOverrides {
    /// Creates an empty override set (no group, all directions geometric).
    #[inline]
    pub const fn new() -> Self {
        Self {
            group: None,
            next: [NodeId::NULL; 4],
        }
    }

    /// Assigns a logical focus group override.
    #[inline]
    pub const fn with_group(mut self, group: SpatialFocusGroupId) -> Self {
        self.group = Some(group);
        self
    }

    /// Assigns an explicit neighbor target for `direction`.
    #[inline]
    pub const fn with_next(mut self, direction: FocusDirection, target: NodeId) -> Self {
        self.next[direction.slot()] = target;
        self
    }

    /// Returns `true` when neither a group nor any directional neighbor override is set.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.group.is_none() && self.next.iter().all(|id| id.is_null())
    }
}

/// Composable decorator adding 2D geometric spatial navigation (`Up`/`Down`/`Left`/`Right`) on top
/// of an inner sequential [`FocusTraversalPolicy`] (default [`TabOrderPolicy`]).
///
/// Reuses [`SpatialFocusEngine`] for geometric scoring, bounded group LRU memory, explicit
/// directional neighbor overrides, and axis wrap-around while honoring the scene's active modal
/// scope (`trapped = topmost_modal.is_some()`). Zero heap allocations once warm.
pub struct SpatialFocusPolicy<Inner: FocusTraversalPolicy = TabOrderPolicy> {
    inner: Inner,
    engine: SpatialFocusEngine,
    overrides: Vec<(NodeId, SpatialFocusOverrides)>,
    override_slots: Vec<u32>,
}

impl Default for SpatialFocusPolicy<TabOrderPolicy> {
    fn default() -> Self {
        Self::new()
    }
}

impl SpatialFocusPolicy<TabOrderPolicy> {
    /// Creates a [`SpatialFocusPolicy`] wrapping the default [`TabOrderPolicy`].
    pub fn new() -> Self {
        Self::with_inner(TabOrderPolicy)
    }
}

impl<Inner: FocusTraversalPolicy> SpatialFocusPolicy<Inner> {
    /// Creates a [`SpatialFocusPolicy`] delegating sequential `Next`/`Prev` moves to `inner`.
    pub fn with_inner(inner: Inner) -> Self {
        Self {
            inner,
            engine: SpatialFocusEngine::new(),
            overrides: Vec::new(),
            override_slots: Vec::new(),
        }
    }

    /// Builder toggle enabling or disabling edge wrap-around.
    #[inline]
    pub fn with_wrap_axis(mut self, wrap: bool) -> Self {
        self.engine.set_wrap_axis(wrap);
        self
    }

    /// Enables or disables edge wrap-around on the inner [`SpatialFocusEngine`].
    #[inline]
    pub fn set_wrap_axis(&mut self, wrap: bool) {
        self.engine.set_wrap_axis(wrap);
    }

    /// Returns whether edge wrap-around is currently enabled.
    #[inline]
    pub fn wrap_axis(&self) -> bool {
        self.engine.wrap_axis()
    }

    /// Returns a shared reference to the underlying [`SpatialFocusEngine`].
    #[inline]
    pub fn engine(&self) -> &SpatialFocusEngine {
        &self.engine
    }

    /// Returns a mutable reference to the underlying [`SpatialFocusEngine`].
    #[inline]
    pub fn engine_mut(&mut self) -> &mut SpatialFocusEngine {
        &mut self.engine
    }

    /// Returns a shared reference to the wrapped sequential [`FocusTraversalPolicy`].
    #[inline]
    pub fn inner(&self) -> &Inner {
        &self.inner
    }

    /// Returns a mutable reference to the wrapped sequential [`FocusTraversalPolicy`].
    #[inline]
    pub fn inner_mut(&mut self) -> &mut Inner {
        &mut self.inner
    }

    /// Sets per-node spatial overrides for `id` (clears when `overrides.is_empty()`).
    pub fn set_override(&mut self, id: NodeId, overrides: SpatialFocusOverrides) {
        if id.is_null() {
            return;
        }
        if overrides.is_empty() {
            self.clear_override(id);
            return;
        }
        let idx = id.index();
        if let Some(slot) = self.slot_at(idx) {
            self.overrides[slot] = (id, overrides);
            return;
        }
        if idx >= self.override_slots.len() {
            self.override_slots.resize(idx + 1, EMPTY_OVERRIDE_SLOT);
        }
        let slot = u32::try_from(self.overrides.len()).expect("override table exceeds u32::MAX");
        self.override_slots[idx] = slot;
        self.overrides.push((id, overrides));
    }

    /// Assigns or clears the logical focus group of `id` for bounded group LRU memory.
    pub fn set_group(&mut self, id: NodeId, group: Option<SpatialFocusGroupId>) {
        let mut entry = self.override_of(id).copied().unwrap_or_default();
        entry.group = group;
        self.set_override(id, entry);
    }

    /// Sets an explicit directional neighbor override on `id` (`NodeId::NULL` restores geometric).
    pub fn set_next(&mut self, id: NodeId, direction: FocusDirection, target: NodeId) {
        let mut entry = self.override_of(id).copied().unwrap_or_default();
        entry.next[direction.slot()] = target;
        self.set_override(id, entry);
    }

    /// Removes any spatial overrides registered for `id`.
    pub fn clear_override(&mut self, id: NodeId) {
        let Some(pos) = self.override_pos(id) else {
            return;
        };
        self.overrides.swap_remove(pos);
        self.override_slots[id.index()] = EMPTY_OVERRIDE_SLOT;
        if let Some(&(moved_id, _)) = self.overrides.get(pos) {
            self.override_slots[moved_id.index()] =
                u32::try_from(pos).expect("override table exceeds u32::MAX");
        }
    }

    /// Returns the spatial focus overrides registered for `id`, if any.
    #[inline]
    pub fn override_of(&self, id: NodeId) -> Option<&SpatialFocusOverrides> {
        let pos = self.override_pos(id)?;
        Some(&self.overrides[pos].1)
    }

    #[inline]
    fn slot_at(&self, index: usize) -> Option<usize> {
        let slot = *self.override_slots.get(index)?;
        (slot != EMPTY_OVERRIDE_SLOT).then_some(slot as usize)
    }

    #[inline]
    fn override_pos(&self, id: NodeId) -> Option<usize> {
        let pos = self.slot_at(id.index())?;
        (self.overrides[pos].0 == id).then_some(pos)
    }
}

impl<Inner: FocusTraversalPolicy> FocusTraversalPolicy for SpatialFocusPolicy<Inner> {
    fn traverse(
        &mut self,
        ctx: &mut FocusTraversalCtx<'_>,
        current: Option<NodeId>,
        direction: FocusMove,
        flags: FocusTraverseFlags,
    ) -> FocusTraversalOutcome {
        let spatial_dir = match direction {
            FocusMove::Up => FocusDirection::Up,
            FocusMove::Down => FocusDirection::Down,
            FocusMove::Left => FocusDirection::Left,
            FocusMove::Right => FocusDirection::Right,
            FocusMove::Next | FocusMove::Prev | FocusMove::First | FocusMove::Last => {
                return self.inner.traverse(ctx, current, direction, flags);
            }
        };

        let trapped = ctx.topmost_modal().is_some();
        let (vw, vh) = ctx.viewport();
        self.engine.set_viewport(
            (vw.is_finite() && vh.is_finite() && vw > 0.0 && vh > 0.0)
                .then_some(SpatialRect::new(0.0, 0.0, vw, vh)),
        );
        self.engine.clear_nodes_keep_memory();

        let overrides = &self.overrides;
        let override_slots = &self.override_slots;
        let engine = &mut self.engine;

        ctx.visit_active_scope_focusables(|id, opt_rect| {
            let Some(r) = opt_rect else {
                return;
            };
            let rect = SpatialRect::new(r.x, r.y, r.width, r.height);
            if !rect.is_valid() {
                return;
            }
            let ov = override_slots
                .get(id.index())
                .copied()
                .filter(|&s| s != EMPTY_OVERRIDE_SLOT)
                .and_then(|s| overrides.get(s as usize))
                .filter(|&&(oid, _)| oid == id)
                .map(|&(_, o)| o);
            let mut node = SpatialFocusNode::new(id, rect);
            if let Some(o) = ov {
                node.group = o.group;
                node.next = o.next;
            }
            engine.register(node);
        });

        match current {
            Some(cur) if self.engine.node(cur).is_some() => {
                let _ = self.engine.set_focus(cur);
            }
            _ => {
                self.engine.clear_focus();
            }
        }

        let allow_wrap =
            self.engine.wrap_axis() && (trapped || !flags.contains(FocusTraverseFlags::NO_WRAP));
        let (target, wrapped) = self.engine.move_focus_with_wrap(spatial_dir, allow_wrap);

        FocusTraversalOutcome {
            target,
            trapped,
            scrolled: false,
            wrapped,
        }
    }

    fn on_scene_commit(&mut self, store: &NodeStore) {
        self.engine.prune_disconnected(|id| store.is_connected(id));
        let mut i = 0;
        while i < self.overrides.len() {
            let id = self.overrides[i].0;
            if !store.is_connected(id) {
                self.overrides.swap_remove(i);
                self.override_slots[id.index()] = EMPTY_OVERRIDE_SLOT;
                if let Some(&(moved_id, _)) = self.overrides.get(i) {
                    self.override_slots[moved_id.index()] =
                        u32::try_from(i).expect("override table exceeds u32::MAX");
                }
            } else {
                i += 1;
            }
        }
        self.inner.on_scene_commit(store);
    }
}
