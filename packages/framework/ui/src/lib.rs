//! Accessible, themeable, zero-external-CSS UI component library (`nativeview-ui`) built directly
//! on `nativeview-view`, `nativeview-reactive`, `nativeview-style`, and `nativeview-interop`.
//!
//! `nativeview-ui` provides the ready-to-use design system, accessible components, headless state
//! machines, focus management, keyboard shortcuts, and form controllers re-exported by the
//! `nativeview` umbrella crate. Every component derives its colors, typography, spacing, and
//! motion from compile-time OKLCH [`Theme`] presets verified against WCAG 2.1 and APCA contrast
//! contracts.
//!
//! ![NativeView UI theme tokens and component showcase](https://nativeview.org/assets/docs/ui-theme-showcase.svg)
//!
//! # Quick Start
//!
//! Wrap your root view in [`ThemeProvider`], read active tokens anywhere with [`use_theme`], and
//! compose accessible components such as [`Card`], [`Form`], `FormField`, `FormSubmitButton`,
//! and `Button`:
//!
//! ```rust
//! # #[cfg(all(feature = "button", feature = "text-input"))]
//! # fn main() {
//! use nativeview_reactive::Signal;
//! use nativeview_ui::{
//!     use_theme, Button, ButtonVariant, Card, CardVariant, Form, FormField, FormSubmitButton,
//!     Row, Theme, ThemeProvider,
//! };
//! use nativeview_view::{view, IntoAnyView, Text};
//!
//! fn profile_card() -> impl nativeview_view::View {
//!     let dark = Signal::new(true);
//!
//!     view! {
//!         ThemeProvider(theme: move || if dark.get() { Theme::DARK } else { Theme::LIGHT }) {
//!             Card(variant: CardVariant::Elevated) {
//!                 Text(move || {
//!                     let theme = use_theme();
//!                     if theme.is_dark() { "Profile (Dark)" } else { "Profile (Light)" }
//!                 })
//!                 Form(on_submit: move |_payload| {}) {
//!                     FormField(name: "email", label: "Work email", placeholder: "ada@nativeview.org")
//!                     Row {
//!                         FormSubmitButton(variant: ButtonVariant::Primary) { "Save profile" }
//!                         Button(
//!                             variant: ButtonVariant::Ghost,
//!                             on_press: move |()| dark.set(!dark.get()),
//!                         ) {
//!                             "Toggle theme"
//!                         }
//!                     }
//!                 }
//!             }
//!         }
//!     }
//! }
//! # use nativeview_abi::{FrameId, SurfaceId};
//! # use nativeview_backend_headless::HeadlessBackend;
//! # use nativeview_view::ReactiveSurface;
//! # let mut surface = ReactiveSurface::new(SurfaceId::ROOT, profile_card);
//! # let mut headless = HeadlessBackend::new();
//! # surface.commit_to(FrameId(1), &mut headless).unwrap();
//! # assert!(surface.store().live_nodes().count() > 0);
//! # }
//! # #[cfg(not(all(feature = "button", feature = "text-input")))]
//! # fn main() {}
//! ```
//!
//! # Customizing Themes & Headless Forms
//!
//! [`Theme`] is `Copy` and generated in `const fn` OKLCH math, so deriving custom accents,
//! densities, or Dynamic Type scales performs zero heap allocations:
//!
//! ```rust
//! use nativeview_ui::{Accent, Appearance, FormState, Skin, ThemeConfig, ThemeMode, UiDensity};
//!
//! let mut cfg = ThemeConfig::new(Skin::Precision);
//! cfg.mode = ThemeMode::Dark;
//! cfg.accent = Some(Accent::CYAN);
//! cfg.density = UiDensity::Compact;
//!
//! let theme = cfg.resolve(Appearance::LIGHT);
//! assert!(theme.is_dark());
//!
//! let mut form = FormState::new();
//! form.register_field("name", String::new())
//!     .with_validator(|s| (!s.is_empty()).then_some(()).ok_or_else(|| "Name is required".into()));
//! assert!(!form.submit());
//! assert_eq!(form.visible_error("name"), Some("Name is required"));
//! ```
//!
//! # Feature Flags
//!
//! All optional widget crates are strictly opt-in behind individual features (e.g. `button`,
//! `text-input`, `icons`, `linking`, `shortcuts`, `checkbox`, `toggle`, `select`, `slider`,
//! `stepper`, `segmented-control`, `progress`, `date-picker`, `date-text`,
//! `time-picker`, `color-picker`, `charts`, `gauge`, `dial`, `svg`, `image`, `adaptive-paint`,
//! `haptics`, `context-menu`) and ergonomic group features. Core theming, layout (`Theme`,
//! `ThemeProvider`, `UiProvider`, `Card`, `Stack`, `Row`, `Col`, `Table`, `SplitPane`,
//! `FormState`, `Form`) work even with `--no-default-features`.
//!
//! | Feature | Default | Description |
//! | --- | --- | --- |
//! | `core-controls` | Yes | Everyday interactive controls: `button`, `text-input`, `icons`, `linking`, and `shortcuts` |
//! | `web-html` | Yes | Semantic HTML5 `<form>`, `<dialog>`, `<details>`, `<table>`, and `popover` attributes on Web |
//! | `web-dom` | Yes | Browser DOM bindings (`wasm-bindgen`, `web-sys`) on `wasm32`; disable for non-browser WASM guests |
//! | `forms` | No | Form controls: `checkbox`, `toggle`, `select`, `slider`, `stepper`, `segmented-control`, `progress` |
//! | `pickers` | No | Native date, time, live date-text, and color pickers: `date-picker`, `date-text`, `time-picker`, `color-picker` |
//! | `data-viz` | No | Data visualization & vector graphics: `charts`, `gauge`, `dial`, `svg` |
//! | `media` | No | Images, adaptive OS paint colors, and declarative haptics: `image`, `adaptive-paint`, `haptics` |
//! | `virtual-list` | No | Re-exports `nativeview-virtual-list` (`VirtualList`, `VirtualGrid`, `VirtualMasonry`, `VirtualGrid2D`, `SliverScrollView`, `FenwickSizeTree`) and enables virtualized `DataGrid`, `TreeView`, `CodeEditor`, and (with `overlays` + `text-input`) `CommandPalette` |
//! | `overlays` | No | Top-layer dialogs, sheets, popovers, dropdowns, context menus, tooltips, toasts, select, date pickers, and (with `text-input`) `Combobox` |
//! | `motion` | No | Spring-driven disclosure and accordion components |
//! | `all-widgets` | No | Enables all widget groups (`core-controls`, `forms`, `pickers`, `data-viz`, `media`) plus `virtual-list`, `overlays`, `motion`, and `web-html` |
//! | `spatial-focus` | No | Re-exports 2D geometric TV/D-pad spatial focus navigation from `nativeview-tv` |
//!
//! # Architecture & Key Modules
//!
//! - [`theme`] — Compile-time OKLCH design tokens ([`Theme`], [`ThemeConfig`], [`ThemeProvider`],
//!   [`use_theme`], [`Accent`], [`Polarity`], WCAG & APCA contrast math).
//! - [`components`] — Accessible UI components grouped into layout ([`Stack`], [`Row`], [`Col`],
//!   [`Card`], `TabsRoot`, [`SplitPane`]), inputs (`Button`, `IconButton`, `Input`,
//!   `Checkbox`, `Switch`, `RadioGroup`, [`Slider`], [`RangeSlider`], [`Form`]), primitives
//!   (`Icon`, `Image`, `Link`, `Progress`, `Gauge`, `ChartView`), tables ([`Table`]),
//!   overlays, feedback, selection, date pickers, and virtual lists.
//! - [`form`] — Headless typed [`FormState`], [`FieldState`], [`FormController`], and binary
//!   crash-atomic draft persistence ([`FormDraftStore`]).
//! - [`focus`] — Deterministic [`FocusScope`], [`FocusTrap`], and [`RovingFocus`] keyboard engines.
//! - `shortcuts` (`feature = "shortcuts"`) — Store-backed declarative keyboard shortcuts
//!   (`ShortcutProvider`, `ShortcutScope`, `use_shortcut`, `ShortcutHint`).
//! - [`surface`] — Zero-allocation atomic [`TypedSurfaceStyle`] and [`TypedTextStyle`] helpers on
//!   [`TypedStyle`].
//! - `text_editing` (`feature = "text-input"`) — What every editor on a native text input shares:
//!   selection, undo steps, IME and key guards, input rules, and mentions (`TextEditorState`).
//! - [`undo_redo`] — Bounded, coalescing, transactional [`UndoRedoStack`] and reactive
//!   [`use_undo_redo`] / [`UndoRedoHandle`].
//! - [`audit`] — Rendered-tree WCAG contrast and Forced Colors accessibility audits.
//! - [`prelude`] — Curated re-exports for ergonomic imports in application views.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

#[cfg(feature = "ai")]
pub mod ai;
pub mod audit;
pub mod components;
#[cfg(feature = "origins")]
mod dev_registry;
pub mod focus;
pub mod form;
pub use form::controller as form_controller;
pub use form::draft as form_draft;
#[cfg(feature = "overlays")]
pub mod positioning;
pub mod parts;
pub mod presentation;
pub use nativeview_primitives as primitives;
pub mod provider;
pub mod recipes;
#[cfg(feature = "shortcuts")]
pub mod shortcuts;
#[cfg(feature = "spatial-focus")]
pub mod spatial_focus {
    //! Re-exports the canonical 2D geometric spatial focus engine from `nativeview-tv`.
    pub use nativeview_tv::{
        FocusDirection, FocusOutcome, RemoteAction, RemoteInput, RemoteTimestampUs,
        ScrollAdjustment, ScrollRegion, SpatialFocusEngine, SpatialFocusGroupId, SpatialFocusNode,
        SpatialRect,
    };
}
pub mod surface;
#[cfg(feature = "source-catalog")]
pub mod source;
#[cfg(feature = "text-input")]
pub mod text_editing;
pub mod theme;
pub mod typeahead;
pub mod undo_redo;

pub use presentation::{
    leaf_presentation, native_leaf_when, use_leaf_presentation_mode, use_overlay_presentation,
    use_presentation_mode, use_presentation_policy, PresentationCaps, PresentationMatch,
    PresentationMode, PresentationPolicy, PresentationPolicyProvider, PresentationRule,
    MAX_PRESENTATION_RULES,
};
pub use nativeview_primitives::{
    use_selection_controller, SelectableParagraph, SelectionArea, SelectionController,
    SelectionHandle, SelectionPoint, SelectionRange,
};
pub use provider::UiProvider;
#[cfg(feature = "ai")]
pub use ai::{
    conversation_to_smart_reply_request, should_render_reply_suggestions, use_ai_provider,
    use_reply_suggestions, use_reply_suggestions_with, AiProviderScope, ReplySuggestions,
    ReplySuggestionsState,
};
pub use components::{
    SuggestionBar, SuggestionDisplayMode, SuggestionItem, SuggestionRenderContext,
};
pub use components::{
    compute_inline_diff, compute_line_diff, normalize_sparkline_values, parse_filter_query,
    serialize_filter_query, use_diff_view, use_feed_navigation, use_filter_bar, use_stage_board,
    CollapsedRange, DiffBlock, DiffDocument, DiffHunk, DiffRow, DiffRowKind, DiffStats, DiffView,
    DiffViewHandle, DiffViewMode, DiffViewState, FeedNavAction, FeedNavigationHandle,
    FeedNavigationState, FilterBar, FilterBarHandle, FilterBarState, FilterPreset, FilterToken,
    InlineDiffSegment, LiveFeedBanner, Sparkline, SparklineTone, StageBoard, StageBoardAction,
    StageBoardHandle, StageBoardState, StageCard, StageCardRenderContext, StageColumn, StageCoord,
    StageTone, StatusBucket, StatusLevel, StatusStrip, StatusStripSummary,
};
pub use components::{
    parse_iso_date, use_document_reader, use_facet_rail, use_pagination, use_version_timeline,
    ActiveFilterChip, DocumentReader, DocumentReaderAction, DocumentReaderHandle,
    DocumentReaderState, FacetGroup, FacetOption, FacetRail, FacetRailHandle, FacetRailState,
    OutlineItem, PageSlot, Pagination, PaginationHandle, PaginationState, ReaderBadge, ReaderBlock,
    ReaderBlockRenderContext, RevisionStatus, RevisionStop, VersionTimeline, VersionTimelineAction,
    VersionTimelineHandle, VersionTimelineMode, VersionTimelineState,
};

pub use components::{
    use_infinite_canvas, CanvasCamera, CanvasItem, CanvasItemRenderer, CanvasKeyAction,
    CanvasPoint, CanvasRect, CanvasWheelBehavior, HasCanvasBounds, InfiniteCanvas,
    InfiniteCanvasHandle, InfiniteCanvasState, DEFAULT_KEYBOARD_PAN_STEP,
    DEFAULT_KEYBOARD_ZOOM_FACTOR, DEFAULT_MAX_ZOOM, DEFAULT_MIN_ZOOM,
    DEFAULT_WHEEL_ZOOM_SENSITIVITY,
};
#[cfg(feature = "virtual-list")]
pub use components::CodeEditor;
pub use components::{
    resolve_line_spans, use_code_editor, use_code_editor_with, CodeEditorAction,
    CodeEditorConfig, CodeEditorHandle, CodeEditorState, CodeSelection, CodeSpan, CodeTokenKind,
    LineTokenizer, PieceTable,
};
#[cfg(all(feature = "overlays", feature = "virtual-list", feature = "text-input"))]
pub use components::CommandPalette;
pub use components::{
    fuzzy_score, CommandItem, CommandPaletteAction, CommandPaletteState, COMMAND_PALETTE_PAGE_STEP,
};
#[cfg(feature = "virtual-list")]
pub use components::TreeView;
pub use components::{TreeKeyAction, TreeNode, TreeViewState, VisibleTreeRow};
#[cfg(feature = "virtual-list")]
pub use components::{
    encode_range_csv, encode_range_delimited, encode_range_tsv, parse_csv_grid,
    parse_delimited_grid, parse_tsv_grid, use_data_grid, CellCoord, CellRange, DataGrid,
    DataGridAction, DataGridCellRenderer, DataGridColumn, DataGridHandle, DataGridSort,
    DataGridState, DataGridViewportSlice, DEFAULT_DATA_GRID_COL_WIDTH,
    DEFAULT_DATA_GRID_ROW_HEIGHT, MAX_DATA_GRID_COL_WIDTH, MIN_DATA_GRID_COL_WIDTH,
};
#[cfg(feature = "virtual-list")]
pub use nativeview_virtual_list;
#[cfg(feature = "virtual-list")]
pub use nativeview_virtual_list::{
    sticky_specs_from_indices, use_recycling_state, AnchorConfig, AriaConfig, Axis, InlineDirection,
    EdgeLatchConfig, EdgeThreshold, FenwickSizeTree, Grid2DConfig, Grid2DControllerConfig,
    Grid2DLayout, GridColumns, GridLayout, GridLayoutConfig, InitialAnchor, ItemKey, ItemLoadState,
    ItemType, LinearLayout, LinearLayoutConfig, MasonryLayout, MasonryLayoutConfig,
    MasonryPlacement, MvcpConfig, NavDirection, OverscanConfig, PositioningMode, PrefetchConfig,
    Px16, Px16Sum, RecyclePoolConfig, RecycledSlot, RevealPhase, RowContent, ScrollAlign, ScrollEdge,
    SizeModel, SizeModelConfig, Sliver, SliverController, SliverControllerConfig,
    SliverCoordinator, SliverScrollView, StickToEndConfig, StickyHeaderEngine,
    StickyHeaderPlacement, StickyMode, StickySpec, UserScrollState, ViewabilityConfig,
    ViewabilityEvent, VirtualGrid, VirtualGrid2D, VirtualGrid2DController, VirtualGridController,
    VirtualLayout, VirtualList, VirtualListController, VirtualListControllerConfig, VirtualMasonry,
    VirtualMasonryController, WebAnchorLockConfig,
};
#[cfg(feature = "motion")]
pub use components::{Accordion, AccordionItem, Disclosure, DisclosureSpring};
#[cfg(all(feature = "overlays", feature = "text-input"))]
pub use components::Combobox;
#[cfg(feature = "overlays")]
pub use components::{
    add_days, add_months_clamped, add_years_clamped, civil_from_days, days_from_civil,
    days_in_month, default_combobox_filter, enabled_index_of, end_of_week,
    host_supports_native_docked_sheet, start_of_week, use_sheet_dock, use_sheet_presenter,
    use_toast, BottomSheet, CalendarCell, CalendarMonthGrid, ComboboxAction, ComboboxOption,
    ComboboxState, ContextMenu, DateConstraints, DatePicker, DatePickerAction, DatePickerState,
    DateRange, DateRangeAction, DateRangePicker, DateRangePickerState, DateSegment,
    DateSegmentInput, DateSegmentOrder, Dialog, DisabledDatePredicate, DragHandoff, DropdownMenu,
    HeroTransitionMode, HourCycle, HoverCard, HoverCardGroup, MenuItem, Modal, Popover, PresenterEffectConfig,
    PresenterTransform, RangeEndpoint, SegmentKeyOutcome, Select, SelectAction, SelectState, Sheet,
    SheetCloseKind, SheetConfig, SheetDetent, SheetDock, SheetDockHandle, SheetDockMetrics,
    SheetDockRect, SheetEdge,
    SheetHost, SheetLifecycleState, SheetMorphFrame, SheetPresenter, SheetPresenterContext,
    SheetPresenterState, SheetSnapOutcome, SheetState, SheetToken, IslandToastViewport,
    SheetVariant, TimeOfDay, ToastAction, ToastController, ToastItem,
    ToastLive, ToastMeta, ToastOptions, ToastPresentation, ToastProvider, ToastQueue, ToastSurface,
    ToastVariant, ToastViewport, Tooltip, TooltipGroup, HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS,
    SELECT_PAGE_STEP,
    TOOLTIP_CLOSE_DELAY_MS, TOOLTIP_OPEN_DELAY_MS, WARM_GROUP_WINDOW_MS,
};
pub use components::{
    active_bg, compute_safe_panes, effective_bottom_inset, estimate_text_width,
    export_document_pdf, export_pdf, first_enabled_index, hit_test_drop_zone, hover_bg,
    last_enabled_index, paginate_document, parse_slider_key, pick_range_thumb,
    pressure_to_stroke_width, step_enabled_index, tilt_to_azimuth_altitude,
    use_default_time_travel, use_display_cutout, use_display_feature, use_dock_state,
    use_effective_bottom_inset, use_form_context, use_keyboard_accessory_inset,
    use_keyboard_insets, use_safe_area_insets, use_time_travel, use_titlebar_insets,
    use_tooltip_trigger, use_window_display_cutout, use_window_safe_area_insets,
    use_workbench_state, initials, with_input_states, with_pressable_states, with_subtle_nav_states,
    wrap_text_lines, is_accessory_visible, keyboard_sticky_bottom_offset, AccessoryVisibility,
    AppShell, AttributedText, Avatar, AvatarGroup, Badge, BadgeVariant, Card, CardContent,
    CardDescription, CardFooter, CardHeader, CardTitle, CardVariant, Col, Collapsible,
    CollapsibleTriggerPlacement,
    ComponentWorkbench, ControlAction, DiffSpan, DiffSpanKind, DisplayCutout, DisplayCutoutEdge,
    DisplayCutoutFlags, DisplayCutoutKind, DisplayFeature, DockAction,
    DockGroupId, DockHandle, DockLayout, DockNode, DockPanel, DockPanelRenderer, DockSplitId,
    DockTreeState, DockZone, DocumentBlock, DocumentSpec, Draggable, DropZone, FoldKind,
    FoldOrientation, FoldPosture, FoldablePanes, FoldableProvider, FoldableRect, Form,
    FormSubmitMethod, FormSubmitPayload, KeyboardAccessoryInset, KeyboardAccessoryView,
    KeyboardAvoidingView, KeyboardInsetFlags, KeyboardInsets, KeyboardStickyView, KeyboardToolbar,
    KeyboardToolbarContent, KeyboardToolbarDone, KeyboardToolbarNext, KeyboardToolbarPrev,
    ListOption, Navbar, NvDisplayCutoutRect, PageMargins,
    PagePrimitive, PageSpec, PageTextAlign, PaginatedDocument, PaginatedPage, PalmRejectionConfig,
    PalmRejectionFilter, PanEvent, PanNodeExt, PanPhase, PdfFont, PredictedStylusSample,
    PressAction, PressActivationKeys, PrintPreview, RangeSlider, RotaryDial, RotaryDialVariant, Row,
    SafeArea, SafeAreaEdges,
    SafeAreaInsets, ScaledRow, Separator, SinglePaneMode, Slider, SliderKeyStep, SliderRange,
    SliderStyle,
    ScrollAway, Spacer, SpanIndicator, SplitBound, SplitPane, SplitPaneState, Stack, StylusEventDecision,
    StylusPredictorConfig, StylusSample, StylusStrokePredictor, StylusTracker, Table, TableAlign,
    TableBody, TableCell, TableFoot, TableHead, TableHeaderCell, TableHeaderScope, TableRow,
    TextSpan, TextSpanTone, TimeTravelFrame, TimeTravelHandle, TimeTravelInspector,
    TimeTravelLoadError, TimeTravelTimeline, TitlebarInsetsProvider, ToggleAction, Toolbar,
    ToolbarGroup, ToolbarVariant, TooltipTrigger, TooltipTriggerContext, TwoPaneFoldable,
    WindowTitlebar, WorkbenchHandle, WorkbenchPreset, ZStack, DEFAULT_MAX_TIMELINE_FRAMES,
    DEFAULT_MIN_FOLDABLE_PANE_DP, MAX_DECODE_TIMELINE_FRAMES, MAX_DOCK_DEPTH,
    MAX_FRAME_LABEL_BYTES, MAX_FRAME_SNAPSHOT_BYTES, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO,
    TIMELINE_MAGIC, TIMELINE_VERSION,
};
#[cfg(feature = "button")]
pub use components::{
    radio_nav_index, radio_tab_stop, throw_error, throw_ui_error, ui_error, AttachmentItem,
    AttachmentList, AttachmentPicker, AttachmentStatus, Button, ButtonRole, ButtonSize,
    ButtonValue, ButtonVariant, CapturedError, ErrorBoundary, ErrorBoundaryReset, ErrorContext,
    ErrorFallback, FormSubmitButton, IconButton, NativeButton, Pressable, PressableValue,
    RadioGroup, TabList, TabListVariant, TabPanel, TabTrigger, TabsRoot, UiError, UiErrorReport,
};
#[cfg(feature = "glass")]
pub use nativeview_glass::{
    glass_modifier, GlassEffectContainer, GlassModifier, GlassSpec, GlassVariant, NodeGlassExt,
};
#[cfg(feature = "text-input")]
pub use components::{
    AutoResizeTextarea, AutofillHint, ConversationContext, ConversationEntry, ConversationFlags, ConversationKind,
    ConversationParticipant, FormField, FormHiddenField, Input, InputKind, InputMode,
    NativeTextInput, OtpInput, PinInput, PinInputStatus, TextInputEvent, TextInputSpan,
    TextInputSpanFlags, TextInputSpans, TextInputTable, TextInputValue, TextSelection,
};
pub use parts::pin_input::{PinInputGroupSpec, PinInputSize, PinInputVariant};
#[cfg(feature = "checkbox")]
pub use components::{Checkbox, CheckboxState, CheckboxValue, NativeCheckbox};
#[cfg(feature = "toggle")]
pub use components::{NativeSwitch, Switch, ToggleValue};
#[cfg(all(feature = "button", feature = "toggle"))]
pub use components::ThemeStudio;
#[cfg(feature = "color-picker")]
pub use components::{ColorPickerEvent, ColorPickerValue, NativeColorPicker};
#[cfg(feature = "slider")]
pub use components::{NativeSlider, SliderEvent, SliderValue};
#[cfg(feature = "stepper")]
pub use components::{NativeStepper, StepperEvent, StepperValue};
#[cfg(feature = "date-picker")]
pub use components::{DatePickerEvent, DatePickerValue, NativeDatePicker};
#[cfg(feature = "time-picker")]
pub use components::{NativeTimePicker, TimePickerEvent, TimePickerValue};
#[cfg(feature = "segmented-control")]
pub use components::{
    NativeSegmentedControl, SegmentOptionItem, SegmentedControlEvent, SegmentedControlValue,
    SegmentedOptions,
};
#[cfg(feature = "select")]
pub use components::{NativeSelect, SelectEvent, SelectOptionItem, SelectOptions, SelectValue};
pub use components::{SegmentedControl, Stepper, TimePicker};
#[cfg(feature = "charts")]
pub use components::{ChartSelection, ChartView};
#[cfg(feature = "date-text")]
pub use components::{DateText, DateTextMode};
#[cfg(feature = "dial")]
pub use components::{GradientStop, Dial, DialMarker, DialPaint, DialScale, DialShape};
#[cfg(feature = "gauge")]
pub use components::{Gauge, GaugeStyle};
#[cfg(feature = "animated-icons")]
pub use components::{
    compile_icon_slots, provide_animated_icon_registry, AnimatedIcon, AnimatedIconDef,
    AnimatedIconFlags, AnimatedIconPack, AnimatedIconRegistry, AnimatedIconSource,
    AnimatedIconTrigger, IconRenderingMode, IconStyleVariant, OwnedAnimatedIconPack,
    ResolvedAnimatedIcon, StaticAnimatedIconPack,
};
#[cfg(all(feature = "animated-icons", not(feature = "icons")))]
pub use components::IconSize;
#[cfg(feature = "icons")]
pub use components::{
    icon_modifier, provide_icon_registry, themed_icon, Icon, IconDef, IconFlags, IconPack, IconRegistry,
    IconSize, IconSource, OwnedIconPack, ResolvedIcon, StaticIconPack,
};
#[cfg(feature = "image")]
pub use components::{Framing, Image, ImageFit, ImageSampling, ImageSrc, ObjectPosition, ViewBox};
#[cfg(feature = "linking")]
pub use components::{
    external_link_modifier, link_href_modifier, link_modifier, open_external_url,
    provide_linking_backend, Link, LinkRel, LinkTarget, LinkValue, LinkingBackend, LinkingService,
};
#[cfg(feature = "progress")]
pub use components::{NativeProgress, Progress, ProgressValue};
pub use nativeview_accessibility::{
    AriaSortDirection, SetSemantics, TableSemantics, TableSortDirection,
};
pub use nativeview_style::{ThemeOverride, TypedStyle};
pub use nativeview_view::{AnyModifier, AnyView, ChildrenFn, Modifier, ModifierList};
pub use typeahead::{
    is_typeahead_key, starts_with_unicode_ci, TypeaheadBuffer, DEFAULT_TYPEAHEAD_TIMEOUT_MS,
};
pub use focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusScope, FocusScopeProvider,
    FocusTrap, FocusTrapAction, FocusableEntry, Orientation, RovingFocus,
};
pub use form::{FieldHandle, FieldState, FormState, ValidationToken};
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub use form_draft::BrowserLocalStorageFormDraftStorage;
pub use form_draft::{
    decode_form_draft, encode_form_draft, FormController, FormDraftError, FormDraftStorage,
    FormDraftStore, MemoryFormDraftStorage, NativeFileFormDraftStorage,
    StringKeyValueDraftBackend, StringKeyValueFormDraftStorage, DEFAULT_MAX_FORM_DRAFT_BYTES,
    FORM_DRAFT_KEY_PREFIX, FORM_DRAFT_MAGIC, FORM_DRAFT_SCHEMA_VERSION,
};
pub use undo_redo::{
    coalesce_key, handle_undo_redo_key, match_undo_redo_key, use_undo_redo, use_undo_redo_with,
    UndoRedoHandle, UndoRedoKeyAction, UndoRedoStack, DEFAULT_COALESCE_WINDOW_MS,
    DEFAULT_UNDO_MAX_DEPTH,
};
#[cfg(feature = "overlays")]
pub use positioning::{
    compute_overlay_position, point_in_safe_polygon, Alignment, ComputedPosition, Placement, Point,
    PositionOptions, Rect, Side, Size, Viewport,
};
#[cfg(feature = "shortcuts")]
pub use shortcuts::{
    detect_platform_key_style, use_is_apple_platform, use_platform_key_style, use_shortcut,
    KeyMatchKind, KeyTrigger, ModFlags, NamedShortcutKey, PackedShortcutRule, PhysicalKeyCode,
    PlatformKeyStyle, ShortcutHint, ShortcutId, ShortcutInput, ShortcutInputPolicy,
    ShortcutProvider, ShortcutRegistry, ShortcutScope, ShortcutScopeId, ShortcutSpec,
};
#[cfg(feature = "spatial-focus")]
pub use spatial_focus::*;
#[cfg(feature = "adaptive-paint")]
pub use surface::{
    AdaptiveColor, AdaptiveNodeExt, AdaptivePaint, AdaptivePaintSpec, AdaptiveStyleExt,
    AdaptiveSurfaceStyleExt, SemanticTone, SystemColor, TypedStyleAdaptiveExt,
};
pub use surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(feature = "overlays")]
pub use components::roles::toast_tone;
#[cfg(feature = "button")]
pub use components::roles::button_colors;
pub use components::roles::{
    accent_indicator, badge_colors, badge_subtle_colors, calendar_day_colors, checkbox_colors,
    error_indicator, error_text, radio_colors, select_colors, selected_text, slider_colors,
    switch_colors, tab_colors, ControlColors,
};
pub use nativeview_interop::traits::UiDensity;
#[cfg(feature = "overlays")]
pub use recipes::{
    BottomSheetRecipe, BottomSheetRecipeProps, BottomSheetRecipeResolved, BottomSheetRecipeSlots,
    BottomSheetSlots, ComboboxRecipe, ComboboxRecipeProps, ComboboxRecipeResolved,
    ComboboxRecipeSlots, ComboboxSlots, ContextMenuRecipe, ContextMenuRecipeProps,
    ContextMenuRecipeResolved, ContextMenuRecipeSlots, ContextMenuSlots, DropdownMenuRecipe,
    DropdownMenuRecipeProps, DropdownMenuRecipeResolved, DropdownMenuRecipeSlots,
    DropdownMenuSlots, HoverCardRecipe, HoverCardRecipeProps, HoverCardRecipeResolved,
    HoverCardRecipeSlots, HoverCardSlots, PopoverRecipe, PopoverRecipeProps, PopoverRecipeResolved,
    PopoverRecipeSlots, PopoverSlots, SelectRecipe, SelectRecipeProps, SelectRecipeResolved,
    SelectRecipeSlots, SelectSlots, SheetDockRecipe, SheetDockRecipeProps,
    SheetDockRecipeResolved, SheetDockRecipeSlots, SheetDockSlots, SheetRecipe, SheetRecipeProps,
    SheetRecipeResolved, SheetRecipeSlots, SheetSlots, ToastRecipe, ToastRecipeProps,
    ToastRecipeResolved,
    ToastRecipeSlots, ToastSlots, TooltipRecipe, TooltipRecipeProps, TooltipRecipeResolved,
    TooltipRecipeSlots, TooltipSlots,
};
#[cfg(feature = "button")]
pub use recipes::{
    ButtonRecipe, ButtonRecipeProps, ButtonRecipeResolved, ButtonRecipeSlots, ButtonSlots,
    IconButtonRecipe, IconButtonRecipeProps, IconButtonRecipeResolved, IconButtonRecipeSlots,
    IconButtonSlots,
};
pub use recipes::{
    try_use_recipe_theme, use_recipe_theme, AccordionRecipe, AccordionRecipeProps,
    AccordionRecipeResolved, AccordionRecipeSlots, AccordionSlots, AppShellRecipe,
    AppShellRecipeProps, AppShellRecipeResolved, AppShellRecipeSlots, AppShellSlots, BadgeRecipe,
    BadgeRecipeProps, BadgeRecipeResolved, BadgeRecipeSlots, BadgeSlots, CardRecipe,
    CardRecipeProps, CardRecipeResolved, CardRecipeSlots, CardSlots, CheckboxRecipe,
    CheckboxRecipeProps, CheckboxRecipeResolved, CheckboxRecipeSlots, CheckboxSlots,
    CollapsibleRecipe, CollapsibleRecipeProps, CollapsibleRecipeResolved, CollapsibleRecipeSlots,
    CollapsibleSlots, DatePickerRecipe, DatePickerRecipeProps, DatePickerRecipeResolved,
    DatePickerRecipeSlots, DatePickerSlots, DialogRecipe, DialogRecipeProps, DialogRecipeResolved,
    DialogRecipeSlots, DialogSlots, GaugeRecipe, GaugeRecipeProps, GaugeRecipeResolved,
    GaugeRecipeSlots, GaugeSlots, InputRecipe, InputRecipeProps, InputRecipeResolved,
    InputRecipeSlots, InputSlots, NavbarRecipe, NavbarRecipeProps, NavbarRecipeResolved,
    NavbarRecipeSlots, NavbarSlots, PinInputRecipe, PinInputRecipeProps, PinInputRecipeResolved,
    PinInputRecipeSlots, PinInputSlots, ProgressRecipe, ProgressRecipeProps, ProgressRecipeResolved,
    ProgressRecipeSlots, ProgressSlots, RadioGroupRecipe, RadioGroupRecipeProps,
    RadioGroupRecipeResolved, RadioGroupRecipeSlots, RadioGroupSlots, RecipeResolver, RecipeTheme,
    RecipeThemeProvider, SeparatorRecipe, SeparatorRecipeProps, SeparatorRecipeResolved,
    SeparatorRecipeSlots, SeparatorSlots, SliderRecipe, SliderRecipeProps, SliderRecipeResolved,
    SliderRecipeSlots, SliderSlots, SwitchRecipe, SwitchRecipeProps,
    SwitchRecipeResolved, SwitchRecipeSlots, SwitchSlots, TableRecipe, TableRecipeProps,
    TableRecipeResolved, TableRecipeSlots, TableSlots, TabsRecipe, TabsRecipeProps,
    TabsRecipeResolved, TabsRecipeSlots, TabsSlots, ToolbarRecipe, ToolbarRecipeProps,
    ToolbarRecipeResolved, ToolbarRecipeSlots, ToolbarSlots,
};
#[cfg(feature = "charts")]
pub use theme::ChartPalette;
pub use theme::{
    apca_contrast, cached_theme_style, clear_ui_style_cache, composite, relative_luminance,
    ui_preset_key, use_system_appearance, use_theme, use_theme_signal, wcag_contrast, with_alpha,
    Accent, Appearance, Border, Breakpoint, ChromeMaterial, ColorHex, CubicBezier, Elevation,
    FontStack, Hex, Layer, Motion, Oklch, PlatformLook, Polarity, PresentationPresetKey,
    PresetCodeError, Radius, Scale, Skin, Spacing, SpringSpec, StateLayer, Status, Surface,
    Syntax, TenantBrand, Text, Theme, ThemeConfig, ThemeMode, ThemePresetCode, ThemeProvider,
    Tone, TypeStyle, Typography, UiStyleCache,
};

pub mod prelude;
#[cfg(feature = "origins")]
pub use dev_registry::register_dev_components;

#[cfg(all(test, not(target_arch = "wasm32")))]
nativeview_test_support::install_counting_allocator!();
