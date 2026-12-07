//! Accessible, themeable, zero-external-CSS UI component library (`nativeview-ui`) built directly
//! on `nativeview-view`, `nativeview-reactive`, `nativeview-style`, and `nativeview-interop` theme
//! contexts.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod audit;
pub mod components;
pub mod focus;
pub mod form;
pub use form::controller as form_controller;
pub use form::draft as form_draft;
pub mod history;
#[cfg(feature = "overlays")]
pub mod positioning;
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

#[cfg(feature = "virtual-list")]
pub use components::{
    FenwickHeightTree, HeightsRevision, RowHeights, ScrollAlign, VirtualList, VirtualListState,
    VirtualSlice,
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
    active_bg, effective_bottom_inset, external_link_modifier, first_enabled_index, hover_bg,
    icon_modifier, last_enabled_index, link_href_modifier, link_modifier, open_external_url,
    parse_slider_key, pick_range_thumb, provide_icon_registry, provide_linking_backend,
    radio_nav_index, radio_tab_stop, step_enabled_index, throw_error, throw_ui_error, ui_error,
    use_effective_bottom_inset, use_form_context, use_keyboard_insets, use_tooltip_trigger,
    with_input_states, with_pressable_states, with_subtle_nav_states, AttributedText, Badge,
    BadgeVariant, Button, ButtonSize, ButtonVariant, CapturedError, Card, CardVariant,
    ChartSelection, ChartView, Checkbox, CheckboxState, Col, Collapsible, ControlAction, DateText,
    DateTextMode, DiffSpan, DiffSpanKind, Draggable, DropZone, ErrorBoundary, ErrorBoundaryReset,
    ErrorContext, ErrorFallback, Form, FormField, FormHiddenField, FormSubmitButton,
    FormSubmitMethod, FormSubmitPayload, Gauge, GaugeStyle, Icon, IconButton, IconDef, IconFlags,
    IconPack, IconRegistry, IconSize, IconSource, Image, ImageFit, ImageSampling, ImageSrc, Input,
    KeyboardAvoidingView, KeyboardInsetFlags, KeyboardInsets, Link, LinkRel, LinkTarget, LinkValue,
    LinkingBackend, LinkingService, ListOption, Navbar, OwnedIconPack, PanEvent, PanNodeExt,
    PanPhase, PressAction, Progress, RadioGroup, RangeSlider, ResolvedIcon, Row, ScaledRow,
    Separator, Slider, SliderKeyStep, SliderRange, Spacer, SpanIndicator, SplitBound, SplitPane,
    SplitPaneState, Stack, StaticIconPack, Switch, TabList, TabPanel, TabTrigger, Table,
    TableAlign, TableBody, TableCell, TableFoot, TableHead, TableHeaderCell, TableHeaderScope,
    TableRow, TabsRoot, TextInput, TextInputEvent, TextInputTable, TextInputValue, TextSpan,
    TextSpanTone, ToggleAction, Toolbar, ToolbarGroup, ToolbarVariant, TooltipTrigger,
    TooltipTriggerContext, UiError, UiErrorReport, ZStack,
};
pub use nativeview_accessibility::{AriaSortDirection, TableSemantics, TableSortDirection};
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
pub use form::{FieldHandle, FieldState, FormState, ValidationToken};
#[cfg(target_arch = "wasm32")]
pub use form_draft::BrowserLocalStorageFormDraftStorage;
pub use form_draft::{
    decode_form_draft, encode_form_draft, FormController, FormDraftError, FormDraftStorage,
    FormDraftStore, MemoryFormDraftStorage, NativeFileFormDraftStorage,
    StringKeyValueDraftBackend, StringKeyValueFormDraftStorage, DEFAULT_MAX_FORM_DRAFT_BYTES,
    FORM_DRAFT_KEY_PREFIX, FORM_DRAFT_MAGIC, FORM_DRAFT_SCHEMA_VERSION,
};
pub use history::UndoRedoStack;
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
    accent_indicator, badge_colors, button_colors, calendar_day_colors, checkbox_colors,
    error_indicator, error_text, radio_colors, select_colors, selected_text, slider_colors,
    switch_colors, tab_colors, ControlColors,
};
pub use nativeview_interop::traits::UiDensity;
pub use theme::{
    apca_contrast, composite, relative_luminance, use_theme, use_theme_signal, wcag_contrast,
    with_alpha, Accent, AppBrand, Appearance, Border, Breakpoint, ChartPalette, ColorHex,
    CubicBezier, Elevation, FontStack, Hex, Layer, Motion, Oklch, Polarity, Radius, Scale, Spacing,
    SpringSpec, StateLayer, Status, Surface, Syntax, Text, Theme, ThemeConfig, ThemeMode,
    ThemeProvider, Tone, TypeStyle, Typography,
};

pub mod prelude {
    pub use nativeview_style::TypedStyle;
    pub use nativeview_view::{AnyModifier, AnyView, ChildrenFn, Modifier, ModifierList};
    #[cfg(feature = "virtual-list")]
    pub use crate::components::{
        FenwickHeightTree, HeightsRevision, RowHeights, ScrollAlign, VirtualList, VirtualListState,
        VirtualSlice,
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
        active_bg, effective_bottom_inset, external_link_modifier, hover_bg, icon_modifier,
        link_href_modifier, link_modifier, open_external_url, provide_icon_registry,
        provide_linking_backend, throw_error, throw_ui_error, ui_error,
        use_effective_bottom_inset, use_form_context, use_keyboard_insets, use_tooltip_trigger,
        with_input_states, with_pressable_states, with_subtle_nav_states, AttributedText, Badge,
        BadgeVariant, Button, ButtonSize, ButtonVariant, CapturedError, Card, CardVariant,
        ChartSelection, ChartView, Checkbox, CheckboxState, Col, Collapsible, ControlAction,
        DateText, DateTextMode, DiffSpan, DiffSpanKind, Draggable, DropZone,
        ErrorBoundary as UiErrorBoundary, ErrorBoundaryReset, ErrorContext, ErrorFallback, Form,
        FormField, FormHiddenField, FormSubmitButton, FormSubmitMethod, FormSubmitPayload, Gauge,
        GaugeStyle, Icon, IconButton, IconDef, IconFlags, IconPack, IconRegistry, IconSize,
        IconSource, Image, ImageFit, ImageSampling, ImageSrc, Input, KeyboardAvoidingView,
        KeyboardInsetFlags, KeyboardInsets, Link, LinkRel, LinkTarget, LinkValue, ListOption,
        Navbar, OwnedIconPack, PressAction, Progress, RadioGroup, RangeSlider, ResolvedIcon, Row,
        ScaledRow, Separator, Slider, SliderRange, Spacer, SpanIndicator, SplitBound, SplitPane,
        SplitPaneState, Stack, StaticIconPack, Switch, TabList, TabPanel, TabTrigger, Table,
        TableAlign, TableBody, TableCell, TableFoot, TableHead, TableHeaderCell, TableHeaderScope,
        TableRow, TabsRoot, TextInput, TextInputEvent, TextInputTable, TextInputValue, TextSpan,
        TextSpanTone, ToggleAction, Toolbar, ToolbarGroup, ToolbarVariant, TooltipTrigger,
        TooltipTriggerContext, UiError, UiErrorReport, ZStack,
    };
    pub use nativeview_accessibility::{AriaSortDirection, TableSemantics, TableSortDirection};
    pub use crate::typeahead::{TypeaheadBuffer, DEFAULT_TYPEAHEAD_TIMEOUT_MS};
    pub use crate::components::{AutofillHint, InputKind, InputMode};
    pub use crate::focus::{
        use_focus_scope, FocusScope, FocusScopeProvider, FocusTrap, FocusTrapAction,
        FocusableEntry, Orientation, RovingFocus,
    };
    pub use crate::form::{FieldHandle, FieldState, FormState, ValidationToken};
    #[cfg(target_arch = "wasm32")]
    pub use crate::form_draft::BrowserLocalStorageFormDraftStorage;
    pub use crate::form_draft::{
        decode_form_draft, encode_form_draft, FormController, FormDraftError, FormDraftStorage,
        FormDraftStore, MemoryFormDraftStorage, NativeFileFormDraftStorage,
        StringKeyValueDraftBackend, StringKeyValueFormDraftStorage,
    };
    pub use crate::history::UndoRedoStack;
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
    pub use crate::theme::{
        use_theme, use_theme_signal, Accent, AppBrand, Appearance, ChartPalette, ColorHex, Theme,
        ThemeConfig, ThemeMode, ThemeProvider,
    };
}
