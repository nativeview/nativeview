//! Unstyled, accessible, compound Radix/Base-UI-style headless UI primitives
//! (`nativeview-primitives`).
//!
//! Every primitive owns ARIA roles/relations, keyboard navigation, focus management, overlay
//! close-request routing, `data-slot` attributes, and native semantic tables (`nv.pressable`,
//! `Overlay`) with **zero visual opinions**.
//!
//! Both `nativeview-ui` (styled `recipe!`-driven design system) and `nv add` copy-in components
//! compose directly over `nativeview-primitives`.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod focus;
pub mod id;
pub mod overlay;
#[cfg(feature = "overlays")]
pub mod positioning;
pub mod presentation;
pub mod pressable;
pub mod typeahead;
pub mod widgets;

pub use focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusScope, FocusScopeProvider,
    FocusTrap, FocusTrapAction, FocusableEntry, Orientation, RovingFocus,
};
pub use id::use_instance_id;
pub use overlay::{overlay_modifiers, use_close_latch, use_close_latch_with, CloseLatch};
#[cfg(feature = "overlays")]
pub use positioning::{
    compute_overlay_position, point_in_safe_polygon, Alignment, ComputedPosition, Placement, Point,
    PositionOptions, Rect, Side, Size, Viewport,
};
pub use presentation::{
    use_presentation_mode, use_presentation_policy, PresentationCaps, PresentationMatch,
    PresentationMode, PresentationPolicy, PresentationPolicyProvider, PresentationRule,
    MAX_PRESENTATION_RULES,
};
pub use pressable::{
    is_activation_key, is_space_key, matches_activation_keys, PressActivationKeys, Pressable,
};
pub use typeahead::{TypeaheadBuffer, DEFAULT_TYPEAHEAD_TIMEOUT_MS};
pub use widgets::forms::{combobox, dropzone, field, number_field, pin_input, tag_input};
pub use widgets::overlays::{context_menu, toast};
pub use widgets::selection_area::{
    use_selection_controller, SelectableParagraph, SelectionArea, SelectionController,
    SelectionHandle, SelectionPoint, SelectionRange,
};
pub use widgets::{
    accordion, checkbox, collapsible, dialog, hover_card, menu, popover, radio_group, select,
    selection_area, sheet, slider, switch, tabs, tooltip,
};
