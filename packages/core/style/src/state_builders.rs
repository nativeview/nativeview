//! Interactive, semantic, and ancestor-group pseudo-state style builders on [`TypedStyle`].
//!
//! All state rules share one `Option<Arc<Vec<PendingStateRule>>>` updated copy-on-write via
//! `Arc::make_mut` so builder chains avoid extra `Arc` allocations and reactive clones stay
//! zero-alloc.

use std::sync::Arc;

use nativeview_tables::interaction::InteractionState;

use crate::pending_patch::{PendingStateRule, PendingStylePatch};
use crate::TypedStyle;

macro_rules! state_rule_builders {
    ($(
        $(#[$doc:meta])*
        $name:ident, $with_name:ident => $state:expr;
    )+) => {
        impl TypedStyle {
            $(
                $(#[$doc])*
                #[inline]
                pub fn $name(self, patch: impl Into<PendingStylePatch>) -> Self {
                    self.on_state($state, patch)
                }

                #[doc = concat!("Fluent closure builder counterpart to [`Self::", stringify!($name), "`].")]
                #[inline]
                pub fn $with_name(
                    self,
                    build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
                ) -> Self {
                    self.on_state_with($state, build)
                }
            )+
        }
    };
}

impl TypedStyle {
    /// Marks this node as a `group` ancestor for descendant `group-*` state rules (`.group`).
    pub fn group(mut self) -> Self {
        self.extra_mut().is_group = Some(true);
        self
    }

    /// Explicitly sets whether this node acts as a `group` ancestor (`Interaction::is_group`).
    pub fn is_group(mut self, group: bool) -> Self {
        self.extra_mut().is_group = Some(group);
        self
    }

    /// Attaches a style patch activated while interaction `state` holds.
    pub fn on_state(
        mut self,
        state: InteractionState,
        patch: impl Into<PendingStylePatch>,
    ) -> Self {
        self.enable_rules_hook();
        let rules = self
            .extra_mut()
            .state_rules
            .get_or_insert_with(|| Arc::new(Vec::new()));
        Arc::make_mut(rules).push(PendingStateRule {
            state,
            patch: patch.into(),
        });
        self
    }

    /// Fluent builder variant of [`Self::on_state`].
    #[inline]
    pub fn on_state_with(
        self,
        state: InteractionState,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state(state, build(PendingStylePatch::new()))
    }

    /// Alias for [`Self::on_drag_over`].
    #[inline]
    pub fn drag_over(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_drag_over(patch)
    }

    /// Alias for [`Self::on_drag_over_with`].
    #[inline]
    pub fn drag_over_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_drag_over_with(build)
    }
}

state_rule_builders! {
    /// Attaches a `:hover` state patch.
    on_hover, on_hover_with => InteractionState::HOVER;
    /// Attaches an `:active` state patch.
    on_active, on_active_with => InteractionState::ACTIVE;
    /// Attaches a `:focus` state patch.
    on_focus, on_focus_with => InteractionState::FOCUS;
    /// Attaches a `:focus-visible` state patch.
    on_focus_visible, on_focus_visible_with => InteractionState::FOCUS_VISIBLE;
    /// Attaches a `:focus-within` state patch (active while self or any descendant holds focus).
    on_focus_within, on_focus_within_with => InteractionState::FOCUS_WITHIN;
    /// Attaches a `:disabled` state patch.
    on_disabled, on_disabled_with => InteractionState::DISABLED;
    /// Attaches a `:drag-over` drop-target state patch.
    on_drag_over, on_drag_over_with => InteractionState::DRAG_OVER;

    /// Attaches a `checked:` semantic state patch (`aria-checked="true"`).
    on_checked, on_checked_with => InteractionState::CHECKED;
    /// Attaches an `indeterminate:` semantic state patch (`aria-checked="mixed"`).
    on_indeterminate, on_indeterminate_with => InteractionState::INDETERMINATE;
    /// Attaches a `selected:` semantic state patch (`aria-selected="true"`).
    on_selected, on_selected_with => InteractionState::SELECTED;
    /// Attaches an `open:` semantic state patch (`aria-expanded="true"`).
    on_open, on_open_with => InteractionState::OPEN;
    /// Attaches an `invalid:` semantic state patch (`aria-invalid="true"`).
    on_invalid, on_invalid_with => InteractionState::INVALID;
    /// Attaches a `read-only:` semantic state patch (`aria-readonly="true"`).
    on_read_only, on_read_only_with => InteractionState::READ_ONLY;

    /// Attaches a `group-hover:` ancestor state patch.
    on_group_hover, on_group_hover_with => InteractionState::GROUP_HOVER;
    /// Attaches a `group-focus:` ancestor state patch.
    on_group_focus, on_group_focus_with => InteractionState::GROUP_FOCUS;
    /// Attaches a `group-focus-visible:` ancestor state patch.
    on_group_focus_visible, on_group_focus_visible_with => InteractionState::GROUP_FOCUS_VISIBLE;
    /// Attaches a `group-focus-within:` ancestor state patch.
    on_group_focus_within, on_group_focus_within_with => InteractionState::GROUP_FOCUS_WITHIN;
    /// Attaches a `group-active:` ancestor state patch.
    on_group_active, on_group_active_with => InteractionState::GROUP_ACTIVE;
    /// Attaches a `group-open:` ancestor state patch.
    on_group_open, on_group_open_with => InteractionState::GROUP_OPEN;
    /// Attaches a `group-disabled:` ancestor state patch.
    on_group_disabled, on_group_disabled_with => InteractionState::GROUP_DISABLED;
}
