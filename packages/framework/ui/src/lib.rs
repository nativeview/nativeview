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
//! compose accessible components such as [`Card`], [`Form`], [`FormField`], [`FormSubmitButton`],
//! and [`Button`]:
//!
//! ```rust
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
//! ```
//!
//! # Customizing Themes & Headless Forms
//!
//! [`Theme`] is `Copy` and generated in `const fn` OKLCH math, so deriving custom accents,
//! densities, or Dynamic Type scales performs zero heap allocations:
//!
//! ```rust
//! use nativeview_ui::{Accent, Appearance, AppBrand, FormState, ThemeConfig, ThemeMode, UiDensity};
//!
//! let mut cfg = ThemeConfig::new(AppBrand::Default);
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
//! | Feature | Default | Description |
//! | --- | --- | --- |
//! | `virtual-list` | Yes | Re-exports [`nativeview_virtual_list`] (`VirtualList`, `VirtualGrid`, `VirtualMasonry`, `VirtualGrid2D`, `SliverScrollView`, `FenwickSizeTree`) and enables virtualized `DataGrid`, `TreeView`, `CommandPalette`, and `CodeEditor` |
//! | `overlays` | Yes | Top-layer dialogs, sheets, popovers, dropdowns, context menus, tooltips, toasts, select, combobox, and date pickers |
//! | `motion` | Yes | Spring-driven disclosure and accordion components |
//! | `web-html` | Yes | Semantic HTML5 `<form>`, `<dialog>`, `<details>`, `<table>`, and `popover` attributes on Web |
//! | `spatial-focus` | No | Re-exports 2D geometric TV/D-pad spatial focus navigation from `nativeview-tv` |
//!
//! # Architecture & Key Modules
//!
//! - [`theme`] — Compile-time OKLCH design tokens ([`Theme`], [`ThemeConfig`], [`ThemeProvider`],
//!   [`use_theme`], [`Accent`], [`Polarity`], WCAG & APCA contrast math).
//! - [`components`] — Accessible UI components grouped into layout ([`Stack`], [`Row`], [`Col`],
//!   [`Card`], [`TabsRoot`], [`SplitPane`]), inputs ([`Button`], [`IconButton`], [`Input`],
//!   [`Checkbox`], [`Switch`], [`RadioGroup`], [`Slider`], [`RangeSlider`], [`Form`]), primitives
//!   ([`Icon`], [`Image`], [`Link`], [`Progress`], [`Gauge`], [`ChartView`]), tables ([`Table`]),
//!   overlays, feedback, selection, date pickers, and virtual lists.
//! - [`form`] — Headless typed [`FormState`], [`FieldState`], [`FormController`], and binary
//!   crash-atomic draft persistence ([`FormDraftStore`]).
//! - [`focus`] — Deterministic [`FocusScope`], [`FocusTrap`], and [`RovingFocus`] keyboard engines.
//! - [`shortcuts`] — Store-backed declarative keyboard shortcuts ([`ShortcutProvider`],
//!   [`ShortcutScope`], [`use_shortcut`], [`ShortcutHint`]).
//! - [`surface`] — Zero-allocation atomic [`TypedSurfaceStyle`] and [`TypedTextStyle`] helpers on
//!   [`TypedStyle`].
//! - [`undo_redo`] — Bounded, coalescing, transactional [`UndoRedoStack`] and reactive
//!   [`use_undo_redo`] / [`UndoRedoHandle`].
//! - [`audit`] — Rendered-tree WCAG contrast and Forced Colors accessibility audits.
//! - [`prelude`] — Curated re-exports for ergonomic imports in application views.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod audit;
pub mod components;
pub mod focus;
pub mod form;
pub use form::controller as form_controller;
pub use form::draft as form_draft;
#[cfg(feature = "overlays")]
pub mod positioning;
pub mod presentation;
pub use nativeview_primitives as primitives;
pub mod provider;
pub mod recipes;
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
pub mod theme;
pub mod typeahead;
pub mod undo_redo;

pub use presentation::{
    use_presentation_mode, use_presentation_policy, PresentationCaps, PresentationMatch,
    PresentationMode, PresentationPolicy, PresentationPolicyProvider, PresentationRule,
    MAX_PRESENTATION_RULES,
};
pub use nativeview_primitives::{
    use_selection_controller, SelectableParagraph, SelectionArea, SelectionController,
    SelectionHandle, SelectionPoint, SelectionRange,
};
pub use provider::UiProvider;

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
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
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
    ItemType, LifecycleMode, LinearLayout, LinearLayoutConfig, MasonryLayout, MasonryLayoutConfig,
    MasonryPlacement, MvcpConfig, NavDirection, OverscanConfig, PositioningMode, PrefetchConfig,
    Px16, Px16Sum, RecycleMode, RecyclePoolConfig, RecycledSlot, RevealPhase, ScrollAlign,
    SizeModel, SizeModelConfig, Sliver, SliverController, SliverControllerConfig,
    SliverCoordinator, SliverScrollView, StickToEndConfig, StickyHeaderEngine,
    StickyHeaderPlacement, StickyMode, StickySpec, UserScrollState, ViewabilityConfig,
    ViewabilityEvent, VirtualGrid, VirtualGrid2D, VirtualGrid2DController, VirtualGridController,
    VirtualLayout, VirtualList, VirtualListController, VirtualListControllerConfig, VirtualMasonry,
    VirtualMasonryController, WebAnchorLockConfig,
};
#[cfg(feature = "motion")]
pub use components::{Accordion, AccordionItem, Disclosure, DisclosureSpring};
#[cfg(feature = "overlays")]
pub use components::{
    add_days, add_months_clamped, add_years_clamped, civil_from_days, days_from_civil,
    days_in_month, default_combobox_filter, enabled_index_of, end_of_week,
    menu_item_id_from_native, provide_native_context_menu_provider, start_of_week, use_toast,
    BottomSheet, BottomSheetState, CalendarCell, CalendarMonthGrid, Combobox, ComboboxAction,
    ComboboxOption, ComboboxState, ContextMenu, DateConstraints, DatePicker, DatePickerAction,
    DatePickerState, DateRange, DateRangeAction, DateRangePicker, DateRangePickerState,
    DateSegment, DateSegmentInput, DateSegmentOrder, Dialog, DisabledDatePredicate, DragHandoff,
    DropdownMenu, HourCycle, HoverCard, MenuItem, Modal, NativeContextMenuCallbacks,
    NativeContextMenuDispatcher, NativeContextMenuItem, NativeContextMenuProvider,
    NativeContextMenuRequest, Popover, RangeEndpoint, SegmentKeyOutcome,
    Select, SelectAction, SelectState, Sheet, SheetDetent, SheetSide, SheetSnapOutcome, TimeOfDay,
    ToastController, ToastItem, ToastLive, ToastOptions, ToastProvider, ToastQueue, ToastVariant,
    ToastViewport, Tooltip, TooltipDelayAction, TooltipDelayState, TooltipTriggerState,
    DEFAULT_OPEN_DELAY_MS, HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS, HOVER_GRACE_MS,
    SELECT_PAGE_STEP, WARM_GROUP_WINDOW_MS,
};
pub use components::{
    active_bg, compute_safe_panes, effective_bottom_inset, estimate_text_width,
    export_document_pdf, export_pdf, external_link_modifier, first_enabled_index, hover_bg,
    icon_modifier, last_enabled_index, link_href_modifier, link_modifier, open_external_url,
    paginate_document, parse_slider_key, pick_range_thumb, pressure_to_stroke_width,
    provide_icon_registry, provide_linking_backend, radio_nav_index, radio_tab_stop,
    step_enabled_index, throw_error, throw_ui_error, tilt_to_azimuth_altitude, ui_error,
    use_default_time_travel, use_display_feature, use_dock_state, use_effective_bottom_inset,
    use_form_context, use_keyboard_insets, use_safe_area_insets, use_time_travel,
    use_titlebar_insets, use_tooltip_trigger, use_window_safe_area_insets, use_workbench_state,
    with_input_states, with_pressable_states, with_subtle_nav_states, wrap_text_lines,
    hit_test_drop_zone, AppShell, AttachmentItem, AttachmentList, AttachmentPicker,
    AttachmentStatus, AttributedText, Badge,
    BadgeVariant, Button, ButtonRole, ButtonSize, ButtonValue, ButtonVariant, CapturedError, Card,
    CardVariant, ChartSelection, ChartView, Checkbox, CheckboxState, CheckboxValue, Col,
    Collapsible, ColorPickerEvent, ColorPickerValue, ComponentWorkbench, ControlAction, DatePickerEvent, DatePickerValue, DateText,
    DateTextMode, DiffSpan, DiffSpanKind,
    DisplayFeature, DockAction, DockGroupId, DockHandle, DockLayout, DockNode, DockPanel,
    DockPanelRenderer, DockSplitId, DockTreeState, DockZone, DocumentBlock, DocumentSpec,
    Draggable, DropZone, ErrorBoundary, ErrorBoundaryReset, FoldKind, FoldOrientation, FoldPosture,
    FoldablePanes, FoldableProvider, FoldableRect, PageMargins, PagePrimitive, PageSpec,
    PageTextAlign, PaginatedDocument, PaginatedPage, PalmRejectionConfig, PalmRejectionFilter,
    PdfFont, PredictedStylusSample, PrintPreview, SinglePaneMode, StylusEventDecision,
    StylusPredictorConfig, StylusSample, StylusStrokePredictor, StylusTracker, TimeTravelFrame,
    TimeTravelHandle, TimeTravelInspector, TimeTravelLoadError, TimeTravelTimeline,
    TitlebarInsetsProvider, TwoPaneFoldable, WindowTitlebar, WorkbenchHandle, WorkbenchPreset,
    DEFAULT_MAX_TIMELINE_FRAMES, DEFAULT_MIN_FOLDABLE_PANE_DP, MAX_DECODE_TIMELINE_FRAMES,
    MAX_DOCK_DEPTH, MAX_FRAME_LABEL_BYTES, MAX_FRAME_SNAPSHOT_BYTES, MAX_SPLIT_RATIO,
    MIN_SPLIT_RATIO, TIMELINE_MAGIC, TIMELINE_VERSION,
    ErrorContext, ErrorFallback, Form, FormField, FormHiddenField, FormSubmitButton,
    FormSubmitMethod, FormSubmitPayload, Gauge, GaugeStyle, Icon, IconButton, IconDef, IconFlags,
    IconPack, IconRegistry, IconSize, IconSource, Image, ImageFit, ImageSampling, ImageSrc, Input,
    KeyboardAvoidingView, KeyboardInsetFlags, KeyboardInsets, Link, LinkRel, LinkTarget, LinkValue,
    LinkingBackend, LinkingService, ListOption, Navbar, NativeButton, NativeCheckbox,
    NativeColorPicker, NativeDatePicker, NativeProgress, NativeSegmentedControl, NativeSelect,
    NativeSlider, NativeStepper, NativeSwitch, NativeTextInput, NativeTimePicker,
    OwnedIconPack, PanEvent, PanNodeExt, PanPhase, PressAction, PressActivationKeys, Pressable,
    PressableValue, Progress,
    ProgressValue, RadioGroup, RangeSlider, ResolvedIcon, Row, SafeArea, SafeAreaEdges,
    SafeAreaInsets, ScaledRow,
    SegmentOptionItem, SegmentedControlEvent, SegmentedControlValue, SegmentedOptions,
    SelectEvent, SelectOptionItem, SelectOptions, SelectValue, Separator, Slider, SliderEvent, SliderKeyStep, SliderRange, SliderValue, Spacer, SpanIndicator, SplitBound, SplitPane,
    SplitPaneState, Stack, StaticIconPack, StepperEvent, StepperValue, Switch, TabList, TabPanel, TabTrigger, Table,
    TableAlign, TableBody, TableCell, TableFoot, TableHead, TableHeaderCell, TableHeaderScope,
    TableRow, TabsRoot, TextInputEvent, TextInputSpan, TextInputSpanFlags,
    TextInputSpans, TextInputTable, TextInputValue, TextSelection, TextSpan,
    TextSpanTone, ThemeStudio, TimePickerEvent, TimePickerValue, ToggleAction, ToggleValue, Toolbar, ToolbarGroup, ToolbarVariant, TooltipTrigger,
    TooltipTriggerContext, UiError, UiErrorReport, ZStack,
};
pub use nativeview_accessibility::{
    AriaSortDirection, SetSemantics, TableSemantics, TableSortDirection,
};
pub use nativeview_style::TypedStyle;
pub use nativeview_view::{AnyModifier, AnyView, ChildrenFn, Modifier, ModifierList};
pub use typeahead::{
    is_typeahead_key, starts_with_unicode_ci, TypeaheadBuffer, DEFAULT_TYPEAHEAD_TIMEOUT_MS,
};
pub use components::{AutofillHint, InputKind, InputMode};
pub use focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusScope, FocusScopeProvider,
    FocusTrap, FocusTrapAction, FocusableEntry, Orientation, RovingFocus,
};
pub use components::interactive::{clear_monotonic_clock_hook, set_monotonic_clock_hook};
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
pub use shortcuts::{
    detect_platform_key_style, use_is_apple_platform, use_platform_key_style, use_shortcut,
    KeyMatchKind, KeyTrigger, ModFlags, NamedShortcutKey, PackedShortcutRule, PhysicalKeyCode,
    PlatformKeyStyle, ShortcutHint, ShortcutId, ShortcutInput, ShortcutInputPolicy,
    ShortcutProvider, ShortcutRegistry, ShortcutScope, ShortcutScopeId, ShortcutSpec,
};
#[cfg(feature = "spatial-focus")]
pub use spatial_focus::*;
pub use surface::{
    AdaptiveColor, AdaptiveNodeExt, AdaptivePaint, AdaptivePaintSpec, AdaptiveStyleExt,
    SemanticTone, SurfaceStyleExt, SystemColor, TypedStyleAdaptiveExt, TypedSurfaceStyle,
    TypedTextStyle,
};
#[cfg(feature = "overlays")]
pub use components::roles::toast_tone;
pub use components::roles::{
    accent_indicator, badge_colors, badge_subtle_colors, button_colors, calendar_day_colors,
    checkbox_colors, error_indicator, error_text, radio_colors, select_colors, selected_text,
    slider_colors, switch_colors, tab_colors, ControlColors,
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
    SelectRecipeSlots, SelectSlots, SheetRecipe, SheetRecipeProps, SheetRecipeResolved,
    SheetRecipeSlots, SheetSlots, ToastRecipe, ToastRecipeProps, ToastRecipeResolved,
    ToastRecipeSlots, ToastSlots, TooltipRecipe, TooltipRecipeProps, TooltipRecipeResolved,
    TooltipRecipeSlots, TooltipSlots,
};
pub use recipes::{
    try_use_recipe_theme, use_recipe_theme, AccordionRecipe, AccordionRecipeProps,
    AccordionRecipeResolved, AccordionRecipeSlots, AccordionSlots, AppShellRecipe,
    AppShellRecipeProps, AppShellRecipeResolved, AppShellRecipeSlots, AppShellSlots, BadgeRecipe,
    BadgeRecipeProps, BadgeRecipeResolved, BadgeRecipeSlots, BadgeSlots, ButtonRecipe,
    ButtonRecipeProps, ButtonRecipeResolved, ButtonRecipeSlots, ButtonSlots, CardRecipe,
    CardRecipeProps, CardRecipeResolved, CardRecipeSlots, CardSlots, CheckboxRecipe,
    CheckboxRecipeProps, CheckboxRecipeResolved, CheckboxRecipeSlots, CheckboxSlots,
    CollapsibleRecipe, CollapsibleRecipeProps, CollapsibleRecipeResolved, CollapsibleRecipeSlots,
    CollapsibleSlots, DatePickerRecipe, DatePickerRecipeProps, DatePickerRecipeResolved,
    DatePickerRecipeSlots, DatePickerSlots, DialogRecipe, DialogRecipeProps, DialogRecipeResolved,
    DialogRecipeSlots, DialogSlots, GaugeRecipe, GaugeRecipeProps, GaugeRecipeResolved,
    GaugeRecipeSlots, GaugeSlots, InputRecipe, InputRecipeProps, InputRecipeResolved,
    InputRecipeSlots, InputSlots, NavbarRecipe, NavbarRecipeProps, NavbarRecipeResolved,
    NavbarRecipeSlots, NavbarSlots, ProgressRecipe, ProgressRecipeProps, ProgressRecipeResolved,
    ProgressRecipeSlots, ProgressSlots, RadioGroupRecipe, RadioGroupRecipeProps,
    RadioGroupRecipeResolved, RadioGroupRecipeSlots, RadioGroupSlots, RecipeResolver, RecipeTheme,
    RecipeThemeProvider, SeparatorRecipe, SeparatorRecipeProps, SeparatorRecipeResolved,
    SeparatorRecipeSlots, SeparatorSlots, SliderRecipe, SliderRecipeProps, SliderRecipeResolved,
    SliderRecipeSlots, SliderSlots, StylePreset, SwitchRecipe, SwitchRecipeProps,
    SwitchRecipeResolved, SwitchRecipeSlots, SwitchSlots, TableRecipe, TableRecipeProps,
    TableRecipeResolved, TableRecipeSlots, TableSlots, TabsRecipe, TabsRecipeProps,
    TabsRecipeResolved, TabsRecipeSlots, TabsSlots, ToolbarRecipe, ToolbarRecipeProps,
    ToolbarRecipeResolved, ToolbarRecipeSlots, ToolbarSlots,
};
pub use theme::{
    apca_contrast, composite, relative_luminance, use_system_appearance, use_theme,
    use_theme_signal, wcag_contrast, with_alpha, Accent, AppBrand, Appearance, Border, Breakpoint,
    ChartPalette, ColorHex, CubicBezier, Elevation, FontStack, Hex, Layer, Motion, Oklch,
    PlatformLook, Polarity, Radius, Scale, Spacing, SpringSpec, StateLayer, Status, Surface, Syntax, Text, Theme,
    ThemeConfig, ThemeMode, ThemeProvider, Tone, TypeStyle, Typography,
};

/// Curated re-exports of the most commonly used `nativeview-ui` components, hooks, and theme tokens.
pub mod prelude {
    pub use nativeview_style::TypedStyle;
    pub use nativeview_view::{AnyModifier, AnyView, ChildrenFn, Modifier, ModifierList};
    pub use crate::components::{
        use_infinite_canvas, CanvasCamera, CanvasItem, CanvasItemRenderer, CanvasKeyAction,
        CanvasPoint, CanvasRect, CanvasWheelBehavior, HasCanvasBounds, InfiniteCanvas,
        InfiniteCanvasHandle, InfiniteCanvasState, DEFAULT_KEYBOARD_PAN_STEP,
        DEFAULT_KEYBOARD_ZOOM_FACTOR, DEFAULT_MAX_ZOOM, DEFAULT_MIN_ZOOM,
        DEFAULT_WHEEL_ZOOM_SENSITIVITY,
    };
    #[cfg(feature = "virtual-list")]
    pub use crate::components::CodeEditor;
    pub use crate::components::{
        resolve_line_spans, use_code_editor, use_code_editor_with, CodeEditorAction,
        CodeEditorConfig, CodeEditorHandle, CodeEditorState, CodeSelection, CodeSpan,
        CodeTokenKind, LineTokenizer, PieceTable,
    };
    #[cfg(all(feature = "overlays", feature = "virtual-list"))]
    pub use crate::components::CommandPalette;
    pub use crate::components::{
        fuzzy_score, CommandItem, CommandPaletteAction, CommandPaletteState,
        COMMAND_PALETTE_PAGE_STEP,
    };
    #[cfg(feature = "virtual-list")]
    pub use crate::components::TreeView;
    pub use crate::components::{TreeKeyAction, TreeNode, TreeViewState, VisibleTreeRow};
    #[cfg(feature = "virtual-list")]
    pub use crate::components::{
        encode_range_csv, encode_range_delimited, encode_range_tsv, parse_csv_grid,
        parse_delimited_grid, parse_tsv_grid, use_data_grid, CellCoord, CellRange, DataGrid,
        DataGridAction, DataGridCellRenderer, DataGridColumn, DataGridHandle, DataGridSort,
        DataGridState, DataGridViewportSlice, DEFAULT_DATA_GRID_COL_WIDTH,
        DEFAULT_DATA_GRID_ROW_HEIGHT, MAX_DATA_GRID_COL_WIDTH, MIN_DATA_GRID_COL_WIDTH,
    };
    #[cfg(feature = "virtual-list")]
    pub use nativeview_virtual_list::{
        sticky_specs_from_indices, use_recycling_state, AnchorConfig, AriaConfig, Axis, InlineDirection,
        EdgeLatchConfig, EdgeThreshold, FenwickSizeTree, Grid2DConfig, Grid2DControllerConfig,
        Grid2DLayout, GridColumns, GridLayout, GridLayoutConfig, InitialAnchor, ItemKey,
        ItemLoadState, ItemType, LifecycleMode, LinearLayout, LinearLayoutConfig, MasonryLayout,
        MasonryLayoutConfig, MasonryPlacement, MvcpConfig, NavDirection, OverscanConfig,
        PositioningMode, PrefetchConfig, Px16, Px16Sum, RecycleMode, RecyclePoolConfig,
        RecycledSlot, RevealPhase, ScrollAlign, SizeModel, SizeModelConfig, Sliver,
        SliverController, SliverControllerConfig, SliverCoordinator, SliverScrollView,
        StickToEndConfig, StickyHeaderEngine, StickyHeaderPlacement, StickyMode, StickySpec,
        UserScrollState, ViewabilityConfig, ViewabilityEvent, VirtualGrid, VirtualGrid2D,
        VirtualGrid2DController, VirtualGridController, VirtualLayout, VirtualList,
        VirtualListController, VirtualListControllerConfig, VirtualMasonry,
        VirtualMasonryController, WebAnchorLockConfig,
    };
    #[cfg(feature = "motion")]
    pub use crate::components::{Accordion, AccordionItem, Disclosure, DisclosureSpring};
    #[cfg(feature = "overlays")]
    pub use crate::components::{
        add_days, add_months_clamped, add_years_clamped, civil_from_days, days_from_civil,
        days_in_month, default_combobox_filter, end_of_week, start_of_week, use_toast, BottomSheet,
        BottomSheetState, CalendarCell, CalendarMonthGrid, Combobox, ComboboxAction,
        ComboboxOption, ComboboxState, DateConstraints, DatePicker, DatePickerAction,
        DatePickerState, DateRange, DateRangeAction, DateRangePicker, DateRangePickerState,
        DateSegment, DateSegmentInput, DateSegmentOrder, Dialog, DisabledDatePredicate,
        DragHandoff, DropdownMenu, HourCycle, HoverCard, MenuItem, Modal, Popover, RangeEndpoint,
        SegmentKeyOutcome, Select, SelectAction, SelectState, Sheet, SheetDetent, SheetSide,
        SheetSnapOutcome, TimeOfDay, ToastController, ToastItem, ToastLive, ToastOptions,
        ToastProvider, ToastQueue, ToastVariant, ToastViewport, Tooltip, TooltipDelayAction,
        TooltipDelayState, TooltipTriggerState, HOVER_CARD_CLOSE_DELAY_MS,
        HOVER_CARD_OPEN_DELAY_MS,
    };
    pub use crate::components::{
        active_bg, compute_safe_panes, effective_bottom_inset, estimate_text_width,
        export_document_pdf, export_pdf, external_link_modifier, hit_test_drop_zone, hover_bg,
        icon_modifier, link_href_modifier, link_modifier, open_external_url, paginate_document,
        pressure_to_stroke_width, provide_icon_registry, provide_linking_backend, throw_error,
        throw_ui_error, tilt_to_azimuth_altitude, ui_error, use_default_time_travel,
        use_display_feature, use_dock_state, use_effective_bottom_inset, use_form_context,
        use_keyboard_insets, use_safe_area_insets, use_time_travel, use_tooltip_trigger,
        use_window_safe_area_insets, use_workbench_state, with_input_states,
        with_pressable_states, with_subtle_nav_states, wrap_text_lines, AppShell, AttachmentItem,
        AttachmentList, AttachmentPicker, AttachmentStatus, AttributedText,
        Badge, BadgeVariant, Button, ButtonRole, ButtonSize, ButtonValue,
        ButtonVariant, CapturedError, Card, CardVariant, ChartSelection, ChartView, Checkbox,
        CheckboxState, CheckboxValue, Col, Collapsible, ColorPickerEvent, ColorPickerValue, ComponentWorkbench, ControlAction,
        DatePickerEvent, DatePickerValue, DateText, DateTextMode,
        DiffSpan, DiffSpanKind, DisplayFeature, DockAction, DockGroupId, DockHandle, DockLayout,
        DockNode, DockPanel, DockPanelRenderer, DockSplitId, DockTreeState, DockZone,
        DocumentBlock, DocumentSpec, Draggable, DropZone, FoldKind, FoldOrientation, FoldPosture,
        FoldablePanes, FoldableProvider, FoldableRect, PageMargins, PagePrimitive, PageSpec,
        PageTextAlign, PaginatedDocument, PaginatedPage, PalmRejectionConfig, PalmRejectionFilter,
        PdfFont, PredictedStylusSample, PrintPreview,
        SinglePaneMode, StylusEventDecision, StylusPredictorConfig, StylusSample,
        StylusStrokePredictor, StylusTracker, TimeTravelFrame, TimeTravelHandle,
        TimeTravelInspector, TimeTravelTimeline, TwoPaneFoldable, WorkbenchHandle, WorkbenchPreset,
        DEFAULT_MAX_TIMELINE_FRAMES, DEFAULT_MIN_FOLDABLE_PANE_DP, MAX_DECODE_TIMELINE_FRAMES,
        MAX_DOCK_DEPTH, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO, TIMELINE_MAGIC, TIMELINE_VERSION,
        ErrorBoundary as UiErrorBoundary, ErrorBoundaryReset, ErrorContext, ErrorFallback, Form,
        FormField, FormHiddenField, FormSubmitButton, FormSubmitMethod, FormSubmitPayload, Gauge,
        GaugeStyle, Icon, IconButton, IconDef, IconFlags, IconPack, IconRegistry, IconSize,
        IconSource, Image, ImageFit, ImageSampling, ImageSrc, Input, KeyboardAvoidingView,
        KeyboardInsetFlags, KeyboardInsets, Link, LinkRel, LinkTarget, LinkValue, ListOption,
        Navbar, NativeButton, NativeCheckbox, NativeColorPicker, NativeDatePicker, NativeProgress, NativeSegmentedControl, NativeSelect, NativeSlider, NativeStepper, NativeSwitch, NativeTextInput, NativeTimePicker, OwnedIconPack, PressAction, PressActivationKeys, Pressable,
        PressableValue, Progress, ProgressValue, RadioGroup, RangeSlider, ResolvedIcon, Row,
        SafeArea, SafeAreaEdges, SafeAreaInsets, ScaledRow, SegmentOptionItem, SegmentedControlEvent, SegmentedControlValue, SegmentedOptions, SelectEvent, SelectOptionItem, SelectOptions, SelectValue, Separator, Slider, SliderEvent, SliderRange, SliderValue, Spacer, SpanIndicator, SplitBound, SplitPane,
        SplitPaneState, Stack, StaticIconPack, StepperEvent, StepperValue, Switch, TabList, TabPanel, TabTrigger, Table,
        TableAlign, TableBody, TableCell, TableFoot, TableHead, TableHeaderCell, TableHeaderScope,
        TableRow, TabsRoot, TextInputEvent, TextInputSpan, TextInputSpanFlags,
        TextInputSpans, TextInputTable, TextInputValue, TextSelection, TextSpan,
        TextSpanTone, TimePickerEvent, TimePickerValue, ToggleAction, ToggleValue, Toolbar, ToolbarGroup, ToolbarVariant, TooltipTrigger,
        TooltipTriggerContext, UiError, UiErrorReport, ZStack,
    };
    pub use nativeview_accessibility::{
    AriaSortDirection, SetSemantics, TableSemantics, TableSortDirection,
};
    pub use crate::typeahead::{TypeaheadBuffer, DEFAULT_TYPEAHEAD_TIMEOUT_MS};
    pub use crate::components::{AutofillHint, InputKind, InputMode};
    pub use crate::focus::{
        use_focus_scope, FocusScope, FocusScopeProvider, FocusTrap, FocusTrapAction,
        FocusableEntry, Orientation, RovingFocus,
    };
    pub use crate::form::{FieldHandle, FieldState, FormState, ValidationToken};
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    pub use crate::form_draft::BrowserLocalStorageFormDraftStorage;
    pub use crate::form_draft::{
        decode_form_draft, encode_form_draft, FormController, FormDraftError, FormDraftStorage,
        FormDraftStore, MemoryFormDraftStorage, NativeFileFormDraftStorage,
        StringKeyValueDraftBackend, StringKeyValueFormDraftStorage,
    };
    pub use crate::undo_redo::{
        coalesce_key, handle_undo_redo_key, match_undo_redo_key, use_undo_redo, use_undo_redo_with,
        UndoRedoHandle, UndoRedoKeyAction, UndoRedoStack, DEFAULT_COALESCE_WINDOW_MS,
        DEFAULT_UNDO_MAX_DEPTH,
    };
    #[cfg(feature = "overlays")]
    pub use crate::positioning::{
        compute_overlay_position, point_in_safe_polygon, Alignment, ComputedPosition, Placement,
        Point, PositionOptions, Rect, Side, Size, Viewport,
    };
    pub use crate::shortcuts::{
        use_is_apple_platform, use_platform_key_style, use_shortcut, KeyTrigger, ModFlags,
        NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle, ShortcutHint, ShortcutInputPolicy,
        ShortcutProvider, ShortcutScope, ShortcutSpec,
    };
    #[cfg(feature = "spatial-focus")]
    pub use crate::spatial_focus::*;
    pub use crate::surface::{
        AdaptiveColor, AdaptiveNodeExt, AdaptivePaint, AdaptivePaintSpec, AdaptiveStyleExt,
        SemanticTone, SurfaceStyleExt, SystemColor, TypedStyleAdaptiveExt, TypedSurfaceStyle,
        TypedTextStyle,
    };
    #[cfg(feature = "overlays")]
    pub use crate::recipes::{
        BottomSheetRecipe, BottomSheetRecipeProps, BottomSheetSlots, ComboboxRecipe,
        ComboboxRecipeProps, ComboboxSlots, ContextMenuRecipe, ContextMenuRecipeProps,
        ContextMenuSlots, DropdownMenuRecipe, DropdownMenuRecipeProps, DropdownMenuSlots,
        HoverCardRecipe, HoverCardRecipeProps, HoverCardSlots, PopoverRecipe, PopoverRecipeProps,
        PopoverSlots, SelectRecipe, SelectRecipeProps, SelectSlots, SheetRecipe, SheetRecipeProps,
        SheetSlots, ToastRecipe, ToastRecipeProps, ToastSlots, TooltipRecipe, TooltipRecipeProps,
        TooltipSlots,
    };
    pub use crate::recipes::{
        try_use_recipe_theme, use_recipe_theme, AccordionRecipe, AccordionRecipeProps,
        AccordionSlots, AppShellRecipe, AppShellRecipeProps, AppShellSlots, BadgeRecipe,
        BadgeRecipeProps, BadgeSlots, ButtonRecipe, ButtonRecipeProps, ButtonSlots, CardRecipe,
        CardRecipeProps, CardSlots, CheckboxRecipe, CheckboxRecipeProps, CheckboxSlots,
        CollapsibleRecipe, CollapsibleRecipeProps, CollapsibleSlots, DatePickerRecipe,
        DatePickerRecipeProps, DatePickerSlots, DialogRecipe, DialogRecipeProps, DialogSlots,
        GaugeRecipe, GaugeRecipeProps, GaugeSlots, InputRecipe, InputRecipeProps, InputSlots,
        NavbarRecipe, NavbarRecipeProps, NavbarSlots, ProgressRecipe, ProgressRecipeProps,
        ProgressSlots, RadioGroupRecipe, RadioGroupRecipeProps, RadioGroupSlots, RecipeTheme,
        RecipeThemeProvider, SeparatorRecipe, SeparatorRecipeProps, SeparatorSlots, SliderRecipe,
        SliderRecipeProps, SliderSlots, StylePreset, SwitchRecipe, SwitchRecipeProps, SwitchSlots,
        TableRecipe, TableRecipeProps, TableSlots, TabsRecipe, TabsRecipeProps, TabsSlots,
        ToolbarRecipe, ToolbarRecipeProps, ToolbarSlots,
    };
    pub use crate::presentation::{
        use_presentation_mode, use_presentation_policy, PresentationCaps, PresentationMatch,
        PresentationMode, PresentationPolicy, PresentationPolicyProvider, PresentationRule,
        MAX_PRESENTATION_RULES,
    };
    pub use nativeview_primitives as primitives;
    pub use nativeview_primitives::{
        use_selection_controller, SelectableParagraph, SelectionArea, SelectionController,
        SelectionHandle, SelectionPoint, SelectionRange,
    };
    pub use crate::provider::UiProvider;
    pub use crate::theme::{
        use_system_appearance, use_theme, use_theme_signal, Accent, AppBrand, Appearance,
        ChartPalette, ColorHex, FontStack, PlatformLook, PresentationPresetKey, PresetCodeError,
        Theme, ThemeConfig, ThemeMode, ThemePresetCode, ThemeProvider,
    };
}
