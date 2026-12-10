//! Complete accessible component catalog built on `nativeview-view`.

pub mod canvas_viewport;
pub mod code_editor;
pub mod command_palette;
pub(crate) mod control_chrome;
#[cfg(feature = "virtual-list")]
pub mod data_grid;
pub mod date;
pub mod document;
pub mod feedback;
pub(crate) mod html_tables;
pub mod inputs;
pub mod interactive;
pub mod layout;
#[cfg(feature = "overlays")]
pub mod overlays;
pub mod pan;
pub mod primitives;
pub mod roles;
pub mod selection;
pub mod stylus;
pub mod table;
pub mod tree_view;
#[cfg(feature = "virtual-list")]
pub mod virtual_list;
pub mod workbench;

pub use inputs::{
    actions, attachment_picker, drag_drop, form_view, forms, native_checkbox, native_color_picker,
    native_slider, native_stepper, native_switch, radio, range_slider, slider, slider_state,
    text as text_input,
};
pub use selection::{listbox, native_segmented_control, native_select};
#[cfg(feature = "overlays")]
pub use selection::{combobox, combobox_state, select, select_state};
pub use date::{native_date_picker, native_time_picker};
#[cfg(feature = "overlays")]
pub use date::{
    calendar as date_picker_calendar, grid as date_picker_grid, input as date_picker_input,
    picker as date_picker, range_state as date_picker_range_state, state as date_picker_state,
};
#[cfg(feature = "overlays")]
pub use overlays::{bottom_sheet, bottom_sheet_state, context_menu, dropdown, hover_card, sheet};
pub use feedback::{error_boundary, tooltip};
#[cfg(feature = "overlays")]
pub use feedback::{toast, tooltip_state};
#[cfg(feature = "motion")]
pub use layout::disclosure;
pub use layout::{
    collapsible, dock, foldable, keyboard_avoiding, navbar, safe_area, split_pane,
    split_pane_state, tabs, titlebar,
};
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
#[cfg(all(feature = "overlays", feature = "virtual-list"))]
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
    Badge, BadgeVariant, Button, ButtonRole, ButtonSize, ButtonValue, ButtonVariant, ControlAction,
    IconButton, NativeButton, PressAction, PressActivationKeys, Pressable, PressableValue,
    ToggleAction,
};
pub use attachment_picker::{AttachmentItem, AttachmentList, AttachmentPicker, AttachmentStatus};
#[cfg(feature = "overlays")]
pub use bottom_sheet::{
    BottomSheet, BottomSheetState, DragHandoff, SheetDetent, SheetSnapOutcome,
};
#[cfg(feature = "overlays")]
pub use combobox::{
    default_combobox_filter, Combobox, ComboboxAction, ComboboxOption, ComboboxState,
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
pub use collapsible::Collapsible;
pub use navbar::{Navbar, Toolbar, ToolbarGroup, ToolbarVariant};
pub use drag_drop::{Draggable, DropZone};
#[cfg(feature = "overlays")]
pub use dropdown::{DropdownMenu, MenuItem};
pub use error_boundary::{
    throw_error, throw_ui_error, ui_error, CapturedError, ErrorBoundary, ErrorBoundaryReset,
    ErrorContext, ErrorFallback, UiError, UiErrorReport,
};
pub use form_view::{
    use_form_context, Form, FormField, FormHiddenField, FormSubmitButton, FormSubmitMethod,
    FormSubmitPayload,
};
pub use forms::{Checkbox, CheckboxState, Input, Switch};
pub use native_checkbox::{CheckboxValue, NativeCheckbox};
pub use native_color_picker::{ColorPickerEvent, ColorPickerValue, NativeColorPicker};
pub use native_slider::{NativeSlider, SliderEvent, SliderValue};
pub use native_stepper::{NativeStepper, StepperEvent, StepperValue};
pub use native_date_picker::{DatePickerEvent, DatePickerValue, NativeDatePicker};
pub use native_time_picker::{NativeTimePicker, TimePickerEvent, TimePickerValue};
pub use native_segmented_control::{
    NativeSegmentedControl, SegmentOptionItem, SegmentedControlEvent, SegmentedControlValue,
    SegmentedOptions,
};
pub use native_select::{NativeSelect, SelectEvent, SelectOptionItem, SelectOptions, SelectValue};
pub use native_switch::{NativeSwitch, ToggleValue};
pub use text_input::{
    AutofillHint, InputKind, InputMode, TextInput, TextInputEvent, TextInputSpan,
    TextInputSpanFlags, TextInputSpans, TextInputTable, TextInputValue, TextSelection,
};
pub use interactive::{
    active_bg, hover_bg, with_input_states, with_pressable_states, with_subtle_nav_states,
};
pub use keyboard_avoiding::{
    effective_bottom_inset, use_effective_bottom_inset, use_keyboard_insets, KeyboardAvoidingView,
    KeyboardInsetFlags, KeyboardInsets,
};
pub use safe_area::{
    use_safe_area_insets, use_window_safe_area_insets, AppShell, SafeArea, SafeAreaEdges,
    SafeAreaInsets,
};
pub use layout::{Card, CardVariant, Col, Row, ScaledRow, Separator, Spacer, Stack, ZStack};
pub use listbox::{first_enabled_index, last_enabled_index, step_enabled_index, ListOption};
#[cfg(feature = "overlays")]
pub use overlays::{
    menu_item_id_from_native, provide_native_context_menu_provider, ContextMenu, Dialog, HoverCard,
    Modal, NativeContextMenuCallbacks, NativeContextMenuDispatcher, NativeContextMenuItem,
    NativeContextMenuProvider, NativeContextMenuRequest, Popover, Tooltip,
    HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS,
};
pub use pan::{PanEvent, PanNodeExt, PanPhase};
pub use primitives::{
    external_link_modifier, icon_modifier, link_href_modifier, link_modifier, open_external_url,
    provide_icon_registry, provide_linking_backend, AttributedText, ChartSelection, ChartView,
    DateText, DateTextMode, DiffSpan, DiffSpanKind, Gauge, GaugeStyle, Icon, IconDef, IconFlags,
    IconPack, IconRegistry, IconSize, IconSource, Image, ImageFit, ImageSampling, ImageSrc, Link,
    LinkRel, LinkTarget, LinkValue, LinkingBackend, LinkingService, NativeProgress, OwnedIconPack,
    Progress, ProgressValue, ResolvedIcon, SpanIndicator, StaticIconPack, TextSpan, TextSpanTone,
};
pub use radio::{radio_nav_index, radio_tab_stop, RadioGroup};
#[cfg(feature = "overlays")]
pub use select::Select;
#[cfg(feature = "overlays")]
pub use select_state::{enabled_index_of, SelectAction, SelectState, SELECT_PAGE_STEP};
pub use range_slider::RangeSlider;
pub use slider::Slider;
pub use slider_state::{parse_slider_key, pick_range_thumb, SliderKeyStep, SliderRange};
pub use tooltip::{use_tooltip_trigger, TooltipTrigger, TooltipTriggerContext};
#[cfg(feature = "overlays")]
pub use tooltip_state::{
    TooltipDelayAction, TooltipDelayState, TooltipTriggerState, DEFAULT_OPEN_DELAY_MS,
    HOVER_GRACE_MS, WARM_GROUP_WINDOW_MS,
};
#[cfg(feature = "overlays")]
pub use sheet::{Sheet, SheetSide};
pub use split_pane::{SplitBound, SplitPane, SplitPaneState};
pub use table::{
    Table, TableAlign, TableBody, TableCell, TableFoot, TableHead, TableHeaderCell,
    TableHeaderScope, TableRow,
};
pub use tabs::{TabList, TabPanel, TabTrigger, TabsRoot};
#[cfg(feature = "overlays")]
pub use toast::{
    use_toast, ToastController, ToastItem, ToastLive, ToastOptions, ToastProvider, ToastQueue,
    ToastVariant, ToastViewport,
};
#[cfg(feature = "virtual-list")]
pub use tree_view::TreeView;
pub use tree_view::{TreeKeyAction, TreeNode, TreeViewState, VisibleTreeRow};
#[cfg(feature = "virtual-list")]
pub use virtual_list::{
    columns_for_width, compute_sticky_header, resolve_grid_row_heights, FenwickHeightTree,
    HeightsRevision, RowHeights, ScrollAlign, StickyHeaderState, VirtualGrid, VirtualGridSlice,
    VirtualGridState, VirtualList, VirtualListState, VirtualSlice,
};
