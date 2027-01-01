//! Crate-root public re-exports for `nativeview-ui`.

#[cfg(feature = "ai")]
pub use crate::ai::{
    AiProviderScope, ReplySuggestions, ReplySuggestionsState, conversation_to_smart_reply_request,
    should_render_reply_suggestions, use_ai_provider, use_reply_suggestions,
    use_reply_suggestions_with,
};
#[cfg(all(feature = "overlays", feature = "button"))]
pub use crate::components::AlertDialog;
#[cfg(feature = "virtual-list")]
pub use crate::components::CodeEditor;
#[cfg(all(feature = "overlays", feature = "text-input"))]
pub use crate::components::Combobox;
#[cfg(all(feature = "overlays", feature = "virtual-list", feature = "text-input"))]
pub use crate::components::CommandPalette;
#[cfg(all(feature = "animated-icons", not(feature = "icons")))]
pub use crate::components::IconSize;
#[cfg(all(feature = "text-input", feature = "button"))]
pub use crate::components::PasswordInput;
#[cfg(all(feature = "button", feature = "toggle"))]
pub use crate::components::ThemeStudio;
#[cfg(feature = "virtual-list")]
pub use crate::components::TreeView;
pub use crate::components::color_area_picker::{
    ColorAreaControl, ColorAreaFormat, ColorAreaHandle, ColorAreaKeyOutcome, ColorAreaPicker,
    ColorHsva, DEFAULT_COLOR_AREA_WIDTH_PX, apply_color_area_key, color_rgba_to_hsva,
    format_alpha_valuetext, format_hex_string, format_hue_valuetext, format_surface_valuetext,
    hsva_from_alpha_norm, hsva_from_hue_norm, hsva_from_surface_norm, hsva_to_color_rgba, hue_name,
    hue_rainbow_colors, parse_color_input, use_color_area,
};
#[cfg(feature = "text-input")]
pub use crate::components::craft::InlineEdit;
#[cfg(feature = "image")]
pub use crate::components::craft::{
    CoverWashPalette, DEFAULT_NEUTRAL_DOMINANT, MediaHeader, MediaHeaderWashColors,
    MediaWashSource, PixelFormat, PolarityWash, cover_wash_from_color,
    extract_cover_wash_from_image, extract_cover_wash_palette,
    resolve_media_header_gradient_angle, resolve_media_header_wash,
};
pub use crate::components::craft::{
    BadgeAnchorOffset, BadgeCorner, BadgePlacement, BadgePlacementConfig, BlurEdgeSide, BlurSwap,
    BlurSwapConfig, BlurSwapSample, BlurSwapState, ButtonToInputConfig, ButtonToInputMorph,
    ButtonToInputState, CapTrimText, CivilDate, CivilWeekday, CollapseCard, CollapseCardHandle,
    CollapseCardPhase, CollapseCardState, ComposerEnterAction, ComposerEnterHint,
    ComposerEnterMode, ControlCursorRole, CursorPolicy, CursorPolicyProvider,
    DEFAULT_MARQUEE_SPEED_PX_PER_SEC, DateLocale, ErrorLivePoliteness, ErrorMessage,
    ErrorPlacement, FSI, FontCapMetrics, GraphemeIter, HexColorChip, HexColorInlineText,
    HexSegmentIter, HexTextSegment, HexTokenIter, HexTokenSpan, IconShapeKind, InlineEditAction,
    InlineEditBlurBehavior, InlineEditHandle, InlineEditState, LRI, LogoDimensions,
    LogoOpticalConfig, LogoOpticalItem, LogoOpticalRow, MAX_PROGRESSIVE_BLUR_BANDS, Marquee,
    MarqueeController, MaxLengthGuard, MaxLengthOutcome, MiddleTruncate, MiddleTruncateConfig, MiddleTruncateParts, MorphFrame, MorphPhase, NaturalDateKind,
    NaturalDateMatch, NaturalDatePreviewChip, OpticalIconFrame, OpticalOffset, PDI, ParsedHexColor,
    PasteEntry, PasteIntentController, PasteIntentKind, PasteInterceptOutcome, PasteUrlPreviewCard,
    PasteWithIntentHandle, PlaceholderFieldKind, ProgressiveBlurBand, ProgressiveBlurConfig,
    ProgressiveBlurEdge, ProgressiveBlurLayout, PullDecision, PullPhase, PullToRefresh,
    PullToRefreshConfig, PullToRefreshHandle, PullToRefreshState, RefreshId, RefreshSnapshot,
    RefreshUndoStore, ResolvedLogoBox, ScrollLandmark, ScrollLandmarkAction, ScrollLandmarkConfig,
    ScrollLandmarkHandle, ScrollLandmarkMode, ScrollLandmarkState, SmartReplaceResult,
    SmartTransformConfig, StructuredError, SubmitAttempt, SubmitFlightGuard, SubmitFlightHandle,
    SubmitShakeConfig, SubmitShakeState, SubmitTicket, TextBoxTrimAdjustment, TextBoxTrimMode,
    TextWidthMeasurerFn, UrlIntentSlice, apply_smart_transforms, blur_swap_keyed,
    cap_metrics_for_font_stack, compute_badge_anchor, compute_logo_optical_size,
    compute_progressive_blur_bands, compute_text_box_trim, contrast_safe_swatch_border,
    contrast_safe_swatch_border_with_tokens, craft_civil_from_days, craft_days_from_civil,
    craft_days_in_month, derive_name_placeholder, detect_pasted_url, detect_smart_transform,
    end_of_week_for, format_middle_truncated, from_calendar_date, grapheme_count,
    icon_button_padding_asymmetry, icon_optical_offset, is_composing_event, is_composing_flags,
    is_composing_key, is_inside_fenced_code_block, is_inside_inline_code, is_leap_year,
    is_secret_field_key, middle_truncate_parts, middle_truncate_to_width, next_grapheme_end,
    normalize_cut, normalize_paste, parse_hex_color, parse_natural_calendar_date,
    parse_natural_date, parse_natural_date_with_week_start, progressive_blur_velocity_scale,
    provide_cursor_policy, provide_text_width_measurer, resolve_composer_enter,
    scan_hex_color_tokens, should_allow_pull, should_handle_enter, split_hex_color_segments,
    start_of_week_for, text_box_trim_for_type_style, text_box_trim_style, to_calendar_date,
    use_collapse_card, use_cursor_policy, use_inline_edit, use_marquee, use_morph_input_focus,
    use_morph_input_inert, use_paste_with_intent, use_pull_to_refresh, use_scroll_landmark, use_submit_flight_guard,
    write_error_announcement, write_middle_truncated_into,
};
pub use crate::components::document;
#[cfg(feature = "image")]
pub use crate::components::image_cropper::ImageCropper;
pub use crate::components::image_cropper::{
    CropAspect, CropConstraints, CropHandle, CropKeyOutcome, CropRegion, ImageCropperHandle,
    apply_crop_key, clamp_crop_region, default_crop_for_aspect, format_crop_valuetext,
    move_crop_region, resize_crop_region, use_image_cropper, zoom_crop_region,
};
#[cfg(feature = "svg")]
pub use crate::components::qr_code::{DEFAULT_QR_SIZE_PX, QrCodeView};
pub use crate::components::qr_code::{
    DEFAULT_QR_QUIET_ZONE, MAX_QR_VERSION, MIN_QR_VERSION, QrEncodeError, QrErrorCorrection,
    QrMatrix, QrMode,
};
pub use crate::components::reading::{
    AnchoredMargin, AnchoredMarginEntry, AnchoredMarginHandle, BleedTable, BleedTableOptions,
    DEFAULT_MARGIN_ESTIMATED_HEIGHT_PX, DEFAULT_MARGIN_GAP_PX, FootnoteEntry, FootnoteList,
    FootnoteRef, MarginAnchorItem, MarginSelectSource, ResolvedMarginItem, bleed_table_modifier,
    footnote_item_modifier, footnote_ref_modifier, hard_nav, persist_region,
    persist_region_with_active_class, resolve_margin_positions, use_anchored_margin,
};
#[cfg(feature = "button")]
pub use crate::components::roles::button_colors;
#[cfg(feature = "overlays")]
pub use crate::components::roles::toast_tone;
pub use crate::components::roles::{
    ControlColors, accent_indicator, badge_colors, badge_subtle_colors, calendar_day_colors,
    checkbox_colors, error_indicator, error_text, radio_colors, select_colors, selected_text,
    slider_colors, switch_colors, tab_colors,
};
pub use crate::components::{
    ActivationDecision, ActivationPhase, AutoScrollConfig, AvailabilityKind, CellBrush,
    CellPaintAction, CellPaintCoord, CellPaintGrid, CellPaintGridHandle, CellPaintGridState,
    CellPaintMode, CellPaintRange, CellPaintRenderContext, CellPaintTone, CollisionAlgorithm,
    CollisionDetector, CollisionHit, CollisionTarget, ContainerDescriptor,
    DEFAULT_AUTO_SCROLL_EDGE_PX, DEFAULT_AUTO_SCROLL_EXPONENT, DEFAULT_AUTO_SCROLL_MAX_SPEED,
    DEFAULT_DROP_FADE_MS, DEFAULT_HOVER_EXPAND_DELAY_MS, DEFAULT_LIFT_SCALE, DEFAULT_MAX_TILT_DEG,
    DEFAULT_POINTER_ACTIVATION_DISTANCE_PX, DEFAULT_TOUCH_LONG_PRESS_MS,
    DEFAULT_TOUCH_MOVE_TOLERANCE_PX, DayTimeline, DefaultDndAnnouncements, DndAnnouncementKind,
    DndAnnouncements, DndAxis, DndContainerId, DndEvent, DndItemId, DndKeyCommand, DndPoint,
    DndProvider, DndRect, DndTickOutcome, DragDropConfig, DragDropCoordinator, DragDropEngine,
    DragHandle, DragInputMode, DragOverlay, DragOverlayPose, DropAnimationKind, DropLine,
    DropPosition, DropZoneConfig, DroppableContainer, HoverExpandState, ItemDescriptor,
    PointerActivationConfig, PointerActivator, ScheduleAction, ScheduleAvailabilityBand,
    ScheduleDragMode, ScheduleDragSession, ScheduleEvent, ScheduleEventRenderContext,
    ScheduleHandle, ScheduleState, ScheduleTimeSlot, ScheduleTone, ScheduleViewMode,
    ScrollContainerState, ScrollStep, SortableItem, SortableItemContext, SortableList,
    SuggestionBar, SuggestionDisplayMode, SuggestionItem, SuggestionRenderContext,
    TimeGridScheduleView, compute_auto_scroll_velocity, compute_nested_auto_scroll,
    detect_collision, dnd_gesture_spec, parse_dnd_key, provide_dnd_coordinator, reorder_vec,
    resolve_drop_position, resolve_insertion_index, transfer_item, try_use_dnd_coordinator,
    use_cell_paint_grid, use_dnd_coordinator, use_schedule_state, use_sortable_item,
};
pub use crate::components::{
    ActiveFilterChip, DocumentReader, DocumentReaderAction, DocumentReaderHandle,
    DocumentReaderState, FacetGroup, FacetOption, FacetRail, FacetRailHandle, FacetRailState,
    OutlineItem, PageSlot, Pagination, PaginationHandle, PaginationState, ReaderBadge, ReaderBlock,
    ReaderBlockRenderContext, RevisionStatus, RevisionStop, VersionTimeline, VersionTimelineAction,
    VersionTimelineHandle, VersionTimelineMode, VersionTimelineState, parse_iso_date,
    use_document_reader, use_facet_rail, use_pagination, use_version_timeline,
};
#[cfg(feature = "charts")]
pub use crate::components::{
    ChartHit, ChartHoverEvent, ChartSeriesKind, ChartTooltipContext, ChartYAxis, LiveChartConfig,
    LiveChartRing,
};
pub use crate::components::{
    CollapsedRange, DiffBlock, DiffDocument, DiffHunk, DiffRow, DiffRowKind, DiffStats, DiffView,
    DiffViewHandle, DiffViewMode, DiffViewState, FeedNavAction, FeedNavigationHandle,
    FeedNavigationState, FilterBar, FilterBarHandle, FilterBarState, FilterPreset, FilterToken,
    InlineDiffSegment, LiveFeedBanner, Sparkline, SparklineTone,
    StatusBucket, StatusLevel, StatusStrip, StatusStripSummary, compute_inline_diff,
    compute_line_diff, normalize_sparkline_values, parse_filter_query, serialize_filter_query,
    use_diff_view, use_feed_navigation, use_filter_bar,
};
pub use crate::components::{
    AccessoryVisibility, AppShell, AttributedText, Avatar, AvatarGroup, AvatarItem, AvatarRing,
    Badge, BadgeAnchor, BadgeAnchorPlacement, BadgeVariant, BrowserViewportAlignment, Card,
    CardContent, CardDescription, CardFooter, CardHeader, CardTitle, CardVariant, Col, Collapsible,
    CollapsibleTriggerPlacement, ComponentWorkbench, ControlAction, DEFAULT_MAX_TIMELINE_FRAMES,
    DEFAULT_MIN_FOLDABLE_PANE_DP, DiffSpan, DiffSpanKind, DisplayCornerRadii, DisplayCutout,
    DisplayCutoutEdge, DisplayCutoutFlags, DisplayCutoutKind, DisplayFeature, DockAction, DockCenterDrop, DockDragSession, DockDropTarget, DockEdge, DockGroup, DockGroupId, DockGroupLayout, DockHandle, DockHeaderMode, DockLabels, DockLayout, DockLayoutGeometry, DockNode, DockPanel, DockPanelRenderer, DockRect, DockSizeConstraints, DockSplit, DockSplitId, DockSplitLayout, DockTreeState, DockViewport, DockZone, DocumentBlock, DocumentSpec, Draggable, DropZone, FoldKind,
    FoldOrientation, FoldPosture, FoldableDisplayMode, FoldablePanes, FoldableProvider,
    FoldableRect, Form, FormSubmitMethod, FormSubmitPayload, IndicatorBadge, IndicatorTone,
    KeyboardAccessoryInset, KeyboardAccessoryView, KeyboardAvoidingView, KeyboardInsetFlags,
    KeyboardInsets, KeyboardStickyView, KeyboardToolbar, KeyboardToolbarContent,
    KeyboardToolbarDone, KeyboardToolbarNext, KeyboardToolbarPrev, ListOption,
    MAX_DECODE_TIMELINE_FRAMES, MAX_DOCK_DEPTH, MAX_FRAME_LABEL_BYTES, MAX_FRAME_SNAPSHOT_BYTES,
    MAX_SPLIT_RATIO, MIN_SPLIT_RATIO, Navbar, NvDisplayCutoutRect, PageMargins, PagePrimitive,
    PageSpec, PageTextAlign, PaginatedDocument, PaginatedPage, PalmRejectionConfig,
    PalmRejectionFilter, PanEvent, PanNodeExt, PanPhase, PdfExportOptions, PdfFont, PdfFontSet,
    PdfImage, PdfImageFormat, PredictedStylusSample, PressAction, PressActivationKeys,
    PrintPreview, RangeSlider, ResizeSteps, RotaryDial, RotaryDialVariant, RoundedScreen, Row,
    SafariToolbarMode, SafeArea, SafeAreaEdges, SafeAreaInsets, ScaledRow, ScreenOrientationKind,
    ScrollArea, ScrollAreaScrollbar, ScrollAreaState, ScrollAway, ScrollThumbMetrics, Separator,
    SinglePaneMode, Slider, SliderKeyStep, SliderRange, SliderStyle, SlidingPaneContext,
    SlidingPaneItem, SlidingPanes, SlidingPanesLayout, Spacer, SpanIndicator, SpineAccent,
    SpineDescriptor, SplitBound, SplitPane, SplitPaneState, SplitSide, Stack, StoryRenderer, StylusEventDecision,
    StylusPredictorConfig, StylusSample, StylusStrokePredictor, StylusTracker, TIMELINE_MAGIC,
    TIMELINE_VERSION, Table, TableAlign, TableBody, TableCell, TableFoot, TableHead,
    TableHeaderCell, TableHeaderScope, TableRow, TextSpan, TextSpanTone, TimeTravelFrame,
    TimeTravelHandle, TimeTravelInspector, TimeTravelLoadError, TimeTravelTimeline,
    TitlebarInsetsProvider, ToggleAction, Toolbar, ToolbarGroup, ToolbarVariant, TooltipTrigger,
    TooltipTriggerContext, TwoPaneFoldable, WindowTitlebar, WorkbenchCatalog,
    WorkbenchCatalogHandle, WorkbenchHandle, WorkbenchPreset, WorkbenchStory,
    WorkbenchStoryCatalog, WorkbenchStoryMatch, ZStack, active_bg, compute_safe_panes,
    effective_bottom_inset, estimate_text_width, export_document_pdf,
    export_document_pdf_with_options, export_pdf, export_pdf_with_options, first_enabled_index,
    hit_test_drop_zone, hover_bg, initials, is_accessory_visible, keyboard_sticky_bottom_offset,
    last_enabled_index, measure_ttf_text_width, overlap_cutout_shape, paginate_document,
    paginate_document_with_fonts, parse_slider_key, pick_range_thumb, pressure_to_stroke_width,
    step_enabled_index, tilt_to_azimuth_altitude, use_browser_viewport_alignment,
    use_default_time_travel, use_display_corner_radii, use_display_cutout, use_display_feature,
    use_dock_state, use_effective_bottom_inset, use_form_context, use_keyboard_accessory_inset,
    use_keyboard_insets, use_safe_area_insets, use_sliding_panes, use_time_travel,
    use_titlebar_insets,
    use_tooltip_trigger, use_window_display_corner_radii, use_window_display_cutout,
    use_window_safe_area_insets, use_workbench_catalog, use_workbench_state, with_input_states,
    with_pressable_states, with_subtle_nav_states, wrap_text_lines, wrap_text_lines_with_ttf,
};
#[cfg(feature = "motion")]
pub use crate::components::{Accordion, AccordionItem, Disclosure, DisclosureSpring};
#[cfg(feature = "virtual-list")]
pub use crate::components::{
    ActiveCellEdit, CellEditCommitOutcome, CellEditCommitRequest, CellEditKeyAction, CellEditPhase,
    CellEditState, ColumnManager, ColumnReorderKeyAction, ColumnSpec, CsvDelimiter,
    CsvExportOptions, CsvLineEnding, DEFAULT_CARD_BREAKPOINT_PX, DEFAULT_CARD_HYSTERESIS_PX,
    DEFAULT_COLUMN_WIDTH_PX, DEFAULT_MAX_COLUMN_WIDTH_PX, DEFAULT_MAX_SORT_KEYS,
    DEFAULT_MIN_COLUMN_WIDTH_PX, DEFAULT_MIN_SCROLL_THUMB_PX, DEFAULT_ROW_DRAG_SLOP_PX, DataTable,
    DataTableAction, DataTableBulkActionBar, DataTableCardContext, DataTableCardRenderer,
    DataTableCellContext, DataTableCellRenderer, DataTableColumnControls, DataTableEditContext,
    DataTableEditValidator, DataTableEditValueGetter, DataTableEditorRenderer, DataTableFacetBar,
    DataTableHandle, DataTableState, DataTableTopScrollbar, FacetDef, FacetFilterEngine,
    FormulaGuard, HierarchyKeyAction, HierarchyNode, HierarchyProjection, HierarchyTree,
    MultiSortState, ProjectedRow, ResponsiveSwitchState, RowDragPayload, RowDragTracker,
    RowHoverState, RowKind, RowSelectionState, SelectAllState, SortDirection, SortKey,
    TableLayoutMode, TopScrollbarMetrics, encode_delimited_cells, export_csv,
    needs_formula_neutralization, parse_delimited_cells, sanitize_csv_cell, use_data_table,
};
#[cfg(feature = "animated-icons")]
pub use crate::components::{
    AnimatedIcon, AnimatedIconDef, AnimatedIconFlags, AnimatedIconPack, AnimatedIconRegistry,
    AnimatedIconSource, AnimatedIconTrigger, IconRenderingMode, IconStyleVariant,
    OwnedAnimatedIconPack, ResolvedAnimatedIcon, StaticAnimatedIconPack, compile_icon_slots,
    provide_animated_icon_registry,
};
#[cfg(feature = "button")]
pub use crate::components::{
    AttachmentItem, AttachmentList, AttachmentPicker, AttachmentStatus, Button, ButtonRole,
    ButtonSize, ButtonValue, ButtonVariant, CapturedError, ErrorBoundary, ErrorBoundaryReset,
    ErrorContext, ErrorFallback, FormSubmitButton, IconButton, NativeButton, Pressable,
    PressableValue, RadioGroup, Sidebar, SidebarBody, SidebarContent, SidebarContext,
    SidebarFooter, SidebarGroup, SidebarGroupLabel, SidebarHeader, SidebarItem, SidebarLayout,
    SidebarSearchTrigger, SidebarSubgroup, SidebarTrigger, TabList, TabListVariant, TabPanel,
    TabTrigger, TabsRoot, UiError, UiErrorReport, radio_nav_index, radio_tab_stop,
    resolve_sidebar_slots, throw_error, throw_ui_error, ui_error, use_sidebar, use_sidebar_depth,
    use_sidebar_visual_config,
};
#[cfg(feature = "text-input")]
pub use crate::components::{
    AutoResizeTextarea, AutofillHint, ConversationContext, ConversationEntry, ConversationFlags,
    ConversationKind, ConversationParticipant, FormField, FormHiddenField, Input, InputKind,
    InputMode, NativeTextInput, OtpInput, PinInput, PinInputStatus, TextInputEvent, TextInputSpan,
    TextInputSpanFlags, TextInputSpans, TextInputTable, TextInputValue, TextRectQuery,
    TextSelection, TextSelectionRect, text_input_selection_rect,
};
#[cfg(feature = "overlays")]
pub use crate::components::{
    BottomSheet, CORNER_SWIPE_DISMISS_PX, CORNER_SWIPE_REVERSAL_VELOCITY_PX_S,
    CORNER_SWIPE_RUBBER_BAND_DIM_PX, CORNER_SWIPE_VELOCITY_PX_S, CalendarCell, CalendarMonthGrid,
    ComboboxAction, ComboboxOption, ComboboxState, ContextMenu, CornerToastSwipePhysics,
    DateConstraints, DatePicker, DatePickerAction, DatePickerState, DateRange, DateRangeAction,
    DateRangePicker, DateRangePickerState, DateSegment, DateSegmentInput, DateSegmentOrder, Dialog,
    DisabledDatePredicate, DragHandoff, Drawer, DropdownMenu, HOVER_CARD_CLOSE_DELAY_MS,
    HOVER_CARD_OPEN_DELAY_MS, HeroTransitionMode, HourCycle, HoverCard, HoverCardGroup,
    IslandToastViewport, MenuItem, Modal, OverlayArrowSurface, Popover, PopoverAnchor,
    PopoverArrow, PresenterEffectConfig, PresenterTransform, RangeEndpoint,
    SHEET_SCROLLBAR_GUTTER_BASE_PX, SELECT_PAGE_STEP, SegmentKeyOutcome, Select, SelectAction,
    SelectState, Sheet, SheetCloseKind, SheetConfig, SheetCornerResolutionInput, SheetDetent,
    SheetDock, SheetDockHandle, SheetDockMetrics, SheetDockRect, SheetEdge, SheetGeometryStyle,
    SheetHost, SheetLifecycleState, SheetMorphFrame, SheetObstructionProvider, SheetPresenter,
    SheetPresenterContext,
    SheetPresenterState, SheetSnapOutcome, SheetState, SheetToken, SheetVariant,
    TOOLTIP_CLOSE_DELAY_MS, TOOLTIP_OPEN_DELAY_MS, TimeOfDay, ToastAction, ToastController,
    ToastItem, ToastLive, ToastMeta, ToastOptions, ToastPresentation, ToastProvider, ToastQueue,
    ToastSurface, ToastVariant, ToastViewport, Tooltip, TooltipArrow, TooltipGroup,
    WARM_GROUP_WINDOW_MS, add_days, add_months_clamped, add_years_clamped,
    adjust_safe_area_for_inset, civil_from_days, corner_toast_rubber_band_offset, days_from_civil,
    days_in_month, default_combobox_filter, drawer_spring, enabled_index_of, end_of_week,
    floating_edge_margins, host_supports_native_docked_sheet, resolve_sheet_corners,
    resolve_strict_concentric_sheet_corners, sheet_scrollbar_gutter_px,
    should_dismiss_corner_swipe, start_of_week, use_sheet_dock, use_sheet_obstruction_height,
    use_sheet_presenter, use_toast,
};
#[cfg(feature = "text-input")]
pub use crate::components::{EmojiPicker, InputMask};
pub use crate::components::{
    Breadcrumb, DEFAULT_EMOJI_COLUMNS, DEFAULT_MAX_RECENT_EMOJIS, EMOJI_CATALOG, EmojiCategory,
    EmojiEntry, EmojiPickerAction, EmojiPickerHandle, EmojiPickerState, EmptyState,
    InputMaskHandle, InputMaskState, LinkifiedText, MaskEditResult, MaskPattern, MaskSelection,
    MaskSlotKind, MaskToken, MaskValidationState, Skeleton, SkinTone, SkipLink, Spinner,
    StepStatus, ValidationTicket, Wizard, WizardDirection, WizardHandle, WizardMode,
    WizardOrientation, WizardState, WizardStep, WizardValidationResult, apply_skin_tone,
    byte_to_char, char_to_byte, find_emoji_by_glyph, find_emoji_by_shortcode,
    find_emoji_index_by_shortcode, use_emoji_picker, use_input_mask, use_wizard,
};
pub use crate::components::{
    COMMAND_PALETTE_PAGE_STEP, CommandItem, CommandPaletteAction, CommandPaletteState, fuzzy_score,
};
pub use crate::components::{
    CanvasCamera, CanvasItem, CanvasItemRenderer, CanvasKeyAction, CanvasPoint, CanvasRect,
    CanvasWheelBehavior, DEFAULT_KEYBOARD_PAN_STEP, DEFAULT_KEYBOARD_ZOOM_FACTOR, DEFAULT_MAX_ZOOM,
    DEFAULT_MIN_ZOOM, DEFAULT_WHEEL_ZOOM_SENSITIVITY, HasCanvasBounds, InfiniteCanvas,
    InfiniteCanvasHandle, InfiniteCanvasState, use_infinite_canvas,
};
#[cfg(feature = "collections")]
pub use crate::components::{
    CellContext, CollectionFrame, CollectionLayout, CollectionLook, CollectionParts, CollectionView, Column,
    GridLines, Phrase, Phrases, Reference, RowSize, ValueFormat,
};
#[cfg(feature = "charts")]
pub use crate::components::{ChartSelection, ChartView};
#[cfg(feature = "checkbox")]
pub use crate::components::{Checkbox, CheckboxState, CheckboxValue, NativeCheckbox};
pub use crate::components::{
    CodeEditorAction, CodeEditorConfig, CodeEditorHandle, CodeEditorState, CodeSelection, CodeSpan,
    CodeTokenKind, LineTokenizer, PieceTable, resolve_line_spans, use_code_editor,
    use_code_editor_with,
};
#[cfg(feature = "color-picker")]
pub use crate::components::{ColorPickerEvent, ColorPickerValue, NativeColorPicker};
#[cfg(feature = "date-picker")]
pub use crate::components::{DatePickerEvent, DatePickerValue, NativeDatePicker};
#[cfg(feature = "date-text")]
pub use crate::components::{DateText, DateTextMode, RelativeTimestampStyle};
#[cfg(feature = "dial")]
pub use crate::components::{Dial, DialMarker, DialPaint, DialScale, DialShape, GradientStop};
#[cfg(feature = "image")]
pub use crate::components::{Framing, Image, ImageFit, ImageSampling, ImageSrc, ObjectPosition, ViewBox};
#[cfg(feature = "gauge")]
pub use crate::components::{Gauge, GaugeStyle};
#[cfg(feature = "button")]
pub use crate::components::{HoldToConfirm, Toggle, ToggleGroup, ToggleGroupItem};
#[cfg(feature = "icons")]
pub use crate::components::{
    Icon, IconDef, IconFlags, IconPack, IconRegistry, IconSize, IconSource, IconTile,
    IconTilePalette, IconTileTone, OwnedIconPack, ResolvedIcon, StaticIconPack, icon_modifier,
    provide_icon_registry, themed_icon,
};
#[cfg(feature = "linking")]
pub use crate::components::{
    Link, LinkRel, LinkTarget, LinkValue, LinkingBackend, LinkingService, external_link_modifier,
    link_href_modifier, link_modifier, open_external_url, provide_linking_backend,
};
#[cfg(feature = "progress")]
pub use crate::components::{NativeProgress, Progress, ProgressValue};
#[cfg(feature = "segmented-control")]
pub use crate::components::{
    NativeSegmentedControl, SegmentOptionItem, SegmentedControlEvent, SegmentedControlValue,
    SegmentedOptions,
};
#[cfg(feature = "select")]
pub use crate::components::{NativeSelect, SelectEvent, SelectOptionItem, SelectOptions, SelectValue};
#[cfg(feature = "slider")]
pub use crate::components::{NativeSlider, SliderEvent, SliderValue};
#[cfg(feature = "stepper")]
pub use crate::components::{NativeStepper, StepperEvent, StepperValue};
#[cfg(feature = "toggle")]
pub use crate::components::{NativeSwitch, Switch, ToggleValue};
#[cfg(feature = "time-picker")]
pub use crate::components::{NativeTimePicker, TimePickerEvent, TimePickerValue};
pub use crate::components::{SegmentedControl, Stepper, TimePicker};
pub use crate::components::{TreeKeyAction, TreeNode, TreeViewState, VisibleTreeRow};
pub use crate::focus::{
    FocusScope, FocusScopeProvider, FocusTrap, FocusTrapAction, FocusableEntry, Orientation,
    RovingFocus, current_focused_id, notify_focus_scope, use_focus_scope,
};
pub use crate::form::{
    ArrayRowId, ArrayRowState, ArrayValidationToken, DEFAULT_FORM_DRAFT_TTL_MS, DraftArraySnapshot,
    DraftMetadata, DraftPolicy, DraftScope, DraftStorageAtomicity, DraftSyncEvent,
    DraftSyncSubscription, DraftValue, FORM_DRAFT_V2_MAGIC, FORM_DRAFT_V2_SCHEMA_VERSION,
    FieldArrayState, FieldHandle, FieldKindSchema, FieldPathIter, FieldRef, FieldRule, FieldSchema,
    FieldState, FieldValidationToken, FormClock, FormDraftSyncHub, FormPathSegment, FormSchema,
    FormState, MAX_DRAFT_MATERIALIZED_CELLS, MAX_FORM_ARRAY_PROJECTION_INDEX,
    MAX_FORM_NESTED_PROJECTION_NODES, MAX_FORM_PATH_DEPTH, NestedValue, SchemaCustomValidator,
    TypedFormDraft, ValidationToken, build_nested_values, current_epoch_ms,
    decode_typed_form_draft, default_native_draft_path, encode_typed_form_draft,
    encode_typed_form_draft_with_arrays, filter_draft_fields, format_array_field_path,
    is_valid_field_path, load_typed_draft_with_ttl, parse_array_path, parse_field_path,
    set_default_draft_storage_factory, set_default_native_draft_path,
};
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub use crate::form_draft::BrowserLocalStorageFormDraftStorage;
pub use crate::form_draft::{
    DEFAULT_MAX_FORM_DRAFT_BYTES, FORM_DRAFT_KEY_PREFIX, FORM_DRAFT_MAGIC,
    FORM_DRAFT_SCHEMA_VERSION, FormController, FormDraftError, FormDraftStorage, FormDraftStore,
    MemoryFormDraftStorage, NativeFileFormDraftStorage, StringKeyValueDraftBackend,
    StringKeyValueFormDraftStorage, decode_form_draft, encode_form_draft,
};
pub use crate::parts::pin_input::{PinInputGroupSpec, PinInputSize, PinInputVariant};
pub use crate::parts::standard::{
    AlertDialogInitialFocus, BreadcrumbEntry, BreadcrumbItem, HoldPhase, HoldSource,
    HoldToConfirmSize, HoldToConfirmState, HoldToConfirmVariant, LinkifiedKind, LinkifiedSegment,
    SkeletonVariant, SpinnerSize, ToggleGroupContext, ToggleSize, ToggleVariant,
    breadcrumb_visible_entries, focus_skip_target, normalize_skip_target, split_linkified_segments,
};
pub use crate::parts::{SidebarHoverStyle, SidebarIndicatorStyle, SidebarVisualConfig};
#[cfg(feature = "overlays")]
pub use crate::positioning::{
    Alignment, ComputedPosition, Placement, Point, PositionOptions, Rect, Side, Size, Viewport,
    compute_overlay_position, point_in_safe_polygon,
};
pub use crate::presentation::{
    MAX_PRESENTATION_RULES, PresentationCaps, PresentationMatch, PresentationMode,
    PresentationPolicy, PresentationPolicyProvider, PresentationRule, leaf_presentation,
    native_leaf_when, use_leaf_presentation_mode, use_overlay_presentation, use_presentation_mode,
    use_presentation_policy,
};
pub use crate::provider::UiProvider;
pub use crate::recipes::{
    AccordionRecipe, AccordionRecipeProps, AccordionRecipeResolved, AccordionRecipeSlots,
    AccordionSlots, AlertDialogRecipe, AlertDialogRecipeProps, AlertDialogRecipeResolved,
    AlertDialogRecipeSlots, AlertDialogSlots, AppShellRecipe, AppShellRecipeProps,
    AppShellRecipeResolved, AppShellRecipeSlots, AppShellSlots, BadgeRecipe, BadgeRecipeProps,
    BadgeRecipeResolved, BadgeRecipeSlots, BadgeSlots, BreadcrumbRecipe, BreadcrumbRecipeProps,
    BreadcrumbRecipeResolved, BreadcrumbRecipeSlots, BreadcrumbSlots, CardRecipe, CardRecipeProps,
    CardRecipeResolved, CardRecipeSlots, CardSlots, CheckboxRecipe, CheckboxRecipeProps,
    CheckboxRecipeResolved, CheckboxRecipeSlots, CheckboxSlots, CollapsibleRecipe,
    CollapsibleRecipeProps, CollapsibleRecipeResolved, CollapsibleRecipeSlots, CollapsibleSlots,
    DatePickerRecipe, DatePickerRecipeProps, DatePickerRecipeResolved, DatePickerRecipeSlots,
    DatePickerSlots, DialogRecipe, DialogRecipeProps, DialogRecipeResolved, DialogRecipeSlots,
    DialogSlots, EmptyStateRecipe, EmptyStateRecipeProps, EmptyStateRecipeResolved,
    EmptyStateRecipeSlots, EmptyStateSlots, GaugeRecipe, GaugeRecipeProps, GaugeRecipeResolved,
    GaugeRecipeSlots, GaugeSlots, HoldToConfirmRecipe, HoldToConfirmRecipeProps,
    HoldToConfirmRecipeResolved, HoldToConfirmRecipeSlots, HoldToConfirmSlots, InputRecipe,
    InputRecipeProps, InputRecipeResolved, InputRecipeSlots, InputSlots, NavbarRecipe,
    NavbarRecipeProps, NavbarRecipeResolved, NavbarRecipeSlots, NavbarSlots, PasswordInputRecipe,
    PasswordInputRecipeProps, PasswordInputRecipeResolved, PasswordInputRecipeSlots,
    PasswordInputSlots, PinInputRecipe, PinInputRecipeProps, PinInputRecipeResolved,
    PinInputRecipeSlots, PinInputSlots, ProgressRecipe, ProgressRecipeProps,
    ProgressRecipeResolved, ProgressRecipeSlots, ProgressSlots, RadioGroupRecipe,
    RadioGroupRecipeProps, RadioGroupRecipeResolved, RadioGroupRecipeSlots, RadioGroupSlots,
    RecipeResolver, RecipeTheme, RecipeThemeProvider, SeparatorRecipe, SeparatorRecipeProps,
    SeparatorRecipeResolved, SeparatorRecipeSlots, SeparatorSlots, SidebarRecipe,
    SidebarRecipeProps, SidebarRecipeResolved, SidebarRecipeSlots, SidebarSlots, SkeletonRecipe,
    SkeletonRecipeProps, SkeletonRecipeResolved, SkeletonRecipeSlots, SkeletonSlots, SkipLinkRecipe,
    SkipLinkRecipeProps, SkipLinkRecipeResolved, SkipLinkRecipeSlots, SkipLinkSlots, SliderRecipe,
    SliderRecipeProps, SliderRecipeResolved, SliderRecipeSlots, SliderSlots, SpinnerRecipe,
    SpinnerRecipeProps, SpinnerRecipeResolved, SpinnerRecipeSlots, SpinnerSlots, SwitchRecipe,
    SwitchRecipeProps, SwitchRecipeResolved, SwitchRecipeSlots, SwitchSlots, TableRecipe,
    TableRecipeProps, TableRecipeResolved, TableRecipeSlots, TableSlots, TabsRecipe,
    TabsRecipeProps, TabsRecipeResolved, TabsRecipeSlots, TabsSlots, ToggleRecipe,
    ToggleRecipeProps, ToggleRecipeResolved, ToggleRecipeSlots, ToggleSlots, ToolbarRecipe,
    ToolbarRecipeProps, ToolbarRecipeResolved, ToolbarRecipeSlots, ToolbarSlots,
    try_use_recipe_theme, use_recipe_theme,
};
#[cfg(feature = "overlays")]
pub use crate::recipes::{
    BottomSheetRecipe, BottomSheetRecipeProps, BottomSheetRecipeResolved, BottomSheetRecipeSlots,
    BottomSheetSlots, ComboboxRecipe, ComboboxRecipeProps, ComboboxRecipeResolved,
    ComboboxRecipeSlots, ComboboxSlots, ContextMenuRecipe, ContextMenuRecipeProps,
    ContextMenuRecipeResolved, ContextMenuRecipeSlots, ContextMenuSlots, DropdownMenuRecipe,
    DropdownMenuRecipeProps, DropdownMenuRecipeResolved, DropdownMenuRecipeSlots,
    DropdownMenuSlots, HoverCardRecipe, HoverCardRecipeProps, HoverCardRecipeResolved,
    HoverCardRecipeSlots, HoverCardSlots, PopoverRecipe, PopoverRecipeProps, PopoverRecipeResolved,
    PopoverRecipeSlots, PopoverSlots, SelectRecipe, SelectRecipeProps, SelectRecipeResolved,
    SelectRecipeSlots, SelectSlots, SheetDockRecipe, SheetDockRecipeProps, SheetDockRecipeResolved,
    SheetDockRecipeSlots, SheetDockSlots, SheetRecipe, SheetRecipeProps, SheetRecipeResolved,
    SheetRecipeSlots, SheetSlots, ToastRecipe, ToastRecipeProps, ToastRecipeResolved,
    ToastRecipeSlots, ToastSlots, TooltipRecipe, TooltipRecipeProps, TooltipRecipeResolved,
    TooltipRecipeSlots, TooltipSlots,
};
#[cfg(feature = "button")]
pub use crate::recipes::{
    ButtonRecipe, ButtonRecipeProps, ButtonRecipeResolved, ButtonRecipeSlots, ButtonSlots,
    IconButtonRecipe, IconButtonRecipeProps, IconButtonRecipeResolved, IconButtonRecipeSlots,
    IconButtonSlots,
};
#[cfg(feature = "shortcuts")]
pub use crate::shortcuts::{
    KeyMatchKind, KeyTrigger, ModFlags, NamedShortcutKey, PackedShortcutRule, PhysicalKeyCode,
    PlatformKeyStyle, ShortcutHint, ShortcutId, ShortcutInput, ShortcutInputPolicy,
    ShortcutProvider, ShortcutRegistry, ShortcutScope, ShortcutScopeId, ShortcutSpec,
    detect_platform_key_style, use_is_apple_platform, use_platform_key_style, use_shortcut,
};
#[cfg(feature = "spatial-focus")]
pub use crate::spatial_focus::*;
#[cfg(feature = "adaptive-paint")]
pub use crate::surface::{
    AdaptiveColor, AdaptiveNodeExt, AdaptivePaint, AdaptivePaintSpec, AdaptiveStyleExt,
    AdaptiveSurfaceStyleExt, SemanticTone, SystemColor, TypedStyleAdaptiveExt,
};
pub use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(feature = "charts")]
pub use crate::theme::ChartPalette;
pub use crate::theme::{
    Accent, Appearance, Border, Breakpoint, ChromeMaterial, ColorHex, CubicBezier, Elevation,
    FontStack, Hex, Layer, Motion, Oklch, PlatformLook, Polarity, PresentationPresetKey,
    PresetCodeError, Radius, Scale, Skin, Spacing, SpringSpec, StateLayer, Status, Surface, Syntax,
    TenantBrand, Text, Theme, ThemeConfig, ThemeMode, ThemePresetCode, ThemeProvider, Tone,
    TypeStyle, Typography, UiStyleCache, apca_contrast, cached_theme_style, clear_ui_style_cache,
    composite, relative_luminance, ui_preset_key, use_system_appearance, use_theme,
    use_theme_signal, wcag_contrast, with_alpha,
};
pub use crate::typeahead::{
    DEFAULT_TYPEAHEAD_TIMEOUT_MS, TypeaheadBuffer, is_typeahead_key, starts_with_unicode_ci,
};
pub use crate::undo_redo::{
    DEFAULT_COALESCE_WINDOW_MS, DEFAULT_UNDO_MAX_DEPTH, UndoRedoHandle, UndoRedoKeyAction,
    UndoRedoStack, coalesce_key, handle_undo_redo_key, match_undo_redo_key, use_undo_redo,
    use_undo_redo_with,
};
pub use nativeview_accessibility::{
    AriaSortDirection, SetSemantics, TableSemantics, TableSortDirection,
};
#[cfg(feature = "glass")]
pub use nativeview_glass::{
    GlassEffectContainer, GlassModifier, GlassSpec, GlassVariant, NodeGlassExt, glass_modifier,
};
pub use nativeview_interop::traits::UiDensity;
pub use nativeview_primitives::glide::{
    Indicator as GlideIndicator, Scope as GlideScope, Target as GlideTarget,
};
#[cfg(feature = "overlays")]
pub use nativeview_primitives::overlay_motion::{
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
pub use nativeview_primitives::{
    ChoiceActivation, ChoiceGroupContext, ChoiceRole, ChoiceSelectionMode, DEFAULT_GLIDE_FADE_MS,
    DEFAULT_GLIDE_LEAVE_GRACE_MS, DEFAULT_GLIDE_WARM_WINDOW_MS, DEFAULT_SCROLL_DRAG_SLOP_PX,
    GlideFit, GlideGroupContext, GlideMotion, GlidePhase, GlideSnapshot, GlideSource,
    GlideTrackState, GlideTransitionKind, MAX_SIDEBAR_DEPTH, ScrollAffordance, SelectableParagraph,
    SelectionArea, SelectionController, SelectionHandle, SelectionPoint, SelectionRange,
    SidebarCollapseBehavior, SidebarEntry, SidebarKeyAction, SidebarKeyActionRef, SidebarMode,
    SidebarState, choice_group, choice_nav_index, choice_nav_index_any_axis, choice_tab_stop,
    glide, glide_anchor_name, glide_target_mod, is_glide_hover_pointer, resolve_glide_source,
    sidebar, use_choice_group, use_choice_item_selected, use_glide_group, use_selection_controller,
    write_glide_anchor_name,
};
pub use nativeview_style::{ThemeOverride, TypedStyle};
#[cfg(feature = "svg")]
pub use nativeview_svg;
pub use nativeview_view::{AnyModifier, AnyView, ChildrenFn, Modifier, ModifierList};
#[cfg(feature = "collections")]
pub use nativeview_collection_view;
#[cfg(feature = "collections")]
pub use nativeview_query;
#[cfg(feature = "virtual-list")]
pub use nativeview_virtual_list;
#[cfg(feature = "virtual-list")]
pub use nativeview_virtual_list::{
    AnchorConfig, AriaConfig, Axis, CellCoord, CellPin, EdgeLatchConfig, EdgeThreshold, FenwickSizeTree, Grid2DConfig,
    Grid2DControllerConfig, Grid2DLayout, GridColumns, GridLayout, GridLayoutConfig, InitialAnchor,
    InlineDirection, ItemKey, ItemLoadState, ItemType, LinearLayout, LinearLayoutConfig,
    MasonryLayout, MasonryLayoutConfig, MasonryPlacement, MvcpConfig, NavDirection, OverscanConfig,
    PositioningMode, PrefetchConfig, Px16, Px16Sum, RecyclePoolConfig, RecycledCell, RecycledSlot, RevealPhase,
    RowContent, ScrollAlign, ScrollEdge, SizeModel, SizeModelConfig, Sliver, SliverController,
    SliverControllerConfig, SliverCoordinator, SliverScrollView, StickToEndConfig,
    StickyHeaderEngine, StickyHeaderPlacement, StickyMode, StickySpec, UserScrollState,
    ViewabilityConfig, ViewabilityEvent, VirtualGrid, VirtualGrid2D, VirtualGrid2DController,
    VirtualGridController, VirtualLayout, VirtualList, VirtualListController,
    VirtualListControllerConfig, VirtualMasonry, VirtualMasonryController, WebAnchorLockConfig,
    sticky_specs_from_indices, use_recycling_state,
};
