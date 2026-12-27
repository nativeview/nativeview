//! Curated re-exports of the most commonly used `nativeview-ui` components, hooks, and theme tokens.

pub use nativeview_interop::traits::UiDensity;
pub use nativeview_style::{ThemeOverride, TypedStyle};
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
#[cfg(all(feature = "overlays", feature = "virtual-list", feature = "text-input"))]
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
    ItemLoadState, ItemType, LinearLayout, LinearLayoutConfig, MasonryLayout,
    MasonryLayoutConfig, MasonryPlacement, MvcpConfig, NavDirection, OverscanConfig,
    PositioningMode, PrefetchConfig, Px16, Px16Sum, RecyclePoolConfig, RowContent, ScrollEdge,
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
#[cfg(all(feature = "overlays", feature = "text-input"))]
pub use crate::components::Combobox;
#[cfg(feature = "overlays")]
pub use crate::components::{
    add_days, add_months_clamped, add_years_clamped, civil_from_days, days_from_civil,
    days_in_month, default_combobox_filter, end_of_week, host_supports_native_docked_sheet,
    start_of_week, use_sheet_dock, use_sheet_presenter, use_toast, BottomSheet, CalendarCell,
    CalendarMonthGrid, ComboboxAction, ComboboxOption, ComboboxState, DateConstraints, DatePicker,
    DatePickerAction, DatePickerState, DateRange, DateRangeAction, DateRangePicker,
    DateRangePickerState, DateSegment, DateSegmentInput, DateSegmentOrder, Dialog,
    DisabledDatePredicate, DragHandoff, DropdownMenu, HeroTransitionMode, HourCycle, HoverCard,
    HoverCardGroup, MenuItem, Modal, Popover, PresenterEffectConfig, PresenterTransform, RangeEndpoint,
    SegmentKeyOutcome, Select, SelectAction, SelectState, Sheet, SheetCloseKind, SheetConfig,
    SheetDetent, SheetDock, SheetDockHandle, SheetDockMetrics, SheetDockRect, IslandToastViewport,
    SheetEdge,
    SheetHost, SheetLifecycleState, SheetMorphFrame, SheetPresenter, SheetPresenterContext,
    SheetPresenterState, SheetSnapOutcome, SheetState, SheetToken, SheetVariant, TimeOfDay,
    ToastAction, ToastController, ToastItem, ToastLive, ToastMeta,
    ToastOptions, ToastPresentation, ToastProvider, ToastQueue, ToastSurface, ToastVariant,
    ToastViewport, Tooltip, TooltipGroup, HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS,
};
pub use crate::components::{
    active_bg, compute_safe_panes, effective_bottom_inset, estimate_text_width,
    export_document_pdf, export_pdf, hit_test_drop_zone, hover_bg, paginate_document,
    pressure_to_stroke_width, tilt_to_azimuth_altitude, use_default_time_travel,
    use_display_cutout, use_display_feature, use_dock_state, use_effective_bottom_inset,
    use_form_context, use_keyboard_accessory_inset, use_keyboard_insets, use_safe_area_insets,
    use_time_travel, use_tooltip_trigger, use_window_display_cutout, use_window_safe_area_insets,
    use_workbench_state, with_input_states, with_pressable_states, with_subtle_nav_states,
    wrap_text_lines, is_accessory_visible, keyboard_sticky_bottom_offset, AccessoryVisibility,
    AppShell, AttributedText, Avatar, AvatarGroup, Badge, BadgeVariant, Card, CardContent,
    CardDescription, CardFooter, CardHeader, CardTitle, CardVariant, Col, Collapsible,
    CollapsibleTriggerPlacement,
    ComponentWorkbench, ControlAction, DiffSpan, DiffSpanKind, DisplayCutout, DisplayCutoutEdge,
    DisplayCutoutFlags, DisplayCutoutKind, DisplayFeature, DockAction, DockGroupId, DockHandle,
    DockLayout, DockNode, DockPanel, DockPanelRenderer, DockSplitId, DockTreeState, DockZone,
    DocumentBlock, DocumentSpec, Draggable, DropZone, FoldKind, FoldOrientation, FoldPosture,
    FoldablePanes, FoldableProvider, FoldableRect, Form, FormSubmitMethod, FormSubmitPayload,
    KeyboardAccessoryInset, KeyboardAccessoryView, KeyboardAvoidingView, KeyboardInsetFlags,
    KeyboardInsets, KeyboardStickyView, KeyboardToolbar, KeyboardToolbarContent,
    KeyboardToolbarDone, KeyboardToolbarNext, KeyboardToolbarPrev, ListOption, Navbar,
    NvDisplayCutoutRect, PageMargins,
    PagePrimitive, PageSpec, PageTextAlign, PaginatedDocument, PaginatedPage,
    PalmRejectionConfig, PalmRejectionFilter, PdfFont, PredictedStylusSample, PressAction,
    PressActivationKeys, PrintPreview, RangeSlider, RotaryDial, RotaryDialVariant, Row, SafeArea,
    SafeAreaEdges,
    SafeAreaInsets, ScaledRow, Separator, SinglePaneMode, Slider, SliderRange, SliderStyle, Spacer, SpanIndicator,
    ScrollAway, SplitBound, SplitPane, SplitPaneState, Stack, StylusEventDecision, StylusPredictorConfig,
    StylusSample, StylusStrokePredictor, StylusTracker, Table, TableAlign, TableBody,
    TableCell, TableFoot, TableHead, TableHeaderCell, TableHeaderScope, TableRow, TextSpan,
    TextSpanTone, TimeTravelFrame, TimeTravelHandle, TimeTravelInspector, TimeTravelTimeline,
    ToggleAction, Toolbar, ToolbarGroup, ToolbarVariant, TooltipTrigger, TooltipTriggerContext,
    TwoPaneFoldable, WorkbenchHandle, WorkbenchPreset, ZStack, DEFAULT_MAX_TIMELINE_FRAMES,
    DEFAULT_MIN_FOLDABLE_PANE_DP, MAX_DECODE_TIMELINE_FRAMES, MAX_DOCK_DEPTH, MAX_SPLIT_RATIO,
    MIN_SPLIT_RATIO, TIMELINE_MAGIC, TIMELINE_VERSION,
};
#[cfg(feature = "button")]
pub use crate::components::{
    throw_error, throw_ui_error, ui_error, AttachmentItem, AttachmentList, AttachmentPicker,
    AttachmentStatus, Button, ButtonRole, ButtonSize, ButtonValue, ButtonVariant,
    CapturedError, ErrorBoundary as UiErrorBoundary, ErrorBoundaryReset, ErrorContext,
    ErrorFallback, FormSubmitButton, IconButton, NativeButton, Pressable, PressableValue,
    RadioGroup, TabList, TabListVariant, TabPanel, TabTrigger, TabsRoot, UiError, UiErrorReport,
};
#[cfg(feature = "glass")]
pub use nativeview_glass::{
    glass_modifier, GlassEffectContainer, GlassModifier, GlassSpec, GlassVariant, NodeGlassExt,
};
#[cfg(feature = "ai")]
pub use crate::ai::{
    conversation_to_smart_reply_request, should_render_reply_suggestions, use_ai_provider,
    use_reply_suggestions, use_reply_suggestions_with, AiProviderScope, ReplySuggestions,
    ReplySuggestionsState,
};
pub use crate::components::{
    SuggestionBar, SuggestionDisplayMode, SuggestionItem, SuggestionRenderContext,
};
pub use crate::components::{
    compute_inline_diff, compute_line_diff, normalize_sparkline_values, parse_filter_query,
    serialize_filter_query, use_diff_view, use_feed_navigation, use_filter_bar, use_stage_board,
    CollapsedRange, DiffBlock, DiffDocument, DiffHunk, DiffRow, DiffRowKind, DiffStats, DiffView,
    DiffViewHandle, DiffViewMode, DiffViewState, FeedNavAction, FeedNavigationHandle,
    FeedNavigationState, FilterBar, FilterBarHandle, FilterBarState, FilterPreset, FilterToken,
    InlineDiffSegment, LiveFeedBanner, Sparkline, SparklineTone, StageBoard, StageBoardAction,
    StageBoardHandle, StageBoardState, StageCard, StageCardRenderContext, StageColumn, StageCoord,
    StageTone, StatusBucket, StatusLevel, StatusStrip, StatusStripSummary,
};
#[cfg(feature = "text-input")]
pub use crate::components::{
    AutofillHint, ConversationContext, ConversationEntry, ConversationFlags, ConversationKind,
    ConversationParticipant, FormField, FormHiddenField, Input, InputKind, InputMode,
    NativeTextInput, OtpInput, PinInput, PinInputStatus, TextInputEvent, TextInputSpan,
    TextInputSpanFlags, TextInputSpans, TextInputTable, TextInputValue, TextSelection,
};
pub use crate::parts::pin_input::{PinInputGroupSpec, PinInputSize, PinInputVariant};
#[cfg(feature = "checkbox")]
pub use crate::components::{Checkbox, CheckboxState, CheckboxValue, NativeCheckbox};
#[cfg(feature = "toggle")]
pub use crate::components::{NativeSwitch, Switch, ToggleValue};
#[cfg(all(feature = "button", feature = "toggle"))]
pub use crate::components::ThemeStudio;
#[cfg(feature = "color-picker")]
pub use crate::components::{ColorPickerEvent, ColorPickerValue, NativeColorPicker};
#[cfg(feature = "slider")]
pub use crate::components::{NativeSlider, SliderEvent, SliderValue};
#[cfg(feature = "stepper")]
pub use crate::components::{NativeStepper, StepperEvent, StepperValue};
#[cfg(feature = "date-picker")]
pub use crate::components::{DatePickerEvent, DatePickerValue, NativeDatePicker};
#[cfg(feature = "time-picker")]
pub use crate::components::{NativeTimePicker, TimePickerEvent, TimePickerValue};
#[cfg(feature = "segmented-control")]
pub use crate::components::{
    NativeSegmentedControl, SegmentOptionItem, SegmentedControlEvent, SegmentedControlValue,
    SegmentedOptions,
};
#[cfg(feature = "select")]
pub use crate::components::{
    NativeSelect, SelectEvent, SelectOptionItem, SelectOptions, SelectValue,
};
pub use crate::components::{SegmentedControl, Stepper, TimePicker};
#[cfg(feature = "charts")]
pub use crate::components::{ChartSelection, ChartView};
pub use crate::components::{
    parse_iso_date, use_document_reader, use_facet_rail, use_pagination, use_version_timeline,
    ActiveFilterChip, DocumentReader, DocumentReaderAction, DocumentReaderHandle,
    DocumentReaderState, FacetGroup, FacetOption, FacetRail, FacetRailHandle, FacetRailState,
    OutlineItem, PageSlot, Pagination, PaginationHandle, PaginationState, ReaderBadge, ReaderBlock,
    ReaderBlockRenderContext, RevisionStatus, RevisionStop, VersionTimeline, VersionTimelineAction,
    VersionTimelineHandle, VersionTimelineMode, VersionTimelineState,
};
#[cfg(feature = "date-text")]
pub use crate::components::{DateText, DateTextMode};
#[cfg(feature = "gauge")]
pub use crate::components::{Gauge, GaugeStyle};
#[cfg(feature = "animated-icons")]
pub use crate::components::{
    compile_icon_slots, provide_animated_icon_registry, AnimatedIcon, AnimatedIconDef,
    AnimatedIconFlags, AnimatedIconPack, AnimatedIconRegistry, AnimatedIconSource,
    AnimatedIconTrigger, IconRenderingMode, IconStyleVariant, OwnedAnimatedIconPack,
    ResolvedAnimatedIcon, StaticAnimatedIconPack,
};
#[cfg(all(feature = "animated-icons", not(feature = "icons")))]
pub use crate::components::IconSize;
#[cfg(feature = "icons")]
pub use crate::components::{
    icon_modifier, provide_icon_registry, themed_icon, Icon, IconDef, IconFlags, IconPack, IconRegistry,
    IconSize, IconSource, OwnedIconPack, ResolvedIcon, StaticIconPack,
};
#[cfg(feature = "image")]
pub use crate::components::{Framing, Image, ImageFit, ImageSampling, ImageSrc, ObjectPosition, ViewBox};
#[cfg(feature = "linking")]
pub use crate::components::{
    external_link_modifier, link_href_modifier, link_modifier, open_external_url,
    provide_linking_backend, Link, LinkRel, LinkTarget, LinkValue,
};
#[cfg(feature = "progress")]
pub use crate::components::{NativeProgress, Progress, ProgressValue};
pub use nativeview_accessibility::{
    AriaSortDirection, SetSemantics, TableSemantics, TableSortDirection,
};
pub use crate::typeahead::{TypeaheadBuffer, DEFAULT_TYPEAHEAD_TIMEOUT_MS};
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
    compute_overlay_position, point_in_buffered_safe_polygon, point_in_safe_polygon, Alignment,
    ComputedPosition, Placement, Point, PositionOptions, Rect, Side, Size, Viewport,
};
#[cfg(feature = "overlays")]
pub use nativeview_primitives::hover_corridor::{
    CorridorConfig, CorridorDecision, HoverCorridor, HoverCorridorController, PointerSample,
};
#[cfg(feature = "shortcuts")]
pub use crate::shortcuts::{
    use_is_apple_platform, use_platform_key_style, use_shortcut, KeyTrigger, ModFlags,
    NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle, ShortcutHint, ShortcutInputPolicy,
    ShortcutProvider, ShortcutScope, ShortcutSpec,
};
#[cfg(feature = "spatial-focus")]
pub use crate::spatial_focus::*;
#[cfg(feature = "adaptive-paint")]
pub use crate::surface::{
    AdaptiveColor, AdaptiveNodeExt, AdaptivePaint, AdaptivePaintSpec, AdaptiveStyleExt,
    AdaptiveSurfaceStyleExt, SemanticTone, SystemColor, TypedStyleAdaptiveExt,
};
pub use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(feature = "overlays")]
pub use crate::recipes::{
    BottomSheetRecipe, BottomSheetRecipeProps, BottomSheetSlots, ComboboxRecipe,
    ComboboxRecipeProps, ComboboxSlots, ContextMenuRecipe, ContextMenuRecipeProps,
    ContextMenuSlots, DropdownMenuRecipe, DropdownMenuRecipeProps, DropdownMenuSlots,
    HoverCardRecipe, HoverCardRecipeProps, HoverCardSlots, PopoverRecipe, PopoverRecipeProps,
    PopoverSlots, SelectRecipe, SelectRecipeProps, SelectSlots, SheetDockRecipe,
    SheetDockRecipeProps, SheetDockSlots, SheetRecipe, SheetRecipeProps, SheetSlots, ToastRecipe,
    ToastRecipeProps, ToastSlots, TooltipRecipe, TooltipRecipeProps, TooltipSlots,
};
#[cfg(feature = "button")]
pub use crate::recipes::{
    ButtonRecipe, ButtonRecipeProps, ButtonSlots, IconButtonRecipe, IconButtonRecipeProps,
    IconButtonSlots,
};
pub use crate::recipes::{
    try_use_recipe_theme, use_recipe_theme, AccordionRecipe, AccordionRecipeProps,
    AccordionSlots, AppShellRecipe, AppShellRecipeProps, AppShellSlots, BadgeRecipe,
    BadgeRecipeProps, BadgeSlots, CardRecipe, CardRecipeProps, CardSlots, CheckboxRecipe,
    CheckboxRecipeProps, CheckboxSlots, CollapsibleRecipe, CollapsibleRecipeProps,
    CollapsibleSlots, DatePickerRecipe, DatePickerRecipeProps, DatePickerSlots, DialogRecipe,
    DialogRecipeProps, DialogSlots, GaugeRecipe, GaugeRecipeProps, GaugeSlots, InputRecipe,
    InputRecipeProps, InputSlots, NavbarRecipe, NavbarRecipeProps, NavbarSlots, PinInputRecipe,
    PinInputRecipeProps, PinInputRecipeSlots, PinInputSlots, ProgressRecipe,
    ProgressRecipeProps, ProgressSlots, RadioGroupRecipe, RadioGroupRecipeProps,
    RadioGroupSlots, RecipeTheme, RecipeThemeProvider, SeparatorRecipe, SeparatorRecipeProps,
    SeparatorSlots, SliderRecipe, SliderRecipeProps, SliderSlots, SwitchRecipe,
    SwitchRecipeProps, SwitchSlots, TableRecipe, TableRecipeProps, TableSlots, TabsRecipe,
    TabsRecipeProps, TabsSlots, ToolbarRecipe, ToolbarRecipeProps, ToolbarSlots,
};
pub use crate::presentation::{
    use_leaf_presentation_mode, use_overlay_presentation, use_presentation_mode, use_presentation_policy, PresentationCaps, PresentationMatch,
    PresentationMode, PresentationPolicy, PresentationPolicyProvider, PresentationRule,
    MAX_PRESENTATION_RULES,
};
pub use nativeview_primitives as primitives;
pub use nativeview_primitives::{
    use_selection_controller, SelectableParagraph, SelectionArea, SelectionController,
    SelectionHandle, SelectionPoint, SelectionRange,
};
pub use crate::provider::UiProvider;
#[cfg(feature = "charts")]
pub use crate::theme::ChartPalette;
pub use crate::theme::{
    use_system_appearance, use_theme, use_theme_signal, Accent, Appearance, ChromeMaterial,
    ColorHex, FontStack, PlatformLook, Polarity, PresentationPresetKey, PresetCodeError, Skin,
    TenantBrand, Theme, ThemeConfig, ThemeMode, ThemePresetCode, ThemeProvider,
};
