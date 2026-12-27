//! Complete accessible component catalog built on `nativeview-view`.

pub mod canvas_viewport;
pub mod code_editor;
pub mod command_palette;
pub(crate) mod control_chrome;
#[cfg(feature = "virtual-list")]
pub mod data_grid;
pub mod date;
pub mod diff_view;
pub mod document;
pub mod document_reader;
pub mod feedback;
pub mod filter_bar;
pub(crate) mod html_tables;
pub mod inputs;
pub mod interactive;
pub mod layout;
pub mod live_feed;
#[cfg(feature = "overlays")]
pub mod overlays;
pub mod pagination;
pub mod pan;
pub mod passage_links;
pub mod primitives;
pub mod roles;
pub mod selection;
pub mod stage_board;
pub mod status_strip;
pub mod stylus;
pub mod table;
#[cfg(all(feature = "button", feature = "toggle"))]
pub mod theme_studio;
pub mod tree_view;
pub mod version_timeline;
#[cfg(feature = "virtual-list")]
pub(crate) mod virtual_window;
pub mod workbench;

pub use inputs::{
    actions, drag_drop, form_view, forms, range_slider, rotary_dial, slider, slider_state, stepper,
    suggestions,
};
#[cfg(feature = "button")]
pub use inputs::{attachment_picker, radio};
#[cfg(feature = "checkbox")]
pub use inputs::native_checkbox;
#[cfg(feature = "color-picker")]
pub use inputs::native_color_picker;
#[cfg(feature = "slider")]
pub use inputs::native_slider;
#[cfg(feature = "stepper")]
pub use inputs::native_stepper;
#[cfg(feature = "toggle")]
pub use inputs::native_switch;
#[cfg(feature = "text-input")]
pub use inputs::pin_input;
#[cfg(feature = "text-input")]
pub use inputs::text as text_input;
pub use selection::listbox;
pub use selection::segmented_control;
#[cfg(feature = "segmented-control")]
pub use selection::native_segmented_control;
#[cfg(feature = "select")]
pub use selection::native_select;
#[cfg(all(feature = "overlays", feature = "text-input"))]
pub use selection::combobox;
#[cfg(feature = "overlays")]
pub use selection::{combobox_state, select, select_state};
#[cfg(feature = "date-picker")]
pub use date::native_date_picker;
#[cfg(feature = "time-picker")]
pub use date::native_time_picker;
pub use date::time_picker;
#[cfg(feature = "overlays")]
pub use date::{
    calendar as date_picker_calendar, grid as date_picker_grid, input as date_picker_input,
    picker as date_picker, range_state as date_picker_range_state, state as date_picker_state,
};
#[cfg(feature = "overlays")]
pub use overlays::{bottom_sheet, context_menu, dropdown, hover_card, sheet};
pub use feedback::tooltip;
#[cfg(feature = "button")]
pub use feedback::error_boundary;
#[cfg(feature = "overlays")]
pub use feedback::toast;
#[cfg(feature = "motion")]
pub use layout::disclosure;
#[cfg(feature = "button")]
pub use layout::tabs;
pub use layout::{
    collapsible, dock, foldable, keyboard, navbar, safe_area, split_pane, split_pane_state,
    titlebar,
};
pub use layout::scroll_away::ScrollAway;
pub use titlebar::{use_titlebar_insets, TitlebarInsetsProvider, WindowTitlebar};
pub use foldable::{
    compute_safe_panes, use_display_feature, DisplayFeature, FoldKind, FoldOrientation,
    FoldPosture, FoldablePanes, FoldableProvider, FoldableRect, SinglePaneMode, TwoPaneFoldable,
    DEFAULT_MIN_FOLDABLE_PANE_DP,
};
pub use stylus::{
    pressure_to_stroke_width, tilt_to_azimuth_altitude, PalmRejectionConfig, PalmRejectionFilter,
    PredictedStylusSample, StylusEventDecision, StylusPredictorConfig, StylusSample,
    StylusStrokePredictor, StylusTracker,
};
pub use workbench::{
    use_default_time_travel, use_time_travel, use_workbench_state, ComponentWorkbench,
    TimeTravelFrame, TimeTravelHandle, TimeTravelInspector, TimeTravelLoadError,
    TimeTravelTimeline, WorkbenchHandle, WorkbenchPreset, DEFAULT_MAX_TIMELINE_FRAMES,
    MAX_DECODE_TIMELINE_FRAMES, MAX_FRAME_LABEL_BYTES, MAX_FRAME_SNAPSHOT_BYTES, TIMELINE_MAGIC,
    TIMELINE_VERSION,
};
pub use dock::{
    hit_test_drop_zone, use_dock_state, DockAction, DockGroupId, DockHandle, DockLayout, DockNode,
    DockPanel, DockPanelRenderer, DockSplitId, DockTreeState, DockZone, MAX_DOCK_DEPTH,
    MAX_SPLIT_RATIO, MIN_SPLIT_RATIO,
};
pub use document::{
    estimate_text_width, export_document_pdf, export_pdf, paginate_document, wrap_text_lines,
    DocumentBlock, DocumentSpec, PageMargins, PagePrimitive, PageSpec, PageTextAlign,
    PaginatedDocument, PaginatedPage, PdfFont, PrintPreview,
};

pub use canvas_viewport::{
    use_infinite_canvas, CanvasCamera, CanvasItem, CanvasItemRenderer, CanvasKeyAction,
    CanvasPoint, CanvasRect, CanvasWheelBehavior, HasCanvasBounds, InfiniteCanvas,
    InfiniteCanvasHandle, InfiniteCanvasState, DEFAULT_KEYBOARD_PAN_STEP,
    DEFAULT_KEYBOARD_ZOOM_FACTOR, DEFAULT_MAX_ZOOM, DEFAULT_MIN_ZOOM,
    DEFAULT_WHEEL_ZOOM_SENSITIVITY,
};
#[cfg(feature = "virtual-list")]
pub use code_editor::CodeEditor;
pub use code_editor::{
    resolve_line_spans, use_code_editor, use_code_editor_with, CodeEditorAction,
    CodeEditorConfig, CodeEditorHandle, CodeEditorState, CodeSelection, CodeSpan, CodeTokenKind,
    LineTokenizer, PieceTable,
};
#[cfg(all(feature = "overlays", feature = "virtual-list", feature = "text-input"))]
pub use command_palette::CommandPalette;
pub use command_palette::{
    fuzzy_score, CommandItem, CommandPaletteAction, CommandPaletteState, COMMAND_PALETTE_PAGE_STEP,
};
#[cfg(feature = "virtual-list")]
pub use data_grid::{
    encode_range_csv, encode_range_delimited, encode_range_tsv, parse_csv_grid,
    parse_delimited_grid, parse_tsv_grid, use_data_grid, CellCoord, CellRange, DataGrid,
    DataGridAction, DataGridCellRenderer, DataGridColumn, DataGridHandle, DataGridSort,
    DataGridState, DataGridViewportSlice, DEFAULT_DATA_GRID_COL_WIDTH,
    DEFAULT_DATA_GRID_ROW_HEIGHT, MAX_DATA_GRID_COL_WIDTH, MIN_DATA_GRID_COL_WIDTH,
};
pub use actions::{
    Badge, BadgeVariant, ControlAction, PressAction, PressActivationKeys, ToggleAction,
};
#[cfg(feature = "button")]
pub use actions::{
    Button, ButtonRole, ButtonSize, ButtonValue, ButtonVariant, IconButton, NativeButton,
    Pressable, PressableValue,
};
#[cfg(feature = "button")]
pub use attachment_picker::{AttachmentItem, AttachmentList, AttachmentPicker, AttachmentStatus};
#[cfg(feature = "overlays")]
pub use bottom_sheet::BottomSheet;
#[cfg(all(feature = "overlays", feature = "text-input"))]
pub use combobox::Combobox;
#[cfg(feature = "overlays")]
pub use combobox_state::{
    default_combobox_filter, ComboboxAction, ComboboxOption, ComboboxState,
};
#[cfg(feature = "overlays")]
pub use date_picker::{
    add_days, add_months_clamped, add_years_clamped, civil_from_days, days_from_civil,
    days_in_month, end_of_week, start_of_week, CalendarCell, CalendarMonthGrid, DateConstraints,
    DatePicker, DatePickerAction, DatePickerState, DateRange, DateRangeAction, DateRangePicker,
    DateRangePickerState, DateSegment, DateSegmentInput, DateSegmentOrder, DisabledDatePredicate,
    HourCycle, RangeEndpoint, SegmentKeyOutcome, TimeOfDay,
};
#[cfg(feature = "motion")]
pub use disclosure::{Accordion, AccordionItem, Disclosure, DisclosureSpring};
pub use collapsible::{Collapsible, CollapsibleTriggerPlacement};
pub use navbar::{Navbar, Toolbar, ToolbarGroup, ToolbarVariant};
pub use drag_drop::{Draggable, DropZone};
#[cfg(feature = "overlays")]
pub use dropdown::{DropdownMenu, MenuItem};
#[cfg(feature = "button")]
pub use error_boundary::{
    throw_error, throw_ui_error, ui_error, CapturedError, ErrorBoundary, ErrorBoundaryReset,
    ErrorContext, ErrorFallback, UiError, UiErrorReport,
};
pub use form_view::{use_form_context, Form, FormSubmitMethod, FormSubmitPayload};
#[cfg(feature = "text-input")]
pub use form_view::{FormField, FormHiddenField};
#[cfg(feature = "button")]
pub use form_view::FormSubmitButton;
#[cfg(feature = "checkbox")]
pub use forms::{Checkbox, CheckboxState};
#[cfg(feature = "text-input")]
pub use forms::Input;
#[cfg(feature = "toggle")]
pub use forms::Switch;
#[cfg(feature = "checkbox")]
pub use native_checkbox::{CheckboxValue, NativeCheckbox};
#[cfg(feature = "color-picker")]
pub use native_color_picker::{ColorPickerEvent, ColorPickerValue, NativeColorPicker};
#[cfg(feature = "slider")]
pub use native_slider::{NativeSlider, SliderEvent, SliderValue};
#[cfg(feature = "stepper")]
pub use native_stepper::{NativeStepper, StepperEvent, StepperValue};
#[cfg(feature = "date-picker")]
pub use native_date_picker::{DatePickerEvent, DatePickerValue, NativeDatePicker};
#[cfg(feature = "time-picker")]
pub use native_time_picker::{NativeTimePicker, TimePickerEvent, TimePickerValue};
#[cfg(feature = "segmented-control")]
pub use native_segmented_control::{
    NativeSegmentedControl, SegmentOptionItem, SegmentedControlEvent, SegmentedControlValue,
    SegmentedOptions,
};
#[cfg(feature = "select")]
pub use native_select::{NativeSelect, SelectEvent, SelectOptionItem, SelectOptions, SelectValue};
#[cfg(feature = "toggle")]
pub use native_switch::{NativeSwitch, ToggleValue};
#[cfg(feature = "text-input")]
pub use inputs::auto_resize::AutoResizeTextarea;
pub use inputs::{PinInputGroupSpec, PinInputSize, PinInputVariant};
#[cfg(feature = "text-input")]
pub use inputs::{OtpInput, PinInput, PinInputStatus};
#[cfg(feature = "text-input")]
pub use text_input::{
    AutofillHint, ConversationContext, ConversationEntry, ConversationFlags, ConversationKind,
    ConversationParticipant, InputKind, InputMode, NativeTextInput, TextInputEvent, TextInputSpan,
    TextInputSpanFlags, TextInputSpans, TextInputTable, TextInputValue, TextSelection,
};
pub use suggestions::{
    SuggestionBar, SuggestionDisplayMode, SuggestionItem, SuggestionRenderContext,
};
pub use interactive::{
    active_bg, hover_bg, with_input_states, with_pressable_states, with_subtle_nav_states,
};
pub use keyboard::accessory::{
    is_accessory_visible, AccessoryVisibility, KeyboardAccessoryView,
};
pub use keyboard::avoiding::{
    effective_bottom_inset, use_effective_bottom_inset, use_keyboard_accessory_inset,
    use_keyboard_insets, KeyboardAccessoryInset, KeyboardAvoidingView, KeyboardInsetFlags,
    KeyboardInsets,
};
pub use keyboard::sticky::{keyboard_sticky_bottom_offset, KeyboardStickyView};
pub use keyboard::toolbar::{
    KeyboardToolbar, KeyboardToolbarContent, KeyboardToolbarDone, KeyboardToolbarNext,
    KeyboardToolbarPrev,
};
pub use safe_area::{
    use_display_cutout, use_safe_area_insets, use_window_display_cutout,
    use_window_safe_area_insets, AppShell, DisplayCutout, DisplayCutoutEdge, DisplayCutoutFlags,
    DisplayCutoutKind, NvDisplayCutoutRect, SafeArea, SafeAreaEdges, SafeAreaInsets,
};
pub use layout::{
    Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle, CardVariant, Col, Row,
    ScaledRow, Separator, Spacer, Stack, ZStack,
};
pub use listbox::{first_enabled_index, last_enabled_index, step_enabled_index, ListOption};
#[cfg(feature = "overlays")]
pub use overlays::{
    ContextMenu, Dialog, HoverCard, HoverCardGroup, Modal, Popover, Tooltip, TooltipGroup,
    HOVER_CARD_CLOSE_DELAY_MS,
    HOVER_CARD_OPEN_DELAY_MS,
};
pub use pan::{PanEvent, PanNodeExt, PanPhase};
pub use primitives::avatar::{initials, Avatar, AvatarGroup};
pub use primitives::{
    AttributedText, DiffSpan, DiffSpanKind, SpanIndicator, TextSpan, TextSpanTone,
};
#[cfg(feature = "charts")]
pub use primitives::{ChartSelection, ChartView};
#[cfg(feature = "date-text")]
pub use primitives::{DateText, DateTextMode};
#[cfg(feature = "dial")]
pub use primitives::{GradientStop, Dial, DialMarker, DialPaint, DialScale, DialShape};
#[cfg(feature = "gauge")]
pub use primitives::{Gauge, GaugeStyle};
#[cfg(feature = "animated-icons")]
pub use primitives::{
    compile_icon_slots, provide_animated_icon_registry, AnimatedIcon, AnimatedIconDef,
    AnimatedIconFlags, AnimatedIconPack, AnimatedIconRegistry, AnimatedIconSource,
    AnimatedIconTrigger, IconRenderingMode, IconStyleVariant, OwnedAnimatedIconPack,
    ResolvedAnimatedIcon, StaticAnimatedIconPack,
};
#[cfg(all(feature = "animated-icons", not(feature = "icons")))]
pub use primitives::IconSize;
#[cfg(feature = "icons")]
pub use primitives::{
    icon_modifier, provide_icon_registry, themed_icon, Icon, IconDef, IconFlags, IconPack, IconRegistry,
    IconSize, IconSource, OwnedIconPack, ResolvedIcon, StaticIconPack,
};
#[cfg(feature = "image")]
pub use primitives::{Framing, Image, ImageFit, ImageSampling, ImageSrc, ObjectPosition, ViewBox};
#[cfg(feature = "linking")]
pub use primitives::{
    external_link_modifier, link_href_modifier, link_modifier, open_external_url,
    provide_linking_backend, Link, LinkRel, LinkTarget, LinkValue, LinkingBackend, LinkingService,
};
#[cfg(feature = "progress")]
pub use primitives::{NativeProgress, Progress, ProgressValue};
#[cfg(feature = "button")]
pub use radio::{radio_nav_index, radio_tab_stop, RadioGroup};
#[cfg(feature = "overlays")]
pub use select::Select;
#[cfg(feature = "overlays")]
pub use select_state::{enabled_index_of, SelectAction, SelectState, SELECT_PAGE_STEP};
pub use range_slider::RangeSlider;
pub use rotary_dial::{RotaryDial, RotaryDialVariant};
pub use segmented_control::SegmentedControl;
pub use slider::Slider;
pub use inputs::slider_fluid::SliderStyle;
pub use slider_state::{parse_slider_key, pick_range_thumb, SliderKeyStep, SliderRange};
pub use stepper::Stepper;
pub use time_picker::TimePicker;
pub use tooltip::{use_tooltip_trigger, TooltipTrigger, TooltipTriggerContext};
#[cfg(feature = "overlays")]
pub use nativeview_primitives::hover_intent::{
    TOOLTIP_CLOSE_DELAY_MS, TOOLTIP_OPEN_DELAY_MS, WARM_GROUP_WINDOW_MS,
};
#[cfg(feature = "overlays")]
pub use sheet::{
    host_supports_native_docked_sheet, use_sheet_dock, use_sheet_presenter, DragHandoff,
    HeroTransitionMode, PresenterEffectConfig, PresenterTransform, Sheet, SheetCloseKind,
    SheetConfig, SheetDetent, SheetDock, SheetDockHandle, SheetDockMetrics, SheetDockRect,
    SheetEdge, SheetHost,
    SheetLifecycleState, SheetMorphFrame, SheetPresenter, SheetPresenterContext,
    SheetPresenterState, SheetSnapOutcome, SheetState, SheetToken, SheetVariant,
};
pub use split_pane::{SplitBound, SplitPane, SplitPaneState};
pub use table::{
    Table, TableAlign, TableBody, TableCell, TableFoot, TableHead, TableHeaderCell,
    TableHeaderScope, TableRow,
};
#[cfg(all(feature = "button", feature = "toggle"))]
pub use theme_studio::ThemeStudio;
#[cfg(feature = "button")]
pub use tabs::{TabList, TabListVariant, TabPanel, TabTrigger, TabsRoot};
#[cfg(feature = "overlays")]
pub use feedback::island_toast::IslandToastViewport;
#[cfg(feature = "overlays")]
pub use toast::{
    use_toast, ToastAction, ToastController, ToastItem, ToastLive, ToastMeta, ToastOptions,
    ToastPresentation, ToastProvider, ToastQueue, ToastSurface, ToastVariant, ToastViewport,
};
#[cfg(feature = "virtual-list")]
pub use tree_view::TreeView;
pub use tree_view::{TreeKeyAction, TreeNode, TreeViewState, VisibleTreeRow};
pub use diff_view::{
    compute_inline_diff, compute_line_diff, use_diff_view, CollapsedRange, DiffBlock, DiffDocument,
    DiffHunk, DiffRow, DiffRowKind, DiffStats, DiffView, DiffViewHandle, DiffViewMode,
    DiffViewState, InlineDiffSegment,
};
pub use status_strip::{
    normalize_sparkline_values, Sparkline, SparklineTone, StatusBucket, StatusLevel, StatusStrip,
    StatusStripSummary,
};
pub use filter_bar::{
    parse_filter_query, serialize_filter_query, use_filter_bar, FilterBar, FilterBarHandle,
    FilterBarState, FilterPreset, FilterToken,
};
pub use stage_board::{
    use_stage_board, StageBoard, StageBoardAction, StageBoardHandle, StageBoardState, StageCard,
    StageCardRenderContext, StageColumn, StageCoord, StageTone,
};
pub use live_feed::{
    use_feed_navigation, FeedNavAction, FeedNavigationHandle, FeedNavigationState, LiveFeedBanner,
};
pub use version_timeline::{
    parse_iso_date, use_version_timeline, RevisionStatus, RevisionStop, VersionTimeline,
    VersionTimelineAction, VersionTimelineHandle, VersionTimelineMode, VersionTimelineState,
};
pub use document_reader::{
    use_document_reader, DocumentReader, DocumentReaderAction, DocumentReaderHandle,
    DocumentReaderState, OutlineItem, ReaderBadge, ReaderBlock, ReaderBlockRenderContext,
};
pub use pagination::{
    use_facet_rail, use_pagination, ActiveFilterChip, FacetGroup, FacetOption, FacetRail,
    FacetRailHandle, FacetRailState, PageSlot, Pagination, PaginationHandle, PaginationState,
};
