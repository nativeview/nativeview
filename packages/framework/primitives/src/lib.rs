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

pub mod craft;
#[cfg(feature = "origins")]
mod dev_registry;
mod direction;
pub mod dnd;
pub mod focus;
#[cfg(feature = "overlays")]
pub mod hover_corridor;
#[cfg(feature = "overlays")]
pub mod hover_intent;
pub mod id;
pub mod into_view;
pub mod overlay;
#[cfg(feature = "overlays")]
pub mod overlay_motion;
pub mod pan;
#[cfg(feature = "overlays")]
pub mod positioning;
pub mod pointer_near;
pub mod presentation;
pub mod pressable;
pub mod scroll_affordance;
pub mod split_divider;
mod task_slot;
pub mod typeahead;
pub mod visually_hidden;
pub mod widgets;

pub use craft::{
    BadgeAnchorOffset, BadgeCorner, BadgePlacementConfig, BlurEdgeSide, BlurSwapConfig,
    BlurSwapSample, BlurSwapState, ButtonToInputConfig, ButtonToInputState, CivilDate,
    CivilWeekday, CollapseCardHandle, CollapseCardPhase, CollapseCardState, ComposerEnterAction,
    ComposerEnterMode, ControlCursorRole, CursorPolicy, DEFAULT_MARQUEE_SPEED_PX_PER_SEC,
    DateLocale, ErrorLivePoliteness, ErrorPlacement, FSI, FontCapMetrics, GraphemeIter,
    HexSegmentIter, HexTextSegment, HexTokenIter, HexTokenSpan, IconShapeKind, InlineEditAction,
    InlineEditBlurBehavior, InlineEditHandle, InlineEditState, LRI, LogoDimensions,
    LogoOpticalConfig, MAX_PROGRESSIVE_BLUR_BANDS, MarqueeController, MaxLengthGuard,
    MaxLengthOutcome, MiddleTruncateConfig,
    MiddleTruncateParts, MorphFrame, MorphPhase, NaturalDateKind, NaturalDateMatch, OpticalOffset,
    PDI, ParsedHexColor, PasteEntry, PasteIntentController, PasteIntentKind, PasteInterceptOutcome,
    PasteWithIntentHandle, PlaceholderFieldKind, ProgressiveBlurBand, ProgressiveBlurConfig,
    ProgressiveBlurLayout, PullDecision, PullPhase, PullToRefreshConfig, PullToRefreshHandle,
    PullToRefreshState, RefreshId, RefreshSnapshot, RefreshUndoStore, ResolvedLogoBox,
    ScrollLandmarkAction, ScrollLandmarkConfig, ScrollLandmarkHandle, ScrollLandmarkMode,
    ScrollLandmarkState, SmartReplaceResult, SmartTransformConfig, StructuredError, SubmitAttempt,
    SubmitFlightGuard, SubmitFlightHandle, SubmitShakeConfig, SubmitShakeState, SubmitTicket,
    TextBoxTrimAdjustment, TextBoxTrimMode, UrlIntentSlice, apply_smart_transforms,
    civil_from_days, compute_badge_anchor, compute_logo_optical_size,
    compute_progressive_blur_bands, compute_text_box_trim, contrast_safe_swatch_border,
    contrast_safe_swatch_border_with_tokens, days_from_civil, days_in_month,
    derive_name_placeholder, detect_pasted_url, detect_smart_transform, end_of_week_for,
    format_middle_truncated, grapheme_count, icon_button_padding_asymmetry, icon_optical_offset,
    is_composing_event, is_composing_flags, is_composing_key, is_inside_fenced_code_block,
    is_inside_inline_code, is_leap_year, is_secret_field_key, middle_truncate_parts,
    middle_truncate_to_width, next_grapheme_end, normalize_cut, normalize_paste, parse_hex_color,
    parse_natural_date, parse_natural_date_with_week_start, progressive_blur_velocity_scale,
    provide_cursor_policy, resolve_composer_enter, scan_hex_color_tokens, should_allow_pull,
    should_handle_enter, split_hex_color_segments, start_of_week_for, text_box_trim_style,
    use_collapse_card, use_cursor_policy, use_inline_edit, use_marquee, use_paste_with_intent,
    use_pull_to_refresh,
    use_scroll_landmark, use_submit_flight_guard, write_error_announcement,
    write_middle_truncated_into,
};
#[cfg(feature = "origins")]
pub use dev_registry::register_dev_components;
pub use dnd::{
    ActivationDecision, ActivationPhase, AutoScrollConfig, CollisionAlgorithm, CollisionDetector,
    CollisionHit, CollisionTarget, ContainerDescriptor, DEFAULT_AUTO_SCROLL_EDGE_PX,
    DEFAULT_AUTO_SCROLL_EXPONENT, DEFAULT_AUTO_SCROLL_MAX_SPEED, DEFAULT_DROP_FADE_MS,
    DEFAULT_HOVER_EXPAND_DELAY_MS, DEFAULT_LIFT_SCALE, DEFAULT_MAX_TILT_DEG,
    DEFAULT_POINTER_ACTIVATION_DISTANCE_PX, DEFAULT_TOUCH_LONG_PRESS_MS,
    DEFAULT_TOUCH_MOVE_TOLERANCE_PX, DefaultDndAnnouncements, DndAnnouncementKind,
    DndAnnouncements, DndAxis, DndContainerId, DndEvent, DndItemId, DndKeyCommand, DndPoint,
    DndRect, DndTickOutcome, DragDropConfig, DragDropCoordinator, DragDropEngine, DragInputMode,
    DragOverlayPose, DropAnimationKind, DropPosition, DropZoneConfig, HoverExpandState,
    ItemDescriptor, PointerActivationConfig, PointerActivator, ScrollContainerState, ScrollStep,
    SortableItemContext, compute_auto_scroll_velocity, compute_nested_auto_scroll,
    detect_collision, dnd_gesture_spec, parse_dnd_key, provide_dnd_coordinator, reorder_vec,
    resolve_drop_position, resolve_insertion_index, transfer_item, try_use_dnd_coordinator,
    use_dnd_coordinator, use_sortable_item,
};
pub use focus::{
    FocusScope, FocusScopeProvider, FocusTrap, FocusTrapAction, FocusableEntry, LiveFocusTrapSync,
    Orientation, RovingFocus, current_focused_id, notify_focus_scope, notify_focus_scope_restored,
    use_focus_scope, validate_return_focus,
};
#[cfg(feature = "overlays")]
pub use hover_corridor::{
    CorridorConfig, CorridorDecision, DEFAULT_CORRIDOR_BUFFER_PX, DEFAULT_CORRIDOR_DWELL_MS,
    DEFAULT_CORRIDOR_PEN_SLOP_PX, DEFAULT_CORRIDOR_SLOP_PX, HoverCorridor, HoverCorridorController,
    PointerSample, layout_to_rect,
};
#[cfg(feature = "overlays")]
pub use hover_intent::{
    FOCUS_RETURN_SUPPRESS_MS, HoverGroupState, HoverIntent, HoverIntentAction,
    HoverIntentController, HoverIntentGroup, HoverIntentGroupConfig, HoverIntentKind,
    HoverOpenKind, WarmGroupSnapshot, clear_focus_return_suppression,
    is_focus_return_suppressed_at, provide_hover_intent_group, provide_hover_intent_group_for,
    suppress_focus_return, suppress_focus_return_ms, use_hover_intent, use_hover_intent_group,
    use_hover_intent_with_kind,
};
pub use id::use_instance_id;
pub use pointer_near::{PointerNear, use_pointer_near};
pub use into_view::{
    DEFAULT_SCROLL_INTO_VIEW_DURATION_MS, MAX_SCROLL_ANCESTORS, RevealAlign, ScrollAncestorMetric,
    ScrollIntoViewBehavior, ScrollIntoViewContainer, ScrollIntoViewController, ScrollIntoViewItem,
    ScrollIntoViewOptions, ScrollIntoViewStep, compute_scroll_into_view_plan,
    scroll_into_view_in_cx, use_roving_scroll_into_view, use_scroll_into_view,
    use_scroll_into_view_controller,
};
pub use overlay::{CloseLatch, overlay_modifiers, use_close_latch, use_close_latch_with};
#[cfg(feature = "overlays")]
pub use overlay_motion::{
    AdaptiveDurationMode, AdaptiveDurationSpec, MemoryVisitStore, MotionPreference,
    OverlayDurations, OverlayGeometry, OverlayMotionConfig, OverlayMotionFrame,
    OverlayMotionHandle, OverlayMotionOptions, OverlayMotionPhase, OverlayMotionState,
    OverlayPlacementContext, VisitCounterStore, VisitDecay, VisitDecayContext, VisitDecayPolicy,
    VisitDecaySpec, overlay_entry_offset, overlay_transform_origin,
    provide_overlay_motion_adaptive, provide_overlay_motion_fixed, provide_overlay_placement,
    provide_visit_decay, resolve_overlay_durations, resolve_physical_placement,
    resolve_visit_surface, use_overlay_motion, use_overlay_motion_adaptive,
    use_overlay_motion_with, use_overlay_motion_with_morph, use_overlay_placement, use_visit_decay,
};
#[cfg(feature = "overlays")]
pub use positioning::{
    Alignment, ComputedPosition, Placement, Point, PositionOptions, Rect, Side, Size, Viewport,
    compute_overlay_position, point_in_buffered_safe_polygon, point_in_safe_polygon,
};
pub use presentation::{
    MAX_PRESENTATION_RULES, PresentationCaps, PresentationMatch, PresentationMode,
    PresentationPolicy, PresentationPolicyProvider, PresentationRule, leaf_presentation,
    native_leaf_when, provide_reactive_signal, provide_reactive_signal_dedup,
    use_leaf_presentation_mode, use_overlay_presentation, use_presentation_mode,
    use_presentation_policy,
};
pub use pan::{PanEvent, PanNodeExt, PanPhase};
#[cfg(feature = "button")]
pub use pressable::Pressable;
pub use pressable::{
    ActivationLock, ActivationLockGuard, ControlCursorPolicy, ControlCursorPolicyProvider,
    DISABLED_SHAKE_DURATION_MS, IME_PROCESS_KEY_CODE, PressActivationKeys,
    disabled_shake_offset_px, is_activation_key, is_ime_composition_event, is_space_key,
    matches_activation_keys, try_use_control_cursor_policy, use_activation_lock,
    use_control_cursor_policy,
};
pub use scroll_affordance::{DEFAULT_SCROLL_DRAG_SLOP_PX, ScrollAffordance};
pub use split_divider::{
    DEFAULT_SNAP_TOLERANCE_PX, DEFAULT_SPLIT_DETENTS, ResizeSteps, SplitDividerOptions, SplitHost, SplitKey,
    SplitMetrics, SplitPlace, SplitSide, cancel_split_drag, split_detents, split_divider, split_divider_style,
};
pub use typeahead::{DEFAULT_TYPEAHEAD_TIMEOUT_MS, TypeaheadBuffer};
pub use visually_hidden::{VisuallyHidden, live_region, visually_hidden_style};
#[cfg(feature = "checkbox")]
pub use widgets::checkbox;
pub use widgets::choice_group::{
    ChoiceActivation, ChoiceGroupConfig, ChoiceGroupContext, ChoiceItemContext, ChoiceRole,
    ChoiceSelectionMode, activate_single_value, choice_nav_index, choice_nav_index_any_axis,
    choice_tab_stop, collect_live_choice_items, first_enabled_index, last_enabled_index,
    step_enabled_index, toggle_choice_value, use_choice_group, use_choice_item_selected,
    use_choice_item_value,
};
pub use widgets::command_palette::{
    COMMAND_PALETTE_PAGE_STEP, CommandItem, CommandPaletteAction, CommandPaletteState, fuzzy_score,
};
pub use widgets::data_table::{
    ActiveCellEdit, CellEditCommitOutcome, CellEditCommitRequest, CellEditKeyAction, CellEditPhase,
    CellEditState, ColumnManager, ColumnReorderKeyAction, ColumnSpec, CsvDelimiter,
    CsvExportOptions, CsvLineEnding, DEFAULT_CARD_BREAKPOINT_PX, DEFAULT_CARD_HYSTERESIS_PX,
    DEFAULT_COLUMN_WIDTH_PX, DEFAULT_MAX_COLUMN_WIDTH_PX, DEFAULT_MAX_SORT_KEYS,
    DEFAULT_MIN_COLUMN_WIDTH_PX, DEFAULT_MIN_SCROLL_THUMB_PX, DEFAULT_ROW_DRAG_SLOP_PX,
    DataTableState, FacetDef, FacetFilterEngine, FormulaGuard, HierarchyKeyAction, HierarchyNode,
    HierarchyProjection, HierarchyTree, MultiSortState, ProjectedRow, ResponsiveSwitchState,
    RowDragPayload, RowDragTracker, RowHoverState, RowKind, RowSelectionState, SelectAllState,
    SortDirection, SortKey, TableLayoutMode, TopScrollbarMetrics, encode_delimited_cells,
    export_csv, needs_formula_neutralization, parse_delimited_cells, sanitize_csv_cell,
};
pub use widgets::emoji_picker::{
    DEFAULT_EMOJI_COLUMNS, DEFAULT_MAX_RECENT_EMOJIS, EMOJI_CATALOG, EmojiCategory, EmojiEntry,
    EmojiPickerAction, EmojiPickerHandle, EmojiPickerState, SkinTone, apply_skin_tone,
    find_emoji_by_glyph, find_emoji_by_shortcode, find_emoji_index_by_shortcode, use_emoji_picker,
};
#[cfg(feature = "text-input")]
pub use widgets::forms::pin_input;
pub use widgets::forms::input_mask::{
    InputMaskHandle, InputMaskState, MaskEditResult, MaskPattern, MaskSelection, MaskSlotKind,
    MaskToken, MaskValidationState, byte_to_char, char_to_byte, use_input_mask,
};
pub use widgets::forms::{combobox, dropzone, field, input_mask};
#[cfg(all(feature = "button", feature = "text-input"))]
pub use widgets::forms::{number_field, tag_input};
pub use widgets::glide::{
    DEFAULT_GLIDE_FADE_MS, DEFAULT_GLIDE_LEAVE_GRACE_MS, DEFAULT_GLIDE_WARM_WINDOW_MS, GlideFit,
    GlideGroupContext, GlideMotion, GlidePhase, GlideSnapshot, GlideSource, GlideTrackState,
    GlideTransitionKind, glide_anchor_name, glide_target_mod, is_glide_hover_pointer,
    resolve_glide_source, use_glide_group, write_glide_anchor_name,
};
#[cfg(feature = "context-menu")]
pub use widgets::overlays::context_menu;
#[cfg(feature = "button")]
pub use widgets::overlays::toast;
pub use widgets::rotary_dial::{
    DEFAULT_DIAL_START_ANGLE_RAD, DEFAULT_DIAL_SWEEP_ANGLE_RAD, RotaryDialKeyAction,
    RotaryDialMapping, RotaryDialSnapshot, use_rotary_dial,
};
pub use widgets::selection_area::{
    ClipboardExchangeHandle, DragGranularity, FindInPageController, FindInPageHandle, FindMatch,
    FindScrollTarget, SelectableParagraph, SelectionArea, SelectionController, SelectionHandle,
    SelectionPoint, SelectionRange, provide_clipboard_exchange, use_clipboard_exchange,
    use_find_in_page, use_selection_controller,
};
#[cfg(feature = "button")]
pub use widgets::sheet::{
    DragHandoff, PresenterEffectConfig, PresenterTransform, SheetConfig, SheetDetent, SheetEdge,
    SheetHost, SheetLifecycleState, SheetObstructionContext, SheetObstructionProvider,
    SheetPresenter, SheetPresenterContext, SheetPresenterState, SheetSide, SheetSnapOutcome,
    SheetState, SheetToken, use_sheet_obstruction_height, use_sheet_presenter,
};
pub use widgets::sidebar::{
    MAX_SIDEBAR_DEPTH, SidebarCollapseBehavior, SidebarEntry, SidebarKeyAction,
    SidebarKeyActionRef, SidebarMode, SidebarState,
};
#[cfg(feature = "button")]
pub use widgets::sidebar::{SidebarContext, use_sidebar, use_sidebar_depth};
pub use widgets::slider::{
    SliderKeyStep, SliderRange, SliderSnapshot, apply_fluid_stretch_transform, parse_slider_key,
    pick_range_thumb, slider_axis_norm, slider_detent_index, slider_invert_axis,
    slider_touch_action, step_by_ticks, use_slider, use_slider_ratio,
};
pub use widgets::swipe_reveal::{SwipeReveal, SwipeRevealState, use_swipe_reveal};
#[cfg(feature = "button")]
pub use widgets::{
    accordion, collapsible, dialog, menu, popover, radio_group, select, sheet, switch, tabs,
};
pub use widgets::wizard::{
    StepStatus, ValidationTicket, WizardDirection, WizardHandle, WizardMode, WizardState,
    WizardStep, WizardValidationResult, use_wizard,
};
pub use widgets::{
    choice_group, command_palette, data_table, emoji_picker, glide, html_data_attrs_mod,
    rotary_dial, selection_area, sidebar, slider, wizard,
};
#[cfg(feature = "overlays")]
pub use widgets::{hover_card, tooltip};
