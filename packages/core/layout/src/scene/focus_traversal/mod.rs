//! Pluggable, zero-allocation focus traversal policy seam on [`LaidOutScene`].
//!
//! [`TabOrderPolicy`] is the default zero-sized policy implementing HTML sequential focus
//! navigation (global positive `tab_index` across the active scope before natural document order,
//! CSS-inherited `visibility: hidden` with `visibility: visible` descendant restoration, pruned
//! `display: none` / closed-overlay / disabled subtrees, and unconditional modal focus trapping).
//! Capability modules such as `nativeview-tv` wrap it via [`FocusTraversalPolicy`] decorators to
//! add 2D spatial D-Pad / remote navigation without duplicating tab-order or modal logic.

mod tab_order;

use std::ops::{BitAnd, BitOr, BitOrAssign};

use nativeview_abi::{
    FocusMove, NV_FOCUS_TRAVERSE_MASK, NV_FOCUS_TRAVERSE_NONE, NV_FOCUS_TRAVERSE_NO_WRAP,
    NV_FOCUS_TRAVERSE_OUT_SCROLLED, NV_FOCUS_TRAVERSE_OUT_TRAPPED, NV_FOCUS_TRAVERSE_OUT_WRAPPED,
    NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW,
};
use nativeview_engine::{
    LayoutRect, Viewport, is_focusable_node, is_focusable_self, is_subtree_closed_overlay,
    is_tabbable_self,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_engine::semantics::{
    SemanticStyleOracle, resolve_effective_disabled, resolve_effective_visibility_hidden,
};
use nativeview_tables::tables::{Overlay, OverlayFlags, Visibility};
use nativeview_tables::transform::Transform2D;

use crate::StoreLayoutEngine;

use super::overlay::resolved::ResolvedOverlay;
use super::overlay::scene::OverlayState;
use super::style_cascade::{ResponsivePatches, StyleCascade};
use super::LaidOutScene;

pub use tab_order::TabOrderPolicy;

/// Input flags controlling [`LaidOutScene::traverse_focus`] and [`FocusTraversalPolicy::traverse`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct FocusTraverseFlags(u32);

impl FocusTraverseFlags {
    /// Default traversal behavior (wrap at ends, do not auto-scroll).
    pub const NONE: Self = Self(NV_FOCUS_TRAVERSE_NONE);
    /// Do not wrap at the start/end boundary outside modals (for embedded native surfaces).
    /// Ignored while a modal is active so modals always trap focus.
    pub const NO_WRAP: Self = Self(NV_FOCUS_TRAVERSE_NO_WRAP);
    /// Scroll the resolved focus target into view via
    /// [`LaidOutScene::scroll_into_view_box_with_transform`].
    pub const SCROLL_INTO_VIEW: Self = Self(NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW);
    /// Bitmask of all valid input flags.
    pub const ALL: Self = Self(NV_FOCUS_TRAVERSE_MASK);

    /// Validates a raw C ABI bitmask, rejecting unknown bits.
    #[inline]
    pub const fn from_bits(raw: u32) -> Option<Self> {
        if (raw & !NV_FOCUS_TRAVERSE_MASK) != 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    /// Returns the raw `u32` bitmask.
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns `true` when no flags are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when every flag in `other` is set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the bitwise union (`self | other`).
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns `self` with all flags in `other` cleared.
    #[inline]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

impl BitOr for FocusTraverseFlags {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for FocusTraverseFlags {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for FocusTraverseFlags {
    type Output = Self;

    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

/// Output flags bitset corresponding to `NV_FOCUS_TRAVERSE_OUT_*`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct FocusTraverseOutFlags(u32);

impl FocusTraverseOutFlags {
    /// No special traversal outcome flags set.
    pub const NONE: Self = Self(0);
    /// Focus remained trapped inside an active modal overlay.
    pub const TRAPPED: Self = Self(NV_FOCUS_TRAVERSE_OUT_TRAPPED);
    /// One or more ancestor scroll containers moved to reveal the new focus target.
    pub const SCROLLED: Self = Self(NV_FOCUS_TRAVERSE_OUT_SCROLLED);
    /// Traversal wrapped across the start/end focus boundary.
    pub const WRAPPED: Self = Self(NV_FOCUS_TRAVERSE_OUT_WRAPPED);

    /// Returns the raw `u32` bitmask.
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns `true` when every flag in `other` is set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Packs a [`FocusTraversalOutcome`] into its C ABI bitmask flags.
    #[inline]
    pub const fn from_outcome(outcome: FocusTraversalOutcome) -> Self {
        let mut bits = 0u32;
        if outcome.trapped {
            bits |= NV_FOCUS_TRAVERSE_OUT_TRAPPED;
        }
        if outcome.scrolled {
            bits |= NV_FOCUS_TRAVERSE_OUT_SCROLLED;
        }
        if outcome.wrapped {
            bits |= NV_FOCUS_TRAVERSE_OUT_WRAPPED;
        }
        Self(bits)
    }
}

/// Result of one [`FocusTraversalPolicy::traverse`] / [`LaidOutScene::traverse_focus`] call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct FocusTraversalOutcome {
    /// Newly resolved focus target node, if any.
    pub target: Option<NodeId>,
    /// `true` when an active modal owns focus even if `target` is `None`.
    pub trapped: bool,
    /// `true` when one or more ancestor scroll containers moved to reveal `target`.
    pub scrolled: bool,
    /// `true` when traversal wrapped across the start/end boundary.
    pub wrapped: bool,
}

impl FocusTraversalOutcome {
    /// Converts this outcome into its [`FocusTraverseOutFlags`] bitmask.
    #[inline]
    pub const fn out_flags(self) -> FocusTraverseOutFlags {
        FocusTraverseOutFlags::from_outcome(self)
    }
}

/// Reusable scratch buffers owned by [`LaidOutScene`] so warm focus traversal runs with 0 heap
/// allocations.
#[derive(Debug, Default)]
pub struct FocusTraversalScratch {
    /// Iterative DFS stack storing `(node_id, inherited_visibility_hidden)`.
    pub dfs_stack: Vec<(NodeId, bool)>,
    /// Collected positive-`tab_index` focusable candidates before sorting.
    pub positive_buf: Vec<(i16, NodeId)>,
    /// Auxiliary merge-sort scratch buffer for zero-alloc stable sorting of positive `tab_index`.
    pub positive_sort_buf: Vec<(i16, NodeId)>,
    /// Collected document-order (`tab_index == 0` / default) candidates.
    pub natural_buf: Vec<NodeId>,
    /// Scroll container IDs mutated by `SCROLL_INTO_VIEW`.
    pub scroll_dirty: Vec<NodeId>,
}

impl FocusTraversalScratch {
    /// Clears all scratch vectors while retaining allocated capacities.
    #[inline]
    pub fn clear(&mut self) {
        self.dfs_stack.clear();
        self.positive_buf.clear();
        self.positive_sort_buf.clear();
        self.natural_buf.clear();
        self.scroll_dirty.clear();
    }
}

pub(crate) trait FocusLayoutLookup {
    fn layout_of(&self, id: NodeId) -> Option<LayoutRect>;
    fn visual_rect_of(&self, store: &NodeStore, id: NodeId) -> Option<LayoutRect>;
}

impl<L: StoreLayoutEngine> FocusLayoutLookup for LaidOutScene<L> {
    #[inline]
    fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        LaidOutScene::layout_of(self, id)
    }

    #[inline]
    fn visual_rect_of(&self, store: &NodeStore, id: NodeId) -> Option<LayoutRect> {
        LaidOutScene::visual_rect_of(self, store, id)
    }
}

struct OverridesFocusLayoutLookup<'a, L: StoreLayoutEngine, FT, FR> {
    scene: &'a LaidOutScene<L>,
    resolve_transform: FT,
    resolve_rect: FR,
}

impl<
        L: StoreLayoutEngine,
        FT: Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        FR: Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
    > FocusLayoutLookup for OverridesFocusLayoutLookup<'_, L, FT, FR>
{
    #[inline]
    fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        (self.resolve_rect)(id, self.scene.layout_of(id))
    }

    #[inline]
    fn visual_rect_of(&self, store: &NodeStore, id: NodeId) -> Option<LayoutRect> {
        self.scene.visual_rect_of_with_overrides(
            store,
            id,
            &self.resolve_transform,
            &self.resolve_rect,
        )
    }
}

/// Read-only scene view plus reusable scratch buffers passed to [`FocusTraversalPolicy::traverse`].
pub struct FocusTraversalCtx<'a> {
    pub(super) store: &'a NodeStore,
    pub(super) cascade: StyleCascade<'a, dyn ResponsivePatches + 'a>,
    pub(super) overlays: &'a OverlayState,
    layout: &'a (dyn FocusLayoutLookup + 'a),
    viewport: Viewport,
    pub(super) scratch: &'a mut FocusTraversalScratch,
}

impl<'a> FocusTraversalCtx<'a> {
    /// Returns the read-only [`NodeStore`] backing this scene.
    #[inline]
    pub fn store(&self) -> &'a NodeStore {
        self.store
    }

    /// Returns the active [`StyleCascade`] (including modal inertness).
    #[inline]
    pub fn style_cascade(&self) -> &StyleCascade<'a, dyn ResponsivePatches + 'a> {
        &self.cascade
    }

    /// Returns all currently open top-layer overlays in back-to-front paint order.
    #[inline]
    pub fn open_overlays(&self) -> &'a [ResolvedOverlay] {
        self.overlays.open_overlays()
    }

    /// Looks up the resolved geometry for open overlay `id`, if open.
    #[inline]
    pub fn resolved_overlay(&self, id: NodeId) -> Option<ResolvedOverlay> {
        self.overlays.get(id)
    }

    /// Returns `true` if `id` is currently an open top-layer overlay root.
    #[inline]
    pub fn is_open_overlay(&self, id: NodeId) -> bool {
        self.overlays.is_open_overlay(id)
    }

    /// Returns the topmost open modal overlay node ID, if any.
    #[inline]
    pub fn topmost_modal(&self) -> Option<NodeId> {
        self.overlays.topmost_modal()
    }

    /// Returns the index into [`Self::open_overlays`] of the topmost open modal, if any.
    #[inline]
    pub fn topmost_modal_index(&self) -> Option<usize> {
        self.overlays.topmost_modal_index()
    }

    /// Returns the committed layout border-box rectangle of `id`, if laid out.
    #[inline]
    pub fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        self.layout.layout_of(id)
    }

    /// Viewport-space visual rectangle of `id` accounting for ancestor scroll offsets, sticky
    /// clamping, 2D transforms, and hoisted open-overlay positioning.
    #[inline]
    pub fn visual_rect_of(&self, id: NodeId) -> Option<LayoutRect> {
        self.layout.visual_rect_of(self.store, id)
    }

    /// Returns the active viewport `(width, height)` in logical points.
    #[inline]
    pub fn viewport(&self) -> (f32, f32) {
        (self.viewport.width, self.viewport.height)
    }

    /// Canonical focusability check matching `nativeview_engine::is_focusable_node`.
    #[inline]
    pub fn is_focusable(&self, id: NodeId) -> bool {
        is_focusable_node(self.store, &self.cascade, id)
    }

    /// Canonical tabbability check: focusable and `tab_index` is absent or `>= 0`.
    #[inline]
    pub fn is_tabbable(&self, id: NodeId) -> bool {
        self.is_focusable(id) && is_tabbable_self(self.store, id)
    }

    /// Returns `true` when `id` is connected and not inert under the topmost open modal.
    #[inline]
    pub fn is_in_active_scope(&self, id: NodeId) -> bool {
        self.store.is_connected(id) && !self.cascade.is_inert(self.store, id)
    }

    /// Borrows the reusable [`FocusTraversalScratch`] buffers for zero-alloc traversal.
    #[inline]
    pub fn scratch(&mut self) -> &mut FocusTraversalScratch {
        self.scratch
    }

    /// Walks every non-pruned node in the active focus scope in document pre-order, deduplicating
    /// open overlay subtrees and propagating CSS-inherited `visibility: hidden` without pruning
    /// `visibility: hidden` subtrees (so `visibility: visible` descendants remain reachable).
    ///
    /// Passes `(store, node_id, effectively_hidden, containing_open_overlay)` to `visit`.
    pub fn visit_active_scope(
        &mut self,
        mut visit: impl FnMut(&NodeStore, NodeId, bool, Option<ResolvedOverlay>),
    ) {
        walk_active_scope(
            self.store,
            &self.cascade,
            self.overlays,
            &mut self.scratch.dfs_stack,
            &mut visit,
        );
    }

    /// Walks every focusable, non-hidden node in the active focus scope in document pre-order,
    /// passing `(node_id, viewport_rect)` resolved via [`LaidOutScene::visual_rect_of`] (scroll
    /// offsets, sticky clamping, 2D transforms, and hoisted open overlays). Zero heap allocations
    /// once scratch buffers are warm.
    pub fn visit_active_scope_focusables(
        &mut self,
        mut visit: impl FnMut(NodeId, Option<LayoutRect>),
    ) {
        let store = self.store;
        let cascade = &self.cascade;
        let overlays = self.overlays;
        let layout = self.layout;
        walk_active_scope(
            store,
            cascade,
            overlays,
            &mut self.scratch.dfs_stack,
            &mut |s, id, eff_hidden, _active_ov| {
                if eff_hidden || !is_focusable_self(s, id) {
                    return;
                }
                visit(id, layout.visual_rect_of(s, id));
            },
        );
    }
}

/// Pluggable focus-traversal policy installed on [`LaidOutScene`] (default [`TabOrderPolicy`]).
pub trait FocusTraversalPolicy: Send {
    /// Resolves the next focus target from `current` in `direction` honoring `flags`.
    fn traverse(
        &mut self,
        ctx: &mut FocusTraversalCtx<'_>,
        current: Option<NodeId>,
        direction: FocusMove,
        flags: FocusTraverseFlags,
    ) -> FocusTraversalOutcome;

    /// Called after each scene commit so stateful policies can prune unmounted node state.
    fn on_scene_commit(&mut self, _store: &NodeStore) {}
}

pub(super) fn walk_active_scope<'a>(
    store: &NodeStore,
    cascade: &StyleCascade<'a, dyn ResponsivePatches + 'a>,
    overlays: &OverlayState,
    dfs_stack: &mut Vec<(NodeId, bool)>,
    visit: &mut impl FnMut(&NodeStore, NodeId, bool, Option<ResolvedOverlay>),
) {
    let open = overlays.open_overlays();
    if let Some(modal_idx) = overlays.topmost_modal_index() {
        for &ov in &open[modal_idx..] {
            walk_root(store, cascade, overlays, dfs_stack, ov.node, Some(ov), visit);
        }
    } else {
        walk_root(store, cascade, overlays, dfs_stack, NodeId::ROOT, None, visit);
        for &ov in open {
            walk_root(store, cascade, overlays, dfs_stack, ov.node, Some(ov), visit);
        }
    }
}

fn walk_root<'a>(
    store: &NodeStore,
    cascade: &StyleCascade<'a, dyn ResponsivePatches + 'a>,
    overlays: &OverlayState,
    dfs_stack: &mut Vec<(NodeId, bool)>,
    root: NodeId,
    active_overlay: Option<ResolvedOverlay>,
    visit: &mut impl FnMut(&NodeStore, NodeId, bool, Option<ResolvedOverlay>),
) {
    if !store.is_connected(root)
        || cascade.is_subtree_display_none(store, root)
        || is_subtree_closed_overlay(store, root)
        || resolve_effective_disabled(store, cascade, root)
        || nativeview_engine::is_subtree_inert(store, root)
        || nativeview_engine::is_subtree_until_found(store, root)
    {
        return;
    }
    let root_parent_hidden = store
        .parent(root)
        .filter(|&p| p != root)
        .is_some_and(|p| resolve_effective_visibility_hidden(store, cascade, p));

    dfs_stack.clear();
    dfs_stack.push((root, root_parent_hidden));
    while let Some((id, parent_hidden)) = dfs_stack.pop() {
        if !store.is_live(id) {
            continue;
        }
        if id != root
            && (overlays.is_open_overlay(id)
                || cascade.is_display_none(store, id)
                || cascade.is_node_disabled(store, id)
                || store
                    .try_row::<nativeview_tables::tables::Interaction>(id)
                    .is_some_and(|i| i.inert())
                || store
                    .try_row::<nativeview_tables::tables::Accessibility>(id)
                    .is_some_and(|a| a.until_found())
                || store
                    .try_row::<Overlay>(id)
                    .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN)))
        {
            continue;
        }
        let eff_hidden = match cascade.visibility(store, id) {
            Visibility::Hidden => true,
            Visibility::Visible => false,
            Visibility::Inherit => parent_hidden,
        };
        visit(store, id, eff_hidden, active_overlay);
        for &child in store.children(id).iter().rev() {
            if !overlays.is_open_overlay(child) {
                dfs_stack.push((child, eff_hidden));
            }
        }
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Installs a custom [`FocusTraversalPolicy`] on this scene (replacing [`TabOrderPolicy`]).
    #[inline]
    pub fn set_focus_traversal_policy(&mut self, policy: Box<dyn FocusTraversalPolicy>) {
        self.focus_policy = policy;
    }

    /// Computes the next focus target in `direction` from `current` under the installed
    /// [`FocusTraversalPolicy`], optionally scrolling the resolved target into view.
    ///
    /// Zero heap allocations once the scene's internal scratch buffers are warm.
    pub fn traverse_focus(
        &mut self,
        store: &NodeStore,
        current: Option<NodeId>,
        direction: FocusMove,
        flags: FocusTraverseFlags,
    ) -> FocusTraversalOutcome {
        self.traverse_focus_with_transform(store, current, direction, flags, |_, tf| tf)
    }

    /// Like [`Self::traverse_focus`], resolving live animated / publish-time transforms via
    /// `resolve_transform` for both spatial policy geometry and `SCROLL_INTO_VIEW`.
    pub fn traverse_focus_with_transform(
        &mut self,
        store: &NodeStore,
        current: Option<NodeId>,
        direction: FocusMove,
        flags: FocusTraverseFlags,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) -> FocusTraversalOutcome {
        self.traverse_focus_with_overrides(
            store,
            current,
            direction,
            flags,
            resolve_transform,
            |_, base| base,
        )
    }

    /// Like [`Self::traverse_focus_with_transform`], also resolving live publish-time / animated
    /// layout rect overrides via `resolve_rect` for spatial policy geometry and `SCROLL_INTO_VIEW`.
    pub fn traverse_focus_with_overrides(
        &mut self,
        store: &NodeStore,
        current: Option<NodeId>,
        direction: FocusMove,
        flags: FocusTraverseFlags,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<LayoutRect>) -> Option<LayoutRect>,
    ) -> FocusTraversalOutcome {
        self.focus_scratch.scroll_dirty.clear();

        // Zero-alloc swaps: `TabOrderPolicy` is a ZST (`Box::new` does not allocate) and
        // `FocusTraversalScratch` moves only Vec headers, letting `&*self` serve `visual_rect_of`.
        let mut policy = std::mem::replace(&mut self.focus_policy, Box::new(TabOrderPolicy));
        let mut scratch = std::mem::take(&mut self.focus_scratch);
        let mut outcome = {
            let cascade: StyleCascade<'_, dyn ResponsivePatches + '_> = StyleCascade {
                responsive: &self.layout,
                interaction: Some(&self.interaction),
                inert: Some(&self.overlays),
            };
            let lookup = OverridesFocusLayoutLookup {
                scene: &*self,
                resolve_transform: &resolve_transform,
                resolve_rect: &resolve_rect,
            };
            let mut ctx = FocusTraversalCtx {
                store,
                cascade,
                overlays: &self.overlays,
                layout: &lookup,
                viewport: self.viewport,
                scratch: &mut scratch,
            };
            policy.traverse(&mut ctx, current, direction, flags)
        };
        self.focus_policy = policy;
        self.focus_scratch = scratch;

        if flags.contains(FocusTraverseFlags::SCROLL_INTO_VIEW)
            && let Some(target) = outcome.target
            && let Some((box_node, target_rect, box_rect)) =
                self.resolve_box_and_target_rect_with_rect(store, target, &resolve_rect)
        {
            let mut dirty = std::mem::take(&mut self.focus_scratch.scroll_dirty);
            let scrolled = self.scroll_into_view_box_with_overrides(
                store,
                box_node,
                box_rect,
                target_rect,
                &resolve_transform,
                &resolve_rect,
                |scene, sid, tx, ty| {
                    let (cx, cy, _) = scene.set_scroll_offset_clamped(store, sid, tx, ty);
                    (cx, cy)
                },
                Some(&mut dirty),
            );
            outcome.scrolled = scrolled || !dirty.is_empty();
            self.focus_scratch.scroll_dirty = dirty;
        }

        outcome
    }

    /// Scroll containers adjusted during the most recent [`Self::traverse_focus`] call when
    /// [`FocusTraverseFlags::SCROLL_INTO_VIEW`] was requested.
    #[inline]
    pub fn last_focus_scroll_dirty(&self) -> &[NodeId] {
        &self.focus_scratch.scroll_dirty
    }
}
