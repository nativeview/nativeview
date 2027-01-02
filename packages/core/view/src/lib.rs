//! `NodeStore`-native fine-grained Push-Pull UI view layer with zero virtual DOM overhead.
//!
//! `nativeview-view` connects the reactive graph (`nativeview-reactive`) directly to columnar
//! `NodeStore` word tables (`nativeview-store` / `nativeview-tables` / `nativeview-style`). Every
//! signal update patches only the affected table words inside a single transaction—no VDOM tree
//! diffing, no string-encoded styles, and zero heap allocations on steady-state event bubbling.
//! Most application authors import this layer through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate (`nativeview::prelude::*`).
//!
//! ![Native View Engine Reactivity & View Pipeline](https://nativeview.org/assets/docs/reactivity-flow.svg)
//!
//! ## Quick Start
//!
//! Mount a reactive view tree onto a [`ReactiveSurface`], mutate a signal, and reconcile directly
//! into `NodeStore` with zero VDOM diffing:
//!
//! ```rust
//! use std::cell::Cell;
//! use std::rc::Rc;
//! use nativeview_abi::{FrameId, SurfaceId};
//! use nativeview_reactive::Signal;
//! use nativeview_style::TypedStyle;
//! use nativeview_tables::tables::{register_core_tables, TextContent};
//! use nativeview_view::{Node, ReactiveSurface, Text};
//!
//! # register_core_tables();
//! let count_slot: Rc<Cell<Option<Signal<i32>>>> = Rc::new(Cell::new(None));
//! let slot = Rc::clone(&count_slot);
//! let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
//!     let count = Signal::new(0i32);
//!     slot.set(Some(count));
//!     Node::new()
//!         .style(TypedStyle::col().gap(8.0))
//!         .children(Text(move || format!("Count: {}", count.get())))
//! });
//!
//! surface.reconcile(FrameId(1));
//! {
//!     let _enter = surface.runtime().enter();
//!     count_slot.get().unwrap().set(42);
//! }
//! let changes = surface.reconcile(FrameId(2));
//! assert!(!changes.is_empty());
//! let has_updated_text = surface.store().live_nodes().any(|id| {
//!     surface
//!         .store()
//!         .try_row::<TextContent>(id)
//!         .is_some_and(|t| t.text() == "Count: 42")
//! });
//! assert!(has_updated_text);
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `macros` | **Yes** | Re-exports `view!`, `#[component]`, `#[derive(FlatState)]`, and `#[derive(ReactiveStore)]` from `nativeview-view-macros`. |
//! | `probe` | No | Exposes `RenderProbe` mount/remove/effect/event counters on [`ReactiveSurface`]. |
//!
//! ## Architecture & Key Types
//!
//! - [`ReactiveSurface`] — owns a `NodeStore`, `ReactiveRuntime`, [`ChildGroupTree`], and
//!   [`EventRegistry`] with a strict `poll_work` / `wait_for_work` / `reconcile` split.
//! - [`View`], [`AnyView`], [`ChildrenFn`], & [`LazyChildren`] — zero-cost mountable UI traits
//!   and type-erased/repeatable child factories.
//! - [`Node`], [`LeafNode`], [`Text`], & [`TextView`] — direct `NodeStore` node builders sharing
//!   fast-lane style, layout, ARIA, identity, ref, and event modifiers.
//! - [`Prop`], [`OptProp`], [`TextProp`], & [`OptTextProp`] — 4-type marker-parameterized reactive
//!   prop system accepting literals, reactive handles, and closures without inference ambiguity.
//! - [`Show`], [`Match`], [`MatchSwitch`], [`For`], [`ForKeyed`], [`KeyedRemount`],
//!   [`SuspenseBoundary`], & [`ErrorBoundary`] — fine-grained control flow backed by
//!   [`ChildGroupTree`] with zero wrapper nodes in `NodeStore`.
//! - [`RetainPolicy`], [`For::retain`], & [`KeepAliveSwitch`] — keep views that leave the screen
//!   mounted but hidden, with suspended effects, instead of disposing them.
//! - [`Modifier`], [`ModifierList`], [`AriaProps`], [`DragProps`], [`ScrollProps`], &
//!   [`EventRegistry`] — composable table/event/accessibility modifiers with automatic scope
//!   cleanup.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

extern crate self as nativeview_view;

pub mod context;
pub mod control;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod events;
mod focus;
mod frame_loop;
pub mod hooks;
pub mod modifier;
pub mod node;
#[cfg(feature = "origins")]
pub mod origins;
#[cfg(not(feature = "origins"))]
mod origins;
/// Put `#[origins(callers)]` on the `impl` of a trait that adds builder methods to [`Node`],
/// [`LeafNode`] or [`TextView`], so what they set leads to the call and not into the trait.
#[cfg(feature = "origins")]
pub use nativeview_abi_macros::origins;
/// Put `#[origins(callers)]` on the `impl` of a trait that adds builder methods to [`Node`],
/// [`LeafNode`] or [`TextView`], so what they set leads to the call and not into the trait.
#[cfg(not(feature = "origins"))]
pub use nativeview_abi_macros::without_origins as origins;
pub use origins::{SurroundingsOverride, provide_surroundings_wrapper};
pub mod prop;
pub mod region;
pub mod safe_area;
mod scroll_around;
mod scroll_to;
pub mod story;
pub mod surface;
pub mod theme;
pub mod traits;
pub mod view;

/// Compile-time flag indicating whether the opt-in `devtools` instrumentation feature is enabled.
///
/// `#[component]` checks this constant inside `if ::nativeview_view::DEVTOOLS_ENABLED` so release
/// builds without `devtools` dead-code-eliminate both the call and component name string literals.
pub const DEVTOOLS_ENABLED: bool = cfg!(feature = "devtools");

#[cfg(any(test, feature = "probe"))]
pub use context::RenderProbe;
pub use context::{ChildTarget, MountCx, with_mount_cx};
pub use control::{
    BranchUpdate, ChunkLoadFuture, ChunkLoaderFn, ChunkPrefetcherFn, DEFAULT_MAX_HIDDEN,
    DEFAULT_MAX_SNAPSHOTS, Deferred, ErrorBoundary, ErrorBoundaryContext, For, ForKeyed,
    ForKeyedRange, IntoResetKey, KeepAlive, KeepAliveSwitch, KeyedRemount, LazyCache, LazyView,
    LoadWasmChunkFuture, MAX_CHUNK_ID_LEN, Match, MatchSwitch, MemoryPressurePolicy, MountBudget,
    Portal, PortalKey, PortalShow, PortalTarget, ProgressiveHandle, ProgressiveMount, RetainPolicy,
    RetainSet, RetainSlot, SPLIT_CHUNK_FILE_PREFIX, SPLIT_HOST_FN, SPLIT_HOST_OBJECT,
    SPLIT_HOST_PREFETCH_FN, SPLIT_SYMBOL_PREFIX, Show, SplitChunk, SplitChunkError,
    SuspendedHideMode, SuspenseBoundary, clear_split_chunk_prefetcher, clear_wasm_chunk_loader,
    is_valid_chunk_id, is_wasm_chunk_loaded, load_wasm_chunk, mark_split_chunk_loaded,
    prefetch_split_chunk, provide_portal_scope, reset_wasm_chunk_cache,
    set_default_split_chunk_is_loaded, set_default_split_chunk_prefetcher,
    set_default_wasm_chunk_loader, set_split_chunk_prefetcher, set_wasm_chunk_loader,
    split_export_symbol, use_error_boundary, validate_chunk_id,
};
#[cfg(feature = "devtools")]
pub use devtools::{ComponentFrame, ComponentId, ComponentTrace};
pub use events::{
    ContactFollower, ContactNotice, ContactWatcher, ContextMenuModifier, CustomEventModifier,
    DragPayloadView, EventCx, EventListener, EventRegistry, FocusWithin, FrameJob, FrameJobHandle,
    FrameRank, FrameShare, FrameStep, ListenerToken, PointerContact, PostDispatchHookId,
    PostDispatchModifier, RawEventModifier, ReconcileEndModifier, TypedEventModifier,
    ViewFrameTick, ViewInputCtx, ViewInputInterceptor, create_deferred_effect,
    on_dispatch_batch_end, on_reconcile_end, register_frame_job,
};
pub use focus::request_focus;
pub use frame_loop::{FrameLoop, use_frame_loop};
pub use hooks::{
    ControlledSignal, NodeRef, use_controlled_signal, use_node_rect, use_node_rect_when,
    use_node_ref, use_root_pointer,
};
pub use modifier::{
    AnyModifier, AriaProps, DragProps, Modifier, ModifierFn, ModifierList, OnVisibleModifier,
    ScrollMemory, ScrollPlace, ScrollPosition, ScrollProps, TableCleanupModifier,
    TableEffectModifier, TableFnModifier, WhenModifier, WhenTableModifier, merge_aria_ids,
    on_visible, on_visible_with, table_cleanup, table_effect, table_fn, table_value,
};
pub use nativeview_abi::MenuInput;
pub use nativeview_abi::{
    PasteFileRef, PastePayloadView, VisibilityChange, VisibilityOptions, sanitize_paste_html,
};
pub use nativeview_reactive::with_component_mount;
pub use nativeview_tables::tables::AriaRole;
pub use nativeview_tables::tables::MaintainVisibleContentPosition;
pub use nativeview_tables::tables::{KeyModifiers, MenuInputs};
pub use node::{
    LeafNode, ListItem, ListMarker, Node, NodeDataExt, OrderedList, Text, TextView, UnorderedList,
};
pub use prop::{
    IntoOptProp, IntoOptTextProp, IntoProp, IntoStyleSpecProp, IntoTextProp, OptProp, OptTextProp,
    Prop, PropConvertFrom, TextProp, markers, style_markers,
};
pub use region::{ChildGroupTree, CommitError, Region, RegionChild, RegionId, ReparentError};
pub use safe_area::{
    BrowserViewportAlignment, DisplayCornerRadii, DisplayCutout, DisplayCutoutEdge,
    DisplayCutoutFlags, DisplayCutoutKind, FoldableDisplayMode, NvDisplayCutoutRect,
    SafariToolbarMode, SafeArea, SafeAreaEdges, SafeAreaInsets, ScreenOrientationKind,
    use_browser_viewport_alignment, use_display_corner_radii, use_display_cutout,
    use_safe_area_insets, use_window_display_corner_radii, use_window_display_cutout,
    use_window_safe_area_insets,
};
pub use scroll_around::use_scroll_around;
pub use scroll_to::scroll_to;
pub use story::{
    STORY_STAGE_TEST_ID, StoryContext, StoryDirection, StoryId, StoryPlatform, StoryPointer,
    StoryPolarity, StoryRegistry, StorySpec, list_stories, lookup_story, lookup_story_by_id,
    register_story, stories_in_group,
};
pub use surface::{
    MemoryPressureBridge, ReactiveSurface, on_memory_pressure, on_memory_pressure_in_scope,
    set_surface_warning_sink,
};
pub use theme::{
    ScopedTheme, ThemeScope, use_length_token, use_style_env, use_theme_scope,
    use_theme_style_cache, use_theme_values, use_token,
};
pub use traits::{
    PlatformOnly, TraitProvider, TraitScope, TraitSwitch, TraitValueScope, is_web_dom_host,
    override_traits_in_scope,
};
pub use view::{
    AnyView, ChildrenFn, IntoAnyView, IntoChildrenFn, LazyChildren, StaticAnd, StaticFalse,
    StaticTrue, StaticWitness, TextPropWitness, View, ViewFn, ViewWitness, WithStatic,
};

/// The macros alone: `crate::view` also names the module `view`, and a crate that re-exports this one
/// under that name could not take the macro from the prelude.
#[cfg(feature = "macros")]
mod macros {
    pub use nativeview_view_macros::{FlatState, ReactiveStore, story};
    #[cfg(not(feature = "origins"))]
    pub use nativeview_view_macros::{component, view};
    #[cfg(feature = "origins")]
    pub use nativeview_view_macros::{
        component_with_origins as component, view_with_origins as view,
    };
}
#[cfg(feature = "macros")]
pub use macros::{FlatState, ReactiveStore, component, story, view};

#[doc(hidden)]
pub mod __macro_support {
    pub use crate::node::template::{
        NO_STYLE, StaticOp, StaticTemplate, mount_node_with_children, mount_template,
    };
    #[cfg(feature = "origins")]
    pub use crate::origins::template::{BuiltOp, BuiltTemplate, mount_live_template};
    pub use crate::prop::interp::{
        AsReactiveHandle, EagerInterpCapture, EagerSlot, ForKeyWrap, InterpWrap, IntoForVec,
        OwnedForKey, ReactiveHandle, ReactiveSlot, Set, Unset,
    };
    pub use crate::view::{
        FnViewReturn, StaticFalse, StaticTrue, StaticWitness, and_witness, fn_view_is_static,
        tag_static, text_with_witness, view_witness,
    };
    pub use nativeview_reactive as reactive;
    #[cfg(feature = "origins")]
    pub use nativeview_store::NodeId;
    pub use nativeview_style as style;
    #[cfg(feature = "origins")]
    pub use nativeview_style_live::{Code as LiveCode, Expr as LiveExpr};

    /// Transparent wrapper around a component construction callsite [`core::panic::Location`]
    /// whose `PartialEq`, `Eq`, `PartialOrd`, `Ord`, and `Hash` implementations ignore the
    /// callsite so `#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]` on `#[component]` structs
    /// compares only the component's props regardless of where it is constructed.
    #[derive(Clone, Copy, Debug)]
    #[repr(transparent)]
    pub struct CallSitePlace(pub &'static ::core::panic::Location<'static>);

    impl PartialEq for CallSitePlace {
        #[inline]
        fn eq(&self, _: &Self) -> bool {
            true
        }
    }

    impl Eq for CallSitePlace {}

    impl PartialOrd for CallSitePlace {
        #[inline]
        fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }

    impl Ord for CallSitePlace {
        #[inline]
        fn cmp(&self, _: &Self) -> core::cmp::Ordering {
            core::cmp::Ordering::Equal
        }
    }

    impl core::hash::Hash for CallSitePlace {
        #[inline]
        fn hash<H: core::hash::Hasher>(&self, _: &mut H) {}
    }
}

/// Convenient prelude re-exporting the everyday view-layer building blocks.
pub mod prelude {
    pub use crate::context::{ChildTarget, MountCx};
    pub use crate::control::{
        BranchUpdate, Deferred, ErrorBoundary, ErrorBoundaryContext, For, ForKeyed, IntoResetKey,
        KeepAlive, KeepAliveSwitch, KeyedRemount, LazyCache, LazyView, Match, MatchSwitch,
        MountBudget, ProgressiveHandle, ProgressiveMount, RetainPolicy, Show, SplitChunk,
        SplitChunkError, SuspenseBoundary, use_error_boundary,
    };
    pub use crate::events::{
        ContextMenuModifier, CustomEventModifier, DragPayloadView, EventCx, EventListener,
        PostDispatchHookId, PostDispatchModifier, RawEventModifier, ReconcileEndModifier,
        TypedEventModifier, on_dispatch_batch_end, on_reconcile_end,
    };
    pub use crate::frame_loop::{FrameLoop, use_frame_loop};
    pub use crate::hooks::{
        ControlledSignal, NodeRef, use_controlled_signal, use_node_rect, use_node_rect_when,
        use_node_ref,
    };
    #[cfg(feature = "macros")]
    pub use crate::macros::{FlatState, ReactiveStore, component, story, view};
    pub use crate::modifier::{
        AnyModifier, AriaProps, DragProps, Modifier, ModifierFn, ModifierList, ScrollProps,
        WhenModifier, WhenTableModifier, merge_aria_ids, table_cleanup, table_effect, table_fn,
        table_value,
    };
    pub use crate::node::{
        LeafNode, ListItem, ListMarker, Node, NodeDataExt, OrderedList, Text, TextView,
        UnorderedList,
    };
    pub use crate::prop::{
        IntoOptProp, IntoOptTextProp, IntoProp, IntoStyleSpecProp, IntoTextProp, OptProp,
        OptTextProp, Prop, PropConvertFrom, TextProp,
    };
    pub use crate::safe_area::{
        BrowserViewportAlignment, DisplayCornerRadii, DisplayCutout, DisplayCutoutEdge,
        DisplayCutoutFlags, DisplayCutoutKind, FoldableDisplayMode, NvDisplayCutoutRect,
        SafariToolbarMode, SafeArea, SafeAreaEdges, SafeAreaInsets, ScreenOrientationKind,
        use_browser_viewport_alignment, use_display_corner_radii, use_display_cutout,
        use_safe_area_insets, use_window_display_corner_radii, use_window_display_cutout,
        use_window_safe_area_insets,
    };
    pub use crate::story::{
        StoryContext, StoryDirection, StoryId, StoryPlatform, StoryPointer, StoryPolarity,
        StoryRegistry, StorySpec,
    };
    pub use crate::surface::{
        MemoryPressureBridge, ReactiveSurface, on_memory_pressure, on_memory_pressure_in_scope,
    };
    pub use crate::theme::{
        ScopedTheme, ThemeScope, use_length_token, use_style_env, use_theme_scope,
        use_theme_style_cache, use_theme_values, use_token,
    };
    pub use crate::traits::{
        PlatformOnly, TraitProvider, TraitScope, TraitSwitch, TraitValueScope,
    };
    pub use crate::view::{
        AnyView, ChildrenFn, IntoAnyView, IntoChildrenFn, LazyChildren, StaticWitness, View,
        WithStatic,
    };
    pub use crate::{define_split_fn, define_split_view, lazy_split_view};
    pub use nativeview_abi::MenuInput;
    pub use nativeview_reactive::with_component_mount;
    pub use nativeview_tables::tables::{
        AriaRole, KeyModifiers, MaintainVisibleContentPosition, MenuInputs,
    };
}

/// Reads the owned [`nativeview_tables::tables::TextContent`] of the node matching `test_id`
/// inside `surface`.
pub fn surface_text_of(surface: &ReactiveSurface, test_id: &str) -> Result<String, String> {
    nativeview_tables::text_of_test_id(surface.store(), test_id)
}
