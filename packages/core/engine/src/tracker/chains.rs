//! Hover / active / drag-over chain transitions of [`InteractionTracker`] and their dirty sets.

use nativeview_abi::{NodeId, ScrubTarget, TimestampUs};
use nativeview_tables::interaction::FocusModality;

use super::pointers::{PointerKey, PointerOverflow, PointerSlot};
use super::scrubber::{ScrubStep, TouchScrubber};
use super::{InteractionTracker, MAX_CHAIN_DEPTH};

/// What ending a pointer (up or cancel) released.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PointerEnd {
    /// The ended slot (`None` when the pointer was not active).
    pub slot: Option<PointerSlot>,
    /// Up only: the deepest enabled node in both the primary press chain and the release chain
    /// (the `Press` target).
    pub clicked: Option<NodeId>,
}

impl InteractionTracker {
    pub(super) fn build_chain(&mut self, target: Option<NodeId>, parent_of: impl Fn(NodeId) -> Option<NodeId>) {
        self.next_chain_scratch.clear();
        let Some(mut cur) = target else {
            return;
        };
        for _ in 0..MAX_CHAIN_DEPTH {
            if self.next_chain_scratch.contains(&cur) {
                break;
            }
            self.next_chain_scratch.push(cur);
            match parent_of(cur) {
                Some(p) if p != cur => cur = p,
                _ => break,
            }
        }
    }

    #[inline]
    pub(super) fn push_candidate_id(&mut self, id: NodeId) {
        if !self.candidate_scratch.iter().any(|(existing, _)| *existing == id) {
            let st = self.state(id);
            self.candidate_scratch.push((id, st));
        }
    }

    pub(super) fn push_candidates_of(&mut self, which: fn(&Self) -> &[NodeId]) {
        for i in 0..which(self).len() {
            let id = which(self)[i];
            self.push_candidate_id(id);
        }
    }

    fn snapshot_pointer_candidates(&mut self) {
        self.candidate_scratch.clear();
        self.push_candidates_of(|t| &t.hovered_chain);
        self.push_candidates_of(|t| &t.active_chain);
        self.push_candidates_of(|t| &t.next_chain_scratch);
    }

    fn diff_hover_enter_exit(&mut self) {
        diff_chain(&self.hovered_chain, &self.next_chain_scratch, &mut self.exited_scratch, &mut self.entered_scratch);
    }

    /// Clears enter / exit / dirty for a transition that changed no pseudo-state.
    fn no_transition(&mut self) -> &[NodeId] {
        self.entered_scratch.clear();
        self.exited_scratch.clear();
        self.prev_dirty_scratch.clear();
        &self.prev_dirty_scratch
    }

    pub(super) fn finalize_dirty(&mut self) -> &[NodeId] {
        self.prev_dirty_scratch.clear();
        for i in 0..self.candidate_scratch.len() {
            let (id, prev) = self.candidate_scratch[i];
            if self.state(id) != prev && !self.prev_dirty_scratch.contains(&id) {
                self.prev_dirty_scratch.push(id);
            }
        }
        self.prev_dirty_scratch.sort_unstable();
        if !self.prev_dirty_scratch.is_empty() {
            self.revision = self.revision.wrapping_add(1);
        }
        &self.prev_dirty_scratch
    }

    /// Moves `key` to `target` (zero-alloc steady state).
    ///
    /// Only the primary hover-capable pointer, while not captured, updates `:hover`
    /// ([`Self::exited`] bottom-up, [`Self::entered`] top-down); when it owns an uncaptured press
    /// it also cancels `:active` on ancestors no longer hovered (press-cancel on drag-off).
    pub fn pointer_move_with(
        &mut self,
        key: PointerKey,
        target: Option<NodeId>,
        parent_of: impl Fn(NodeId) -> Option<NodeId>,
    ) -> &[NodeId] {
        let captured = self.pointers.capture_of(key).is_some();
        if !key.kind.hovers() || captured || !self.pointers.would_be_primary(key) {
            return self.no_transition();
        }
        self.build_chain(target, parent_of);
        self.snapshot_pointer_candidates();
        self.diff_hover_enter_exit();
        core::mem::swap(&mut self.hovered_chain, &mut self.next_chain_scratch);
        if self.active_key == Some(key) && !self.active_press_captured() {
            self.active_chain.retain(|id| self.hovered_chain.contains(id));
        }
        self.finalize_dirty()
    }

    /// Clears hover when the pointer exits the surface/window (zero-alloc steady state).
    ///
    /// Preserves `:active` and every capture while the press owning `:active` is captured, so
    /// captured drags survive `CursorLeft`.
    pub fn pointer_leave_slice(&mut self) -> &[NodeId] {
        self.next_chain_scratch.clear();
        self.snapshot_pointer_candidates();
        self.exited_scratch.clear();
        self.exited_scratch.extend_from_slice(&self.hovered_chain);
        self.entered_scratch.clear();
        self.hovered_chain.clear();
        if !self.active_press_captured() {
            self.active_chain.clear();
            self.active_key = None;
        }
        self.finalize_dirty()
    }

    /// The leaf-to-root ancestor chain of `target` in the reused scratch (zero-alloc steady
    /// state; valid until the next transition). Per-pointer boundary events of pointers that do
    /// not drive `:hover` are recomputed from it, nothing is stored per pointer.
    pub fn ancestor_chain(&mut self, target: Option<NodeId>, parent_of: impl Fn(NodeId) -> Option<NodeId>) -> &[NodeId] {
        self.build_chain(target, parent_of);
        &self.next_chain_scratch
    }

    /// Presses `key`'s primary button on `target` at `at` (zero-alloc steady state), returning
    /// whether it is the primary pointer. The primary pointer's chain (minus disabled nodes)
    /// becomes `:active` unless another pointer's press owns it (a mouse press never steals a
    /// touch press, nor the reverse); a hover-capable primary also moves `:hover`. Secondary
    /// pointers change no pseudo-state. A full table refuses the contact.
    pub fn pointer_down_with(
        &mut self,
        key: PointerKey,
        at: [f32; 2],
        ts: TimestampUs,
        target: Option<NodeId>,
        parent_of: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Result<bool, PointerOverflow> {
        self.last_input_modality = FocusModality::Pointer;
        let primary = match self.pointers.begin(key, 0, at, ts, target.unwrap_or(NodeId::NULL)) {
            Ok(slot) => slot.primary,
            Err(e) => {
                let _ = self.no_transition();
                return Err(e);
            }
        };
        let hovers = key.kind.hovers();
        let takes_active = self.active_key.is_none_or(|k| k == key);
        if !primary || (!hovers && !takes_active) {
            let _ = self.no_transition();
            return Ok(primary);
        }
        self.build_chain(target, parent_of);
        self.snapshot_pointer_candidates();
        if hovers {
            self.diff_hover_enter_exit();
            core::mem::swap(&mut self.hovered_chain, &mut self.next_chain_scratch);
        } else {
            // Touch never sets sticky `:hover` (`@media (hover: none)`).
            self.entered_scratch.clear();
            self.exited_scratch.clear();
        }
        if takes_active {
            let chain = if hovers { &self.hovered_chain } else { &self.next_chain_scratch };
            self.active_chain.clear();
            if chain.iter().any(|id| self.disabled.contains(id)) {
                // Disabled node or disabled ancestor suppresses `:active` across the entire chain.
                self.active_blocked = true;
            } else {
                self.active_chain.extend_from_slice(chain);
                self.active_blocked = false;
            }
            self.active_key = Some(key);
        }
        let _ = self.finalize_dirty();
        Ok(true)
    }

    /// Ends `key` on release over `target` (zero-alloc steady state), releasing only its own
    /// capture. A primary pointer clears `:active` and reports the click target (none when the
    /// press or the release lies inside a disabled node or container); a hover-capable primary
    /// moves `:hover` to `target`.
    pub fn pointer_up_with(
        &mut self,
        key: PointerKey,
        target: Option<NodeId>,
        parent_of: impl Fn(NodeId) -> Option<NodeId>,
    ) -> PointerEnd {
        let Some(slot) = self.pointers.end(key) else {
            let _ = self.no_transition();
            return PointerEnd::default();
        };
        if !slot.primary {
            let _ = self.no_transition();
            return PointerEnd { slot: Some(slot), clicked: None };
        }
        self.build_chain(target, parent_of);
        self.snapshot_pointer_candidates();
        let owns_active = self.active_key == Some(key);
        let released_in_disabled = self.next_chain_scratch.iter().any(|id| self.disabled.contains(id));
        let clicked = (owns_active && !self.active_blocked && !released_in_disabled)
            .then(|| {
                self.active_chain
                    .iter()
                    .copied()
                    .find(|id| !self.disabled.contains(id) && self.next_chain_scratch.contains(id))
            })
            .flatten();
        if key.kind.hovers() {
            self.diff_hover_enter_exit();
            core::mem::swap(&mut self.hovered_chain, &mut self.next_chain_scratch);
        } else {
            self.entered_scratch.clear();
            self.exited_scratch.clear();
        }
        if owns_active {
            self.active_chain.clear();
            self.active_key = None;
        }
        let _ = self.finalize_dirty();
        PointerEnd { slot: Some(slot), clicked }
    }

    /// Cancels `key` (zero-alloc steady state), releasing only its own capture: a primary pointer
    /// drops `:active`, and a hover-capable primary also drops `:hover`.
    pub fn pointer_cancel(&mut self, key: PointerKey) -> PointerEnd {
        let slot = self.pointers.end(key);
        let primary = slot.map_or(key.kind.hovers() && self.pointers.would_be_primary(key), |s| s.primary);
        if !primary {
            let _ = self.no_transition();
            return PointerEnd { slot, clicked: None };
        }
        self.reset_click_count();
        self.next_chain_scratch.clear();
        self.snapshot_pointer_candidates();
        self.entered_scratch.clear();
        self.exited_scratch.clear();
        if key.kind.hovers() {
            self.exited_scratch.extend_from_slice(&self.hovered_chain);
            self.hovered_chain.clear();
        }
        if self.active_key == Some(key) {
            self.active_chain.clear();
            self.active_key = None;
        }
        let _ = self.finalize_dirty();
        PointerEnd { slot, clicked: None }
    }

    /// Cancels every pointer interaction (window blur): ends every pointer and clears `:hover`,
    /// `:active` and `:drag-over` (zero-alloc steady state).
    pub fn pointer_cancel_all(&mut self) -> &[NodeId] {
        self.reset_click_count();
        self.next_chain_scratch.clear();
        self.snapshot_pointer_candidates();
        self.exited_scratch.clear();
        self.exited_scratch.extend_from_slice(&self.hovered_chain);
        // A finger scrubbing a menu entered its target without hovering it.
        if self.scrub.contact().is_some_and(|key| !key.kind.hovers()) && self.scrub.target().is_some() {
            self.exited_scratch.extend(self.active_chain.iter().filter(|id| !self.hovered_chain.contains(id)));
        }
        self.entered_scratch.clear();
        self.pointers.clear();
        let _ = self.scrub.reset();
        self.hovered_chain.clear();
        self.active_chain.clear();
        self.active_key = None;
        self.drag_exited_scratch.clear();
        self.drag_exited_scratch.extend_from_slice(&self.drag_over_chain);
        self.drag_entered_scratch.clear();
        self.push_candidates_of(|t| &t.drag_over_chain);
        self.drag_over_chain.clear();
        self.finalize_dirty()
    }

    /// Updates `:drag-over` ancestor chain to `target` with zero steady-state heap allocations.
    ///
    /// Populates [`Self::drag_exited`] (bottom-up) and [`Self::drag_entered`] (top-down) so
    /// hosts can emit non-flickering `DragLeave`/`DragEnter` transitions without recomposition.
    pub fn set_drag_over_with(
        &mut self,
        target: Option<NodeId>,
        parent_of: impl Fn(NodeId) -> Option<NodeId>,
    ) -> &[NodeId] {
        self.build_chain(target, parent_of);
        self.candidate_scratch.clear();
        self.push_candidates_of(|t| &t.drag_over_chain);
        self.push_candidates_of(|t| &t.next_chain_scratch);
        self.drag_exited_scratch.clear();
        for &id in &self.drag_over_chain {
            if !self.next_chain_scratch.contains(&id) {
                self.drag_exited_scratch.push(id);
            }
        }
        self.drag_entered_scratch.clear();
        for &id in self.next_chain_scratch.iter().rev() {
            if !self.drag_over_chain.contains(&id) {
                self.drag_entered_scratch.push(id);
            }
        }
        core::mem::swap(&mut self.drag_over_chain, &mut self.next_chain_scratch);
        self.finalize_dirty()
    }

    /// Clears `:drag-over` on every node (zero-alloc steady state).
    pub fn clear_drag_over_slice(&mut self) -> &[NodeId] {
        self.set_drag_over_with(None, |_| None)
    }

    /// A core gesture took `key` over (W3C: the user agent started panning). The pointer stays in
    /// the table, blocked until it ends, so its later samples never reach the app and a second
    /// contact stays secondary; it loses its capture, and its press loses `:active` (no `Press`
    /// on release). Returns the slot as it was (its capture / down target get the
    /// `pointercancel`); `None` when `key` is not active. Zero-alloc steady state.
    pub fn pointer_take_over(&mut self, key: PointerKey) -> Option<PointerSlot> {
        let before = *self.pointers.get(key)?;
        if let Some(slot) = self.pointers.get_mut(key) {
            slot.blocked = true;
            slot.consumed = true;
            slot.capture = NodeId::NULL;
            slot.pending_capture = NodeId::NULL;
            slot.claimed = false;
        }
        if before.primary {
            self.reset_click_count();
        }
        let _ = self.clear_active_of(key);
        Some(before)
    }

    /// Drops `:active` when `key`'s press owns it (a tap that stopped being one): the release
    /// then clicks nothing. Zero-alloc steady state.
    pub fn clear_active_of(&mut self, key: PointerKey) -> &[NodeId] {
        if self.active_key != Some(key) {
            return self.no_transition();
        }
        self.entered_scratch.clear();
        self.exited_scratch.clear();
        self.clear_active_slice()
    }

    /// Clears `:active` without disturbing hover (a press promoted into a drag, so the release
    /// never synthesizes a stray `Press`).
    pub fn clear_active_slice(&mut self) -> &[NodeId] {
        self.candidate_scratch.clear();
        self.push_candidates_of(|t| &t.active_chain);
        self.active_chain.clear();
        self.active_key = None;
        self.finalize_dirty()
    }

    /// The press-drag-release scrub this tracker runs (drive it through [`Self::scrub_with`]).
    #[inline]
    pub fn scrub(&self) -> &TouchScrubber<ScrubTarget> {
        &self.scrub
    }

    /// Feeds one sample of `key` to the scrub (`sample`: a [`TouchScrubber`] transition) and moves
    /// `:active` onto the highlighted node's ancestor chain. `:hover` follows too for a pointer
    /// that hovers; touch never sets it (`@media (hover: none)`), so touch feedback is `:active`
    /// here exactly as on a press. [`Self::exited`] / [`Self::entered`] hold the boundary change.
    /// Zero-alloc steady state.
    pub fn scrub_with(
        &mut self,
        key: PointerKey,
        sample: impl FnOnce(&mut TouchScrubber<ScrubTarget>) -> ScrubStep<ScrubTarget>,
        parent_of: impl Fn(NodeId) -> Option<NodeId>,
    ) -> ScrubStep<ScrubTarget> {
        // A second contact ending the scrub clears the first one's states.
        let key = self.scrub.contact().unwrap_or(key);
        let step = sample(&mut self.scrub);
        if step.left.is_none() && step.entered.is_none() {
            let _ = self.no_transition();
            return step;
        }
        self.last_input_modality = FocusModality::Pointer;
        let node = match self.scrub.target() {
            Some(&ScrubTarget::Node(node)) => Some(node),
            _ => None,
        };
        self.build_chain(node, parent_of);
        self.snapshot_pointer_candidates();
        if key.kind.hovers() {
            self.diff_hover_enter_exit();
            core::mem::swap(&mut self.hovered_chain, &mut self.next_chain_scratch);
            self.active_chain.clear();
            self.active_chain.extend_from_slice(&self.hovered_chain);
        } else {
            diff_chain(&self.active_chain, &self.next_chain_scratch, &mut self.exited_scratch, &mut self.entered_scratch);
            core::mem::swap(&mut self.active_chain, &mut self.next_chain_scratch);
        }
        self.active_blocked = false;
        self.active_key = node.map(|_| key);
        let _ = self.finalize_dirty();
        step
    }

    /// Drops the scrub's highlighted node when `gone` (removed or disabled mid-drag), clearing
    /// the states its chain carried. The contact may move on to another target.
    pub(super) fn drop_scrub_node_if(&mut self, gone: impl FnOnce(NodeId) -> bool) -> bool {
        let Some(key) = self.scrub.contact() else {
            return false;
        };
        let step = self.scrub.drop_target_if(|t| matches!(*t, ScrubTarget::Node(n) if gone(n)));
        if step.left.is_none() {
            return false;
        }
        self.active_chain.clear();
        self.active_key = None;
        if key.kind.hovers() {
            self.hovered_chain.clear();
        }
        true
    }
}

/// `prev` → `next` leaf-to-root chains: what was exited (bottom-up) and entered (top-down).
fn diff_chain(prev: &[NodeId], next: &[NodeId], exited: &mut Vec<NodeId>, entered: &mut Vec<NodeId>) {
    exited.clear();
    exited.extend(prev.iter().copied().filter(|id| !next.contains(id)));
    entered.clear();
    entered.extend(next.iter().rev().copied().filter(|id| !prev.contains(id)));
}
