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

pub mod actions;
pub mod direct_host;
pub mod dioxus_elements;
pub use dioxus_elements as elements;
pub mod error_boundary;
mod events;
pub mod host_bridge;
pub mod hot_patch;
pub mod app;
pub mod multi_surface;
pub use app::nve_app;
pub use app::runtime_app;
pub mod shared_atom;
pub mod signal_archive;
pub mod stream_slot;
mod surface;
pub mod render_probe;
pub mod table_attr;
#[cfg(test)]
mod tests;
pub mod traits;
pub mod typed_style;
pub use traits::window as window_traits;
mod writer;

pub use elements::{
    ComponentView, CompositionEvent, CompositionEventData, DragEvent, DragEventData, FocusEvent,
    FocusEventData, KeyEvent, KeyEventData, NveEventData, PointerEvent, PointerEventData,
    PointerId, PressEvent, PressEventData, RawNveEvent, ScrollEvent, ScrollEventData, SubmitEvent,
    SubmitEventData, TableEvent, TableEventData, TextEvent, TextEventData,
};
pub use error_boundary::{
    throw_error, throw_ui_error, ui_error, CapturedError, ErrorBoundary, ErrorBoundaryProps,
    ErrorBoundaryReset, ErrorContext, ErrorFallback, UiError, UiErrorReport,
};
pub use nve_tables::input_hints::{AutofillHint, InputMode};
pub use nve_tables::interaction::{
    CursorKind, FocusModality, InteractionState, StateStyleRule,
};
pub use nve_tables::layout_ext::{
    compute_sticky_offset, GridItemPlacement, GridLayout, GridLine, GridSingleTrack, GridTrack,
    GridTrackPlacement, GridTrackUnit, LayoutDirection, LayoutExt, LogicalInlineEdges,
    PositionInsets, PositionMode,
};
pub use nve_tables::media::{
    MediaEnv, MediaPointer, MediaQuery, ResponsiveRule, MEDIA_FLAG_HAS_MAX_WIDTH,
    MEDIA_FLAG_HAS_MIN_WIDTH, MEDIA_FLAG_HAS_REDUCED_MOTION, MEDIA_FLAG_REDUCED_MOTION_VAL,
};
pub use nve_abi::{
    DragFileEntry, DragFileHandle, DragOutcomeFlags, DragPayload, DragSessionId, DragSourceKind,
};
pub use nve_tables::tables::{
    AdaptivePaint, Alignment, AriaRole, AriaTriState, Display, DragAcceptMask, DragDrop,
    DragDropEvent, DropEffect, FlexWrap, FontStyle, ImageFit, ImageSampling, Overflow,
    OverflowAnchor, OverflowWrap, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement,
    OverscrollBehavior, PointerCaptureMode, PointerEvents, SemanticTone, Side, SystemColor,
    TextAlign, TextDecoration, UserSelect, WhiteSpace, WordBreak,
};
pub use nve_tables::semantics::{NativeRole, ResolvedRole, SemanticScratch};
pub use nve_tables::semantics_query::{RoleQuery, SemanticQueryError, SemanticTree, TextMatch};
pub use nve_tables::{LayoutSnapshot, StylePatchExt, VisualSnapshot};
pub use nve_store::{Length, RowPatch};
pub use nve_engine::InteractionTracker;
pub use nve_tables::paint::{
    lerp_color_premul, sample_gradient_stops, BackgroundFill, GradientStop, LinearGradient,
    RadialGradient,
};
pub use nve_tables::transform::{
    affine_concat, affine_inverse_map_point, affine_map_point, Transform2D,
};
pub use direct_host::{
    try_use_direct_event_bus, try_use_direct_host, use_direct_event, use_direct_event_bus,
    use_direct_host, use_direct_session_event, DirectEventBus, DirectEventSubscription,
    DirectHostHandle,
};
pub use multi_surface::{
    create_multi_surface, create_multi_surface_runtime_app, DioxusMultiSurfaceApp,
    DioxusMultiSurfaceNveApp, SurfaceMountCtx, INITIAL_PROPS_PROP, SURFACE_KEY_PROP,
};
pub use host_bridge::{HostCommands, HostEventEmitter, HostProps};
pub use nve_app::{DioxusAppSpec, DioxusSurfaceApp};
pub use runtime_app::DioxusRuntimeApp;
pub use shared_atom::{
    use_shared_atom, SharedAtom, SharedAtomBridge, SharedAtomHandle, SharedAtomReadGuard,
};
pub use signal_archive::{
    reconcile_signal_entry, signal_slot_id, use_register_signal, use_register_slot,
    use_signal_registry, BinValueSlot, HydrationReport, SignalArchive, SignalArchiveError,
    SignalCodec, SignalDelta, SignalDeltaOp, SignalRegistration, SignalRegistrationId,
    SignalRegistry, SignalRegistryHandle, SignalSlotId, SignalTableSnapshot, SignalValue,
    SignalValueTag, NVE_SIGNAL_ARCHIVE_MAGIC, NVE_SIGNAL_ARCHIVE_VERSION, NVE_SIGNAL_DELTA_MAGIC,
};
pub use stream_slot::{
    NveStreamSlot, NveStreamSlotProps, StreamSlotRole, SuspenseSlot, SuspenseSlotProps,
    NVE_STREAM_SLOT_ATTR, NVE_STREAM_SLOT_NAME_PREFIX, NVE_STREAM_SLOT_ROLE_ATTR,
    NVE_SUSPENSE_ATTR,
};
pub use surface::DioxusSurface;
pub use actions::{PressAction, ToggleAction};
pub use table_attr::{
    table_attr, table_attr_fn, table_attr_fn_with_clear, TableAttr, TableWriter, NVE_TABLE_ATTR,
};
pub use traits::{
    effective_bottom_inset, keyboard_insets_from_visual_viewport, use_environment,
    use_provide_existing_trait_store, use_provide_trait_store, use_trait, use_trait_store,
    BuiltinTraitSlot, BuiltinTraits, CanHover, ColorScheme, ContainerSize, HasHardwareKeyboard,
    HighContrast, HostToolkit, KeyboardInsetFlags, KeyboardInsets, Locale, Orientation,
    PlatformOnly, PlatformOs, PointerKind, ReactiveTraitStore, ReducedMotion, SafeAreaInsets,
    ScaleFactor, SizeClass, TextScale, TraitEnvironment, TraitKey, TraitOverrides, TraitProvider,
    TraitResolver, TraitScope, TraitStore, TraitSwitch, UiDensity, VerticalSizeClass,
    ViewportChangeMask, BUILTIN_TRAIT_COUNT, VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX,
};
pub use typed_style::{
    parse_flex_align, parse_flex_direction, parse_flex_justify, AdaptiveColor, AdaptivePaintSpec,
    PendingResponsiveRule, PendingStateRule, PendingStylePatch, ShowOn, TypedStyle,
    NVE_SHOW_ON_ATTR, NVE_TYPED_STYLE_ATTR,
};
pub use writer::{
    table_listener_attr, DropAccept, DropEffectAttr, NveMutationWriter, StoreMutationTx,
    TableListenerAttr,
};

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
    pub use crate::elements::{
        events::*, ComponentView, CompositionEvent, CompositionEventData, DragEvent, DragEventData,
        FocusEvent, FocusEventData, KeyEvent, KeyEventData, NveEventData, PointerEvent,
        PointerEventData, PointerId, PressEvent, PressEventData, RawNveEvent, ScrollEvent,
        ScrollEventData, SubmitEvent, SubmitEventData, TableEvent, TableEventData, TextEvent,
        TextEventData,
    };
    pub use crate::error_boundary::{
        throw_error, throw_ui_error, ui_error, CapturedError, ErrorBoundary, ErrorBoundaryProps,
        ErrorBoundaryReset, ErrorContext, ErrorFallback, UiError, UiErrorReport,
    };
    pub use crate::stream_slot::{NveStreamSlot, StreamSlotRole, SuspenseSlot};
    pub use crate::actions::{PressAction, ToggleAction};
    pub use crate::table_attr::{
        table_attr, table_attr_fn, table_attr_fn_with_clear, TableAttr, TableWriter,
        NVE_TABLE_ATTR,
    };
    pub use crate::traits::{
        use_environment, use_provide_existing_trait_store, use_provide_trait_store, use_trait,
        use_trait_store, CanHover, ColorScheme, ContainerSize, HasHardwareKeyboard, HighContrast,
        HostToolkit, KeyboardInsetFlags, KeyboardInsets, Locale, Orientation, PlatformOnly,
        PlatformOs, PointerKind, ReactiveTraitStore, ReducedMotion, SafeAreaInsets, ScaleFactor,
        SizeClass, TextScale, TraitEnvironment, TraitKey, TraitOverrides, TraitProvider,
        TraitScope, TraitStore, TraitSwitch, UiDensity, VerticalSizeClass,
    };
    pub use crate::typed_style::{
        AdaptiveColor, AdaptivePaintSpec, PendingStylePatch, ShowOn, TypedStyle, NVE_SHOW_ON_ATTR,
        NVE_TYPED_STYLE_ATTR,
    };
    pub use crate::direct_host::{
        try_use_direct_event_bus, try_use_direct_host, use_direct_event, use_direct_event_bus,
        use_direct_host, use_direct_session_event, DirectEventBus, DirectEventSubscription,
        DirectHostHandle,
    };
    pub use crate::signal_archive::{
        use_register_signal, use_register_slot, use_signal_registry, SignalRegistration,
        SignalRegistrationId, SignalRegistryHandle, SignalSlotId,
    };
    pub use crate::multi_surface::{DioxusMultiSurfaceApp, SurfaceMountCtx};
    pub use crate::shared_atom::{use_shared_atom, SharedAtom, SharedAtomHandle};
    pub use crate::{BlurEvent, BlurEventData, CustomEvent, CustomEventData, DioxusSurface};
    pub use dioxus_core;
    pub use dioxus_core::{
        consume_context, current_scope_id, provide_context, spawn, try_consume_context, use_drop,
        use_hook, Element, IntoDynNode, VNode, VirtualDom,
    };
    pub use crate::rsx;
    pub use dioxus_core_macro::{component, Props};
    pub use crate::use_signal;
    pub use dioxus_signals;
    pub use dioxus_signals::{ReadableExt, Signal, WritableExt};
    pub use crate::writer::{table_listener_attr, DropAccept, DropEffectAttr, TableListenerAttr};
    pub use nve_abi::{
        ColorRgba, Dimension, DragFileEntry, DragFileHandle, DragOutcomeFlags, DragPayload,
        DragSessionId, DragSourceKind, EdgeInsets, FlexAlign, FlexDirection, FlexJustify,
    };
    pub use nve_tables::interaction::{CursorKind, InteractionState, StateStyleRule};
    pub use nve_tables::layout_ext::{
        GridLine, GridSingleTrack, GridTrack, GridTrackPlacement, GridTrackUnit, LayoutDirection,
        PositionMode,
    };
    pub use nve_tables::container::ContainerQuery;
    pub use nve_tables::media::{MediaQuery, ResponsiveRule};
    pub use nve_tables::tables::{
        AdaptivePaint, AlignSelf, Alignment, ContainerType, Display, DragAcceptMask, DragDrop,
        DragDropEvent, DropEffect, FlexWrap, FontStyle, ImageFit, ImageSampling, Overflow,
        OverflowAnchor, OverflowWrap, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement,
        OverscrollBehavior, PointerCaptureMode, PointerEvents, SemanticTone, Side, SystemColor,
        TextAlign, TextDecoration, UserSelect, WhiteSpace, WordBreak,
    };
    pub use nve_tables::StylePatchExt;
    pub use nve_store::{Length, RowPatch};
    pub use nve_tables::input_hints::{AutofillHint, InputMode};
    pub use nve_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
    pub use nve_tables::transform::Transform2D;
}
