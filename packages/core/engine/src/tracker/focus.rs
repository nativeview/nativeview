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

    /// Moves focus to `target` under `modality` with explicit `is_text_entry` classification
    /// (zero-alloc steady state). Attempting to focus a disabled node is ignored.
    pub fn set_focus_ex(
        &mut self,
        target: Option<NodeId>,
        modality: FocusModality,
        is_text_entry: bool,
    ) -> &[NodeId] {
        if let Some(id) = target
            && self.disabled.contains(&id)
        {
            self.prev_dirty_scratch.clear();
            return &self.prev_dirty_scratch;
        }
        self.record_input_modality(modality);
        self.candidate_scratch.clear();
        if let Some(prev) = self.focused {
            self.push_candidate_id(prev);
        }
        if let Some(next) = target {
            self.push_candidate_id(next);
        }
        let changed = self.focused != target;
        self.focused = target;
        self.focus_modality = modality;
        self.focused_is_text_entry = target.is_some() && is_text_entry;
        if changed && (modality != FocusModality::Pointer || target != Some(self.click.target)) {
            self.reset_click_count();
        }
        self.finalize_dirty()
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
