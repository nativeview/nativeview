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

#[cfg(feature = "origins")]
mod dev_registry;
pub mod focus;
#[cfg(feature = "overlays")]
pub mod hover_corridor;
#[cfg(feature = "overlays")]
pub mod hover_intent;
pub mod id;
pub mod overlay;
#[cfg(feature = "overlays")]
pub mod positioning;
pub mod presentation;
pub mod pressable;
pub mod typeahead;
pub mod widgets;

#[cfg(feature = "origins")]
pub use dev_registry::register_dev_components;
pub use focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusScope, FocusScopeProvider,
    FocusTrap, FocusTrapAction, FocusableEntry, Orientation, RovingFocus,
};
#[cfg(feature = "overlays")]
pub use hover_corridor::{
    layout_to_rect, CorridorConfig, CorridorDecision, HoverCorridor, HoverCorridorController,
    PointerSample, DEFAULT_CORRIDOR_BUFFER_PX, DEFAULT_CORRIDOR_DWELL_MS,
    DEFAULT_CORRIDOR_PEN_SLOP_PX, DEFAULT_CORRIDOR_SLOP_PX,
};
#[cfg(feature = "overlays")]
pub use hover_intent::{
    provide_hover_intent_group, provide_hover_intent_group_for, use_hover_intent,
    use_hover_intent_group, use_hover_intent_with_kind, HoverGroupState, HoverIntent,
    HoverIntentAction, HoverIntentController, HoverIntentGroup, HoverIntentGroupConfig,
    HoverIntentKind, HoverOpenKind, WarmGroupSnapshot,
};
pub use id::use_instance_id;
pub use overlay::{overlay_modifiers, use_close_latch, use_close_latch_with, CloseLatch};
#[cfg(feature = "overlays")]
pub use positioning::{
    compute_overlay_position, point_in_buffered_safe_polygon, point_in_safe_polygon, Alignment,
    ComputedPosition, Placement, Point, PositionOptions, Rect, Side, Size, Viewport,
};
pub use presentation::{
    leaf_presentation, native_leaf_when, use_leaf_presentation_mode, use_overlay_presentation,
    use_presentation_mode, use_presentation_policy, PresentationCaps, PresentationMatch,
    PresentationMode, PresentationPolicy, PresentationPolicyProvider, PresentationRule,
    MAX_PRESENTATION_RULES,
};
pub use pressable::{
    is_activation_key, is_space_key, matches_activation_keys, PressActivationKeys,
};
#[cfg(feature = "button")]
pub use pressable::Pressable;
pub use typeahead::{TypeaheadBuffer, DEFAULT_TYPEAHEAD_TIMEOUT_MS};
pub use widgets::forms::{combobox, dropzone, field};
#[cfg(all(feature = "button", feature = "text-input"))]
pub use widgets::forms::{number_field, tag_input};
#[cfg(feature = "text-input")]
pub use widgets::forms::pin_input;
#[cfg(feature = "context-menu")]
pub use widgets::overlays::context_menu;
#[cfg(feature = "button")]
pub use widgets::overlays::toast;
pub use widgets::selection_area::{
    use_selection_controller, SelectableParagraph, SelectionArea, SelectionController,
    SelectionHandle, SelectionPoint, SelectionRange,
};
pub use widgets::rotary_dial::{
    use_rotary_dial, RotaryDialKeyAction, RotaryDialMapping, RotaryDialSnapshot,
    DEFAULT_DIAL_START_ANGLE_RAD, DEFAULT_DIAL_SWEEP_ANGLE_RAD,
};
pub use widgets::{rotary_dial, selection_area, slider};
#[cfg(feature = "overlays")]
pub use widgets::{hover_card, tooltip};
#[cfg(feature = "button")]
pub use widgets::{
    accordion, collapsible, dialog, menu, popover, radio_group, select, sheet, switch, tabs,
};
#[cfg(feature = "button")]
pub use widgets::sheet::{
    use_sheet_presenter, DragHandoff, PresenterEffectConfig, PresenterTransform, SheetConfig,
    SheetDetent, SheetEdge, SheetHost, SheetLifecycleState, SheetPresenter, SheetPresenterContext,
    SheetPresenterState, SheetSide, SheetSnapOutcome, SheetState, SheetToken,
};
#[cfg(feature = "checkbox")]
pub use widgets::checkbox;
