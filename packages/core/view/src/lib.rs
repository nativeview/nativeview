//! `NodeStore`-native fine-grained Push-Pull UI view layer (`nativeview-view`).
//!
//! - Zero VDOM: [`Node`], child-free [`LeafNode`], and single-node [`Text`] write directly into
//!   `NodeStore` word tables.
//! - 4-type marker-parameterized props: [`Prop`], [`OptProp`], [`TextProp`], [`OptTextProp`].
//! - Deferred batched [`ChildGroupTree`] with zero overhead on static containers and isolated
//!   inactive `Region::Switch` branches (`Show`, `Match`, `For`, `ForKeyed`, `KeyedRemount`,
//!   `SuspenseBoundary`, `ErrorBoundary`).
//! - Uniform zero-alloc [`EventRegistry`] with stack-allocated bubbling and re-entrant
//!   `EventBatchBuf`.
//! - [`ReactiveSurface`] with strict `poll_work` / `wait_for_work` / `reconcile` split and
//!   optional `hot-reload` `HotPatchIndex` integration.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod context;
pub mod control;
pub mod events;
pub mod hooks;
pub mod modifier;
pub mod node;
pub mod prop;
pub mod region;
pub mod surface;
pub mod traits;
pub mod view;

#[cfg(any(test, feature = "probe"))]
pub use context::RenderProbe;
pub use context::{ChildTarget, MountCx};
pub use control::{
    BranchUpdate, ErrorBoundary, For, ForKeyed, ForKeyedRange, KeyedRemount, Match, MatchSwitch,
    Show, SuspenseBoundary,
};
pub use events::{
    CustomEventModifier, DragPayloadView, EventCx, EventListener, EventRegistry, ListenerToken,
    RawEventModifier, TypedEventModifier, ViewInputCtx, ViewInputInterceptor,
};
pub use hooks::{use_controlled_signal, use_node_rect, use_node_ref, ControlledSignal, NodeRef};
pub use nativeview_reactive::with_component_mount;
pub use modifier::{
    merge_aria_ids, table_cleanup, table_effect, table_fn, table_value, AnyModifier, AriaProps, DragProps,
    Modifier, ModifierList, ScrollProps, TableCleanupModifier, TableEffectModifier,
    TableFnModifier, WhenModifier, WhenTableModifier,
};
pub use node::{LeafNode, Node, Text, TextView};
pub use prop::{
    markers, IntoOptProp, IntoOptTextProp, IntoProp, IntoTextProp, OptProp, OptTextProp, Prop,
    TextProp,
};
pub use region::{ChildGroupTree, Region, RegionChild, RegionId};
pub use surface::ReactiveSurface;
pub use traits::{PlatformOnly, TraitProvider, TraitScope, TraitSwitch, TraitValueScope};
pub use view::{
    AnchoredView, AnyView, ChildrenFn, IntoAnyView, IntoChildrenFn, LazyChildren, View,
};

#[cfg(feature = "macros")]
pub use nativeview_view_macros::{component, view, FlatState, ReactiveStore};

#[doc(hidden)]
pub mod __macro_support {
    pub use crate::prop::interp::{
        AsReactiveHandle, EagerInterpCapture, EagerSlot, ForKeyWrap, InterpWrap, IntoForVec,
        OwnedForKey, ReactiveHandle, ReactiveSlot, Set, Unset,
    };
}

/// Convenient prelude re-exporting the everyday view-layer building blocks.
pub mod prelude {
    pub use crate::context::{ChildTarget, MountCx};
    pub use crate::control::{
        BranchUpdate, ErrorBoundary, For, ForKeyed, KeyedRemount, Match, MatchSwitch, Show,
        SuspenseBoundary,
    };
    pub use crate::events::{
        CustomEventModifier, DragPayloadView, EventCx, EventListener, RawEventModifier,
        TypedEventModifier,
    };
    pub use crate::hooks::{
        use_controlled_signal, use_node_rect, use_node_ref, ControlledSignal, NodeRef,
    };
    pub use nativeview_reactive::with_component_mount;
    pub use crate::modifier::{
        merge_aria_ids, table_cleanup, table_effect, table_fn, table_value, AnyModifier, AriaProps, DragProps,
        Modifier, ModifierList, ScrollProps, WhenModifier, WhenTableModifier,
    };
    pub use crate::node::{LeafNode, Node, Text, TextView};
    pub use crate::prop::{
        IntoOptProp, IntoOptTextProp, IntoProp, IntoTextProp, OptProp, OptTextProp, Prop, TextProp,
    };
    pub use crate::surface::ReactiveSurface;
    pub use crate::traits::{
        PlatformOnly, TraitProvider, TraitScope, TraitSwitch, TraitValueScope,
    };
    pub use crate::view::{
        AnchoredView, AnyView, ChildrenFn, IntoAnyView, IntoChildrenFn, LazyChildren, View,
    };
    #[cfg(feature = "macros")]
    pub use nativeview_view_macros::{component, view, FlatState, ReactiveStore};
}
