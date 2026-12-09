//! `:focus` / `:focus-visible` transitions and input modality of [`InteractionTracker`].

use nativeview_abi::NodeId;
use nativeview_tables::interaction::FocusModality;

use crate::focus::FocusAnchor;

use super::InteractionTracker;

impl InteractionTracker {
    /// Records the most recent user-initiated input modality (`Pointer` or `Keyboard`),
    /// which drives `:focus-visible` for subsequent programmatic focus transitions.
    #[inline]
    pub fn record_input_modality(&mut self, modality: FocusModality) {
        if matches!(modality, FocusModality::Pointer | FocusModality::Keyboard) {
            self.last_input_modality = modality;
        }
    }

    /// Borrows the structural [`FocusAnchor`] used for post-commit focus recovery.
    #[inline]
    pub fn focus_anchor(&self) -> &FocusAnchor {
        &self.focus_anchor
    }

    /// Mutably borrows the structural [`FocusAnchor`].
    #[inline]
    pub fn focus_anchor_mut(&mut self) -> &mut FocusAnchor {
        &mut self.focus_anchor
    }

    /// Moves focus to `target` under `modality` with explicit `is_text_entry` classification and
    /// ancestor chain lookup (`parent_of`) so `:focus-within` updates across ancestors with zero
    /// steady-state heap allocations. Attempting to focus a disabled node is ignored.
    pub fn set_focus_ex_with(
        &mut self,
        target: Option<NodeId>,
        modality: FocusModality,
        is_text_entry: bool,
        parent_of: impl Fn(NodeId) -> Option<NodeId>,
    ) -> &[NodeId] {
        self.build_chain(target, parent_of);
        if self
            .next_chain_scratch
            .iter()
            .any(|id| self.disabled.contains(id))
        {
            self.prev_dirty_scratch.clear();
            return &self.prev_dirty_scratch;
        }
        self.record_input_modality(modality);
        self.candidate_scratch.clear();
        self.push_candidates_of(|t| &t.focus_chain);
        self.push_candidates_of(|t| &t.next_chain_scratch);
        if let Some(prev) = self.focused {
            self.push_candidate_id(prev);
        }
        if let Some(next) = target {
            self.push_candidate_id(next);
        }
        let changed = self.focused != target;
        self.focused = target;
        core::mem::swap(&mut self.focus_chain, &mut self.next_chain_scratch);
        self.focus_modality = modality;
        self.focused_is_text_entry = target.is_some() && is_text_entry;
        if changed && (modality != FocusModality::Pointer || target != Some(self.click.target)) {
            self.reset_click_count();
        }
        self.finalize_dirty()
    }

    /// Moves focus to `target` under `modality` with ancestor chain lookup for `:focus-within`.
    #[inline]
    pub fn set_focus_with(
        &mut self,
        target: Option<NodeId>,
        modality: FocusModality,
        parent_of: impl Fn(NodeId) -> Option<NodeId>,
    ) -> &[NodeId] {
        self.set_focus_ex_with(target, modality, false, parent_of)
    }

    /// Moves focus to `target` under `modality` with explicit `is_text_entry` classification
    /// (zero-alloc steady state). Attempting to focus a disabled node is ignored.
    #[inline]
    pub fn set_focus_ex(
        &mut self,
        target: Option<NodeId>,
        modality: FocusModality,
        is_text_entry: bool,
    ) -> &[NodeId] {
        self.set_focus_ex_with(target, modality, is_text_entry, |_| None)
    }

    /// Moves focus to `target` under `modality` (zero-alloc steady state).
    /// Attempting to focus a disabled node is ignored without disturbing existing focus.
    #[inline]
    pub fn set_focus(&mut self, target: Option<NodeId>, modality: FocusModality) -> &[NodeId] {
        self.set_focus_ex(target, modality, false)
    }

    /// Clears focus from the currently focused node.
    #[inline]
    pub fn blur(&mut self) -> &[NodeId] {
        self.set_focus(None, self.focus_modality)
    }
}
