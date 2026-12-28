//! Reusable zero-allocation stateful interaction tracker (`InteractionTracker`) shared by every
//! scene consumer (`LaidOutScene`, `SkiaBackend`, the runtime pointer-resolution stage).
//!
//! Tracks leaf-to-root ancestor chains for `:hover`, `:active` and `:drag-over`, the active
//! pointers and their W3C capture ([`PointerTable`]), `:focus` + [`FocusModality`]
//! (`:focus-visible`), and `:disabled`. `:hover` follows the primary hover-capable pointer
//! (mouse, hovering pen); `:active` and `Press` follow the primary pointer only, so a second
//! finger never steals them. All steady-state transitions reuse internal scratch buffers with
//! zero heap allocations.
//!
//! - `chains`: hover / active / drag-over chain transitions and their dirty sets.
//! - `focus`: focus and modality.
//! - [`pointers`]: the fixed-capacity [`PointerTable`].
//! - `scrubber`: the hold → drag → release state machine ([`TouchScrubber`]).

mod chains;
mod focus;
pub mod pointers;
mod scrubber;

use nativeview_abi::hash::HashSet;
use nativeview_abi::{NodeId, TimestampUs};
use nativeview_tables::interaction::{resolve_focus_visible, FocusModality, InteractionState};

use crate::focus::FocusAnchor;

pub use chains::PointerEnd;
pub use nativeview_abi::ScrubTarget;
pub use pointers::{
    button_bit, CaptureError, CaptureTransition, PointerCaptureRequest, PointerCaptureRequests,
    PointerKey, PointerType, PointerOverflow, PointerSlot, PointerTable, MAX_ACTIVE_POINTERS,
};
pub use scrubber::{ScrubHaptic, ScrubStep, TouchScrubber};

const MAX_CHAIN_DEPTH: usize = 256;

/// Zero-alloc W3C click-count (`detail`) state for consecutive primary pointer presses.
#[derive(Debug, Clone, Copy, Default)]
struct ClickTracker {
    target: NodeId,
    kind: u8,
    xy: [f32; 2],
    down_ts: TimestampUs,
    count: u32,
}

/// Reusable stateful interaction tracker (see the module docs).
#[derive(Debug, Clone, Default)]
pub struct InteractionTracker {
    /// Leaf-to-root hovered ancestor chain (`[leaf, parent, ..., root]`).
    hovered_chain: Vec<NodeId>,
    /// Leaf-to-root active (non-disabled) ancestor chain of [`Self::active_key`]'s press.
    active_chain: Vec<NodeId>,
    /// The primary pointer whose press owns `active_chain`.
    active_key: Option<PointerKey>,
    /// The press went down inside a disabled node or container: it activates nothing (HTML
    /// disabled controls dispatch no click, not even to an enabled ancestor).
    active_blocked: bool,
    /// Leaf-to-root `:drag-over` ancestor chain (zero recomposition on drag hover).
    drag_over_chain: Vec<NodeId>,
    /// Active pointers and their capture.
    pointers: PointerTable,
    /// The press-drag-release scrub; while it highlights a node it owns `active_chain`.
    scrub: TouchScrubber<ScrubTarget>,
    /// Consecutive primary-press click-count state (drives `Press.click_count()` & text-input multi-click).
    click: ClickTracker,
    /// Leaf-to-root `:focus-within` ancestor chain (`[focused, parent, ..., root]`).
    focus_chain: Vec<NodeId>,
    focused: Option<NodeId>,
    focus_modality: FocusModality,
    last_input_modality: FocusModality,
    focused_is_text_entry: bool,
    focus_anchor: FocusAnchor,
    disabled: HashSet<NodeId>,
    /// Top-down (`root -> leaf`) nodes that entered hover on the latest move/down/up transition.
    entered_scratch: Vec<NodeId>,
    /// Bottom-up (`leaf -> root`) nodes that exited hover on the latest move/down/up/leave/cancel.
    exited_scratch: Vec<NodeId>,
    /// Top-down (`root -> leaf`) nodes that entered `:drag-over` on the latest drag-over update.
    drag_entered_scratch: Vec<NodeId>,
    /// Bottom-up (`leaf -> root`) nodes that exited `:drag-over` on the latest drag-over update.
    drag_exited_scratch: Vec<NodeId>,
    /// Sorted deduplicated dirty `NodeId`s produced by the latest transition.
    prev_dirty_scratch: Vec<NodeId>,
    /// Reusable buffer for assembling the next leaf-to-root ancestor chain.
    next_chain_scratch: Vec<NodeId>,
    /// Monotonic revision bumped whenever any tracked pseudo-state, modality, drag, or disabled
    /// bit changes (0-alloc O(1) invalidation check for downstream style cascades).
    revision: u64,
    /// Reusable buffer snapshotting prior [`InteractionState`] of candidate nodes.
    candidate_scratch: Vec<(NodeId, InteractionState)>,
}

impl InteractionTracker {
    /// Creates an empty [`InteractionTracker`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Copies `src`'s live interaction state into `self` while reusing existing `Vec`/`HashSet`
    /// capacities (zero heap allocations in steady state; transient scratch vectors are cleared).
    pub fn copy_from(&mut self, src: &Self) {
        self.hovered_chain.clone_from(&src.hovered_chain);
        self.active_chain.clone_from(&src.active_chain);
        self.active_key = src.active_key;
        self.active_blocked = src.active_blocked;
        self.drag_over_chain.clone_from(&src.drag_over_chain);
        self.pointers.clone_from(&src.pointers);
        self.scrub.clone_from(&src.scrub);
        self.click.clone_from(&src.click);
        self.focus_chain.clone_from(&src.focus_chain);
        self.focused = src.focused;
        self.focus_modality = src.focus_modality;
        self.last_input_modality = src.last_input_modality;
        self.focused_is_text_entry = src.focused_is_text_entry;
        self.focus_anchor.copy_from(&src.focus_anchor);
        self.disabled.clear();
        self.disabled.extend(src.disabled.iter().copied());
        self.entered_scratch.clear();
        self.exited_scratch.clear();
        self.drag_entered_scratch.clear();
        self.drag_exited_scratch.clear();
        self.prev_dirty_scratch.clear();
        self.next_chain_scratch.clear();
        self.candidate_scratch.clear();
        self.revision = self.revision.wrapping_add(1);
    }

    /// Monotonic revision counter bumped on every interaction-state or focus-modality change.
    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Mirrors a host-owned leaf-to-root `:hover` ancestor chain into the tracker (0-alloc steady
    /// state), returning `true` and bumping [`Self::revision`] when the chain changed.
    pub fn sync_hover_chain(&mut self, chain: &[NodeId]) -> bool {
        if self.hovered_chain.as_slice() == chain {
            return false;
        }
        self.hovered_chain.clear();
        self.hovered_chain.extend_from_slice(chain);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Mirrors a host-owned leaf-to-root `:active` ancestor chain into the tracker (0-alloc steady
    /// state), returning `true` and bumping [`Self::revision`] when the chain changed.
    pub fn sync_active_chain(&mut self, chain: &[NodeId]) -> bool {
        if self.active_chain.as_slice() == chain {
            return false;
        }
        self.active_chain.clear();
        self.active_chain.extend_from_slice(chain);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Mirrors a host-owned leaf-to-root `:focus` / `:focus-within` chain and [`FocusModality`]
    /// into the tracker (0-alloc steady state), returning `true` and bumping [`Self::revision`]
    /// when focus or focus modality changed.
    pub fn sync_focus_chain(&mut self, chain: &[NodeId], modality: FocusModality) -> bool {
        let next_focused = chain.first().copied();
        let effective_mod = if next_focused.is_some() { modality } else { FocusModality::Pointer };
        if self.focused == next_focused
            && self.focus_chain.as_slice() == chain
            && self.focus_modality == effective_mod
        {
            return false;
        }
        self.focused = next_focused;
        self.focus_modality = effective_mod;
        self.focus_chain.clear();
        self.focus_chain.extend_from_slice(chain);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Returns the deepest currently hovered node, if any.
    #[inline]
    pub fn hovered(&self) -> Option<NodeId> {
        self.hovered_chain.first().copied()
    }

    /// Returns the deepest currently active (`:active`) node, if any.
    #[inline]
    pub fn active(&self) -> Option<NodeId> {
        self.active_chain.first().copied()
    }

    /// Returns the leaf-to-root hovered ancestor chain.
    #[inline]
    pub fn hovered_chain(&self) -> &[NodeId] {
        &self.hovered_chain
    }

    /// Returns the leaf-to-root active ancestor chain.
    #[inline]
    pub fn active_chain(&self) -> &[NodeId] {
        &self.active_chain
    }

    /// The primary pointer whose press owns `:active`.
    #[inline]
    pub fn active_key(&self) -> Option<PointerKey> {
        self.active_key
    }

    /// Returns the deepest node currently under a drag-over pointer, if any.
    #[inline]
    pub fn drag_over(&self) -> Option<NodeId> {
        self.drag_over_chain.first().copied()
    }

    /// Returns the leaf-to-root `:drag-over` ancestor chain.
    #[inline]
    pub fn drag_over_chain(&self) -> &[NodeId] {
        &self.drag_over_chain
    }

    /// Top-down (`root -> leaf`) nodes that entered `:drag-over` on the latest drag-over update.
    #[inline]
    pub fn drag_entered(&self) -> &[NodeId] {
        &self.drag_entered_scratch
    }

    /// Bottom-up (`leaf -> root`) nodes that exited `:drag-over` on the latest drag-over update.
    #[inline]
    pub fn drag_exited(&self) -> &[NodeId] {
        &self.drag_exited_scratch
    }

    /// The active pointers.
    #[inline]
    pub fn pointers(&self) -> &PointerTable {
        &self.pointers
    }

    /// Mutable active pointers (capture requests, settings-imposed capacity).
    #[inline]
    pub fn pointers_mut(&mut self) -> &mut PointerTable {
        &mut self.pointers
    }

    /// Advances the W3C click count (`detail`) for a primary button-0 press on `target` at `xy`
    /// and `ts`, chaining consecutive presses within `double_tap_ms` and `max_dist_px`.
    pub fn record_primary_down(
        &mut self,
        kind: PointerType,
        target: NodeId,
        xy: [f32; 2],
        ts: TimestampUs,
        double_tap_ms: u32,
        max_dist_px: f32,
    ) -> u32 {
        let dx = xy[0] - self.click.xy[0];
        let dy = xy[1] - self.click.xy[1];
        let max_us = u64::from(double_tap_ms).saturating_mul(1_000);
        let in_chain = !target.is_null()
            && self.click.target == target
            && self.click.kind == kind.as_u8()
            && ts.0 >= self.click.down_ts.0
            && (ts.0 - self.click.down_ts.0) <= max_us
            && (dx * dx + dy * dy) <= max_dist_px * max_dist_px;
        let count = if in_chain { self.click.count.saturating_add(1) } else { 1 };
        self.click = ClickTracker { target, kind: kind.as_u8(), xy, down_ts: ts, count };
        count
    }

    /// Current W3C click count (`>= 1`) of the active or most recent primary press.
    #[inline]
    pub fn click_count(&self) -> u32 {
        self.click.count.max(1)
    }

    /// Resets the consecutive click-count chain (called on key / IME / focus change / cancel).
    #[inline]
    pub fn reset_click_count(&mut self) {
        self.click = ClickTracker::default();
    }

    /// `(pointer, capture target)` of the primary pointer, when it is captured.
    #[inline]
    pub fn captured(&self) -> Option<(PointerKey, NodeId)> {
        let slot = self.pointers.primary()?;
        (!slot.capture.is_null()).then_some((slot.key, slot.capture))
    }

    /// The primary pointer's capture target.
    #[inline]
    pub fn captured_node(&self) -> Option<NodeId> {
        self.captured().map(|(_, n)| n)
    }

    /// Whether the press owning `:active` is captured (drag-off then keeps `:active`).
    #[inline]
    fn active_press_captured(&self) -> bool {
        self.active_key.is_some_and(|k| self.pointers.capture_of(k).is_some())
    }

    /// Returns the currently focused node, if any.
    #[inline]
    pub fn focused(&self) -> Option<NodeId> {
        self.focused
    }

    /// Returns the leaf-to-root `:focus-within` ancestor chain (`[focused, parent, ..., root]`).
    #[inline]
    pub fn focus_chain(&self) -> &[NodeId] {
        &self.focus_chain
    }

    /// Returns the modality associated with the current focus.
    #[inline]
    pub fn focus_modality(&self) -> FocusModality {
        self.focus_modality
    }

    /// Returns the most recently observed user input modality (`Pointer` or `Keyboard`).
    #[inline]
    pub fn last_input_modality(&self) -> FocusModality {
        self.last_input_modality
    }

    /// Returns `true` if `id` is currently tracked as `:disabled`.
    #[inline]
    pub fn is_disabled(&self, id: NodeId) -> bool {
        self.disabled.contains(&id)
    }

    /// Top-down (`root -> leaf`) nodes that entered hover during the latest pointer transition.
    #[inline]
    pub fn entered(&self) -> &[NodeId] {
        &self.entered_scratch
    }

    /// Bottom-up (`leaf -> root`) nodes that exited hover during the latest pointer transition.
    #[inline]
    pub fn exited(&self) -> &[NodeId] {
        &self.exited_scratch
    }

    /// Sorted, deduplicated dirty `NodeId`s from the latest transition.
    #[inline]
    pub fn last_dirty(&self) -> &[NodeId] {
        &self.prev_dirty_scratch
    }

    /// Returns the node that currently governs the window pointer cursor:
    /// prefers the primary capture, then `active`, falling back to `hovered`.
    #[inline]
    pub fn active_cursor_node(&self) -> Option<NodeId> {
        self.captured_node()
            .or_else(|| self.active())
            .or_else(|| self.hovered())
    }

    /// Appends extra dirty node IDs (e.g. `group-*` descendants of a dirty `.group` ancestor)
    /// into the latest dirty slice, preserving sorted deduplicated order with zero steady-state
    /// heap allocations.
    pub fn extend_dirty(&mut self, extra: &[NodeId]) {
        if extra.is_empty() {
            return;
        }
        for &id in extra {
            if !self.prev_dirty_scratch.contains(&id) {
                self.prev_dirty_scratch.push(id);
            }
        }
        self.prev_dirty_scratch.sort_unstable();
    }

    /// Computes the exact active [`InteractionState`] flags for `id` (O(chains); pointer slots
    /// never feed the cascade). Disabled nodes (and descendants of disabled ancestors in the
    /// hovered/active chain) never receive `:hover` or `:active`.
    #[inline]
    pub fn state(&self, id: NodeId) -> InteractionState {
        let mut s = InteractionState::NONE;
        let is_disabled = self.disabled.contains(&id);
        if !is_disabled
            && let Some(pos) = self.hovered_chain.iter().position(|&n| n == id)
            && !self.hovered_chain[pos..]
                .iter()
                .any(|n| self.disabled.contains(n))
        {
            s |= InteractionState::HOVER;
        }
        if self.focus_chain.contains(&id) {
            s |= InteractionState::FOCUS_WITHIN;
        }
        if self.focused == Some(id) {
            s |= InteractionState::FOCUS;
            if resolve_focus_visible(
                self.focus_modality,
                self.last_input_modality,
                self.focused_is_text_entry,
            ) {
                s |= InteractionState::FOCUS_VISIBLE;
            }
        }
        if !is_disabled
            && let Some(pos) = self.active_chain.iter().position(|&n| n == id)
            && !self.active_chain[pos..]
                .iter()
                .any(|n| self.disabled.contains(n))
        {
            s |= InteractionState::ACTIVE;
        }
        if self.drag_over_chain.contains(&id) {
            s |= InteractionState::DRAG_OVER;
        }
        if is_disabled {
            s |= InteractionState::DISABLED;
        }
        s
    }

    /// Marks `id` disabled or enabled (zero-alloc when `disabled` set already has capacity).
    /// Disabling clears `active`, `focused` (including when `id` is an ancestor of the focused
    /// node), `:focus-within` ancestors, and every pointer capture on `id`, and suppresses
    /// `:hover` on `id` and any hovered descendants.
    pub fn set_disabled_slice(&mut self, id: NodeId, disabled: bool) -> &[NodeId] {
        self.candidate_scratch.clear();
        self.push_candidate_id(id);
        if self.hovered_chain.contains(&id) {
            self.push_candidates_of(|t| &t.hovered_chain);
        }
        let clears_focus =
            disabled && (self.focused == Some(id) || self.focus_chain.contains(&id));
        if clears_focus {
            self.push_candidates_of(|t| &t.focus_chain);
        }
        if disabled {
            let clears_active = self.active_chain.contains(&id);
            if clears_active {
                self.push_candidates_of(|t| &t.active_chain);
                self.push_candidates_of(|t| &t.hovered_chain);
                let _ = self.drop_scrub_node_if(|_| true);
            }
            self.disabled.insert(id);
            if clears_active {
                // Disabling any ancestor in `active_chain` suppresses `:active` on its descendants too.
                self.active_chain.clear();
                self.active_blocked = true;
            }
            self.drag_over_chain.retain(|&n| n != id);
            if clears_focus {
                self.focused = None;
                self.focus_chain.clear();
            }
            let _ = self.pointers.prune_captures(|n| n == id);
        } else {
            self.disabled.remove(&id);
        }
        self.finalize_dirty()
    }

    /// Prunes nodes where `keep(id)` is `false` from hover, active, drag-over, focus, focus-within,
    /// and every pointer capture (0-alloc). When the focused node itself is disconnected, clears
    /// both `focused` and the entire `focus_chain` so surviving ancestors never keep stale
    /// `:focus-within`.
    pub fn prune_disconnected(&mut self, mut keep: impl FnMut(NodeId) -> bool) -> bool {
        let mut changed = self.drop_scrub_node_if(|n| !keep(n));
        if self.focused.is_some_and(|f| !keep(f)) {
            self.focused = None;
            if !self.focus_chain.is_empty() {
                self.focus_chain.clear();
            }
            changed = true;
        }
        for c in [
            &mut self.hovered_chain,
            &mut self.active_chain,
            &mut self.drag_over_chain,
            &mut self.focus_chain,
        ] {
            let n = c.len();
            c.retain(|&id| keep(id));
            changed |= c.len() != n;
        }
        let res = changed | self.pointers.prune_captures(|id| !keep(id));
        if res {
            self.revision = self.revision.wrapping_add(1);
        }
        res
    }

    /// Removes `id` from all tracked chains, captures, focus, and disabled state (zero-alloc),
    /// reporting `id` and any ancestors whose `:focus-within` changed as dirty.
    pub fn remove_node_slice(&mut self, id: NodeId) -> &[NodeId] {
        self.candidate_scratch.clear();
        self.push_candidate_id(id);
        let focus_pos = self.focus_chain.iter().position(|&n| n == id);
        if self.focused == Some(id) || focus_pos.is_some() {
            self.push_candidates_of(|t| &t.focus_chain);
        }
        if self.active_chain.contains(&id) {
            self.push_candidates_of(|t| &t.active_chain);
            self.push_candidates_of(|t| &t.hovered_chain);
            let _ = self.drop_scrub_node_if(|_| true);
        }
        self.hovered_chain.retain(|&n| n != id);
        self.active_chain.retain(|&n| n != id);
        self.drag_over_chain.retain(|&n| n != id);
        if self.focused == Some(id) {
            self.focused = None;
            self.focus_chain.clear();
        } else if let Some(pos) = focus_pos {
            self.focus_chain.truncate(pos);
        }
        let _ = self.pointers.prune_captures(|n| n == id);
        self.disabled.remove(&id);
        self.finalize_dirty()
    }

    /// Resets all tracked interaction state (retaining scratch capacity).
    pub fn clear(&mut self) {
        let had_state = !self.hovered_chain.is_empty()
            || !self.active_chain.is_empty()
            || !self.drag_over_chain.is_empty()
            || !self.focus_chain.is_empty()
            || self.focused.is_some()
            || !self.disabled.is_empty();
        self.hovered_chain.clear();
        self.active_chain.clear();
        self.active_key = None;
        self.drag_over_chain.clear();
        self.pointers.clear();
        let _ = self.scrub.reset();
        self.focus_chain.clear();
        self.focused = None;
        self.focus_modality = FocusModality::Pointer;
        self.last_input_modality = FocusModality::Pointer;
        self.focused_is_text_entry = false;
        self.focus_anchor.clear();
        self.disabled.clear();
        self.entered_scratch.clear();
        self.exited_scratch.clear();
        self.drag_entered_scratch.clear();
        self.drag_exited_scratch.clear();
        self.prev_dirty_scratch.clear();
        self.next_chain_scratch.clear();
        self.candidate_scratch.clear();
        if had_state {
            self.revision = self.revision.wrapping_add(1);
        }
    }
}
