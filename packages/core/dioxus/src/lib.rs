//! Dioxus (`dioxus-core 0.7`) frontend adapter for `native-view-engine`.
//!
//! Bridges `dioxus_core::WriteMutations` directly into a single-owner [`nve_store::NodeStore`]
//! via [`nve_store::Transaction`] — feeding Headless, Skia, Web (WASM/SSR), and cross-boundary
//! `NVE2` native hosts identically with zero mirror trees, zero `ComponentKind`, and zero
//! optional module dependencies.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

extern crate self as nve_dioxus;

#[doc(hidden)]
pub use dioxus_core_macro::rsx as __dioxus_rsx;
pub use nve_dioxus_macros::rsx;

pub mod dioxus_elements;
pub mod direct_host;
pub use dioxus_elements as elements;
pub mod error_boundary;
mod events;
pub mod hot_patch;
pub mod nve_app;
pub mod render_probe;
pub mod runtime_app;
pub mod signal_archive;
pub mod stream_slot;
mod surface;
mod surface_query;
pub mod table_attr;
#[cfg(test)]
mod tests;
pub mod traits;
pub mod typed_style;
pub mod window_traits;
mod writer;

pub use direct_host::{
    DirectEventBus, DirectEventSubscription, DirectHostHandle, try_use_direct_event_bus,
    try_use_direct_host, use_direct_event, use_direct_event_bus, use_direct_host,
};
pub use elements::{
    ComponentView, CompositionEvent, CompositionEventData, DragEvent, DragEventData, FocusEvent,
    FocusEventData, KeyEvent, KeyEventData, NveEventData, PointerEvent, PointerEventData,
    PointerId, PressEvent, PressEventData, RawNveEvent, ScrollEvent, ScrollEventData, SubmitEvent,
    SubmitEventData, TableEvent, TableEventData, TextEvent, TextEventData,
};
pub use error_boundary::{
    CapturedError, ErrorBoundary, ErrorBoundaryProps, ErrorBoundaryReset, ErrorContext,
    ErrorFallback, UiError, UiErrorReport, throw_error, throw_ui_error, ui_error,
};
pub use nve_abi::{
    DragFileEntry, DragFileHandle, DragOutcomeFlags, DragPayload, DragSessionId, DragSourceKind,
};
pub use nve_app::{DioxusAppSpec, DioxusSurfaceApp};
pub use nve_engine::InteractionTracker;
pub use nve_store::{Length, RowPatch};
pub use nve_tables::input_hints::{AutofillHint, InputMode};
pub use nve_tables::interaction::{CursorKind, FocusModality, InteractionState, StateStyleRule};
pub use nve_tables::layout_ext::{
    GridItemPlacement, GridLayout, GridLine, GridSingleTrack, GridTrack, GridTrackPlacement,
    GridTrackUnit, LayoutDirection, LayoutExt, LogicalInlineEdges, PositionInsets, PositionMode,
    compute_sticky_offset,
};
pub use nve_tables::media::{
    MEDIA_FLAG_HAS_MAX_WIDTH, MEDIA_FLAG_HAS_MIN_WIDTH, MEDIA_FLAG_HAS_REDUCED_MOTION,
    MEDIA_FLAG_REDUCED_MOTION_VAL, MediaEnv, MediaPointer, MediaQuery, ResponsiveRule,
};
pub use nve_tables::paint::{
    BackgroundFill, GradientStop, LinearGradient, RadialGradient, lerp_color_premul,
    sample_gradient_stops,
};
pub use nve_tables::semantics::{NativeRole, ResolvedRole, SemanticScratch};
pub use nve_tables::semantics_query::{RoleQuery, SemanticQueryError, SemanticTree, TextMatch};
pub use nve_tables::tables::{
    Alignment, AriaRole, AriaTriState, Display, DragAcceptMask, DragDrop, DragDropEvent,
    DropEffect, FlexWrap, FontStyle, ImageFit, Overflow, OverflowAnchor, OverflowWrap, Overlay,
    OverlayFlags, OverlayLayer, OverlayPlacement, OverscrollBehavior, PointerCaptureMode,
    PointerEvents, Side, TextAlign, TextDecoration, UserSelect, WhiteSpace, WordBreak,
};
pub use nve_tables::transform::{
    Transform2D, affine_concat, affine_inverse_map_point, affine_map_point,
};
pub use nve_tables::{LayoutSnapshot, StylePatchExt, VisualSnapshot};
pub use runtime_app::{DioxusRuntimeApp, HostEventEmitter, HostProps};
pub use signal_archive::{
    BinValueSlot, HydrationReport, NVE_SIGNAL_ARCHIVE_MAGIC, NVE_SIGNAL_ARCHIVE_VERSION,
    NVE_SIGNAL_DELTA_MAGIC, SignalArchive, SignalArchiveError, SignalCodec, SignalDelta,
    SignalDeltaOp, SignalRegistration, SignalRegistrationId, SignalRegistry, SignalRegistryHandle,
    SignalSlotId, SignalTableSnapshot, SignalValue, SignalValueTag, reconcile_signal_entry,
    signal_slot_id, use_register_signal, use_register_slot, use_signal_registry,
};
pub use stream_slot::{
    NVE_STREAM_SLOT_ATTR, NVE_STREAM_SLOT_NAME_PREFIX, NVE_STREAM_SLOT_ROLE_ATTR,
    NVE_SUSPENSE_ATTR, NveStreamSlot, NveStreamSlotProps, StreamSlotRole, SuspenseSlot,
    SuspenseSlotProps,
};
pub use surface::DioxusSurface;
pub use table_attr::{
    NVE_TABLE_ATTR, TableAttr, TableWriter, table_attr, table_attr_fn, table_attr_fn_with_clear,
};
pub use traits::{
    BUILTIN_TRAIT_COUNT, BuiltinTraitSlot, BuiltinTraits, CanHover, ColorScheme, ContainerSize,
    HasHardwareKeyboard, HighContrast, HostToolkit, KeyboardInsetFlags, KeyboardInsets, Locale,
    Orientation, PlatformOnly, PlatformOs, PointerKind, ReactiveTraitStore, ReducedMotion,
    SafeAreaInsets, ScaleFactor, SizeClass, TextScale, TraitEnvironment, TraitKey, TraitOverrides,
    TraitProvider, TraitResolver, TraitScope, TraitStore, TraitSwitch, UiDensity,
    VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX, VerticalSizeClass, ViewportChangeMask,
    effective_bottom_inset, keyboard_insets_from_visual_viewport, use_environment,
    use_provide_existing_trait_store, use_provide_trait_store, use_trait, use_trait_store,
};
pub use typed_style::{
    NVE_SHOW_ON_ATTR, NVE_TYPED_STYLE_ATTR, PendingResponsiveRule, PendingStateRule,
    PendingStylePatch, ShowOn, TypedStyle, parse_flex_align, parse_flex_direction,
    parse_flex_justify,
};
pub use writer::{DropAccept, DropEffectAttr, NveMutationWriter, StoreMutationTx};

/// Alias matching `elements::events::onblur` (`FocusEvent`) so blur listeners share one canonical payload type.
pub type BlurEventData = FocusEventData;
pub type BlurEvent = FocusEvent;

/// Lightweight `use_signal` hook backed directly by `dioxus_core::use_hook` + `dioxus_signals::Signal`.
pub fn use_signal<T: 'static>(init: impl FnOnce() -> T) -> dioxus_signals::Signal<T> {
    dioxus_core::use_hook(|| dioxus_signals::Signal::new(init()))
}

/// Payload delivered to Dioxus handlers registered for custom host events.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomEventData {
    pub name: String,
    pub data: Vec<u8>,
}

impl CustomEventData {
    /// Decodes an 8-byte little-endian IEEE-754 `f64` payload (e.g. `onsetnumericvalue`),
    /// returning `None` for malformed length or non-finite values.
    #[inline]
    pub fn as_f64(&self) -> Option<f64> {
        let mut r = nve_codec::ByteReader::new(&self.data);
        let v = r.read_f64().ok()?;
        r.finish().ok()?;
        v.is_finite().then_some(v)
    }
}

pub type CustomEvent = dioxus_core::Event<CustomEventData>;

/// Prelude imported by Dioxus NVE apps (`use nve_dioxus::prelude::*;`).
pub mod prelude {
    pub use crate::dioxus_elements;
    pub use crate::direct_host::{
        DirectEventBus, DirectEventSubscription, DirectHostHandle, try_use_direct_event_bus,
        try_use_direct_host, use_direct_event, use_direct_event_bus, use_direct_host,
    };
    pub use crate::elements::{
        ComponentView, CompositionEvent, CompositionEventData, DragEvent, DragEventData,
        FocusEvent, FocusEventData, KeyEvent, KeyEventData, NveEventData, PointerEvent,
        PointerEventData, PointerId, PressEvent, PressEventData, RawNveEvent, ScrollEvent,
        ScrollEventData, SubmitEvent, SubmitEventData, TableEvent, TableEventData, TextEvent,
        TextEventData, events::*,
    };
    pub use crate::error_boundary::{
        CapturedError, ErrorBoundary, ErrorBoundaryProps, ErrorBoundaryReset, ErrorContext,
        ErrorFallback, UiError, UiErrorReport, throw_error, throw_ui_error, ui_error,
    };
    pub use crate::rsx;
    pub use crate::signal_archive::{
        SignalRegistration, SignalRegistrationId, SignalRegistryHandle, SignalSlotId,
        use_register_signal, use_register_slot, use_signal_registry,
    };
    pub use crate::stream_slot::{NveStreamSlot, StreamSlotRole, SuspenseSlot};
    pub use crate::table_attr::{
        NVE_TABLE_ATTR, TableAttr, TableWriter, table_attr, table_attr_fn, table_attr_fn_with_clear,
    };
    pub use crate::traits::{
        CanHover, ColorScheme, ContainerSize, HasHardwareKeyboard, HighContrast, HostToolkit,
        KeyboardInsetFlags, KeyboardInsets, Locale, Orientation, PlatformOnly, PlatformOs,
        PointerKind, ReactiveTraitStore, ReducedMotion, SafeAreaInsets, ScaleFactor, SizeClass,
        TextScale, TraitEnvironment, TraitKey, TraitOverrides, TraitProvider, TraitScope,
        TraitStore, TraitSwitch, UiDensity, VerticalSizeClass, use_environment,
        use_provide_existing_trait_store, use_provide_trait_store, use_trait, use_trait_store,
    };
    pub use crate::typed_style::{
        NVE_SHOW_ON_ATTR, NVE_TYPED_STYLE_ATTR, PendingStylePatch, ShowOn, TypedStyle,
    };
    pub use crate::use_signal;
    pub use crate::writer::{DropAccept, DropEffectAttr};
    pub use crate::{BlurEvent, BlurEventData, CustomEvent, CustomEventData, DioxusSurface};
    pub use dioxus_core;
    pub use dioxus_core::{
        Element, IntoDynNode, VNode, VirtualDom, consume_context, current_scope_id,
        provide_context, spawn, try_consume_context, use_drop, use_hook,
    };
    pub use dioxus_core_macro::{Props, component};
    pub use dioxus_signals;
    pub use dioxus_signals::{ReadableExt, Signal, WritableExt};
    pub use nve_abi::{
        ColorRgba, Dimension, DragFileEntry, DragFileHandle, DragOutcomeFlags, DragPayload,
        DragSessionId, DragSourceKind, EdgeInsets, FlexAlign, FlexDirection, FlexJustify,
    };
    pub use nve_store::{Length, RowPatch};
    pub use nve_tables::StylePatchExt;
    pub use nve_tables::input_hints::{AutofillHint, InputMode};
    pub use nve_tables::interaction::{CursorKind, InteractionState, StateStyleRule};
    pub use nve_tables::layout_ext::{
        GridLine, GridSingleTrack, GridTrack, GridTrackPlacement, GridTrackUnit, LayoutDirection,
        PositionMode,
    };
    pub use nve_tables::media::{MediaQuery, ResponsiveRule};
    pub use nve_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
    pub use nve_tables::tables::{
        AlignSelf, Alignment, Display, DragAcceptMask, DragDrop, DragDropEvent, DropEffect,
        FlexWrap, FontStyle, ImageFit, Overflow, OverflowAnchor, OverflowWrap, Overlay,
        OverlayFlags, OverlayLayer, OverlayPlacement, OverscrollBehavior, PointerCaptureMode,
        PointerEvents, Side, TextAlign, TextDecoration, UserSelect, WhiteSpace, WordBreak,
    };
    pub use nve_tables::transform::Transform2D;
}
