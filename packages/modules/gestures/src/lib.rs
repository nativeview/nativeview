//! Composable touch, pen, mouse, and trackpad gestures for [Native View Engine](https://docs.rs/nativeview).
//!
//! Attach callback-bearing `view::Gesture`s to `view!` nodes via `view::NodeGestureExt`
//! (`view` feature), or compile [`NodeGestures`] specs directly into the sparse `nv.gesture`
//! table ([`GestureTable`]). [`GestureEngineState`] evaluates tap, long-press, pan, swipe, pinch,
//! rotate, manual, and custom recognizers with arena disambiguation, cross-node [`GestureHandle`]
//! relations, and zero steady-state allocations.
//!
//! ```
//! use nativeview_gestures::{GestureSpec, NodeGestures, PanConfig, TapConfig};
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! fn main() -> Result<(), nativeview_gestures::GraphError> {
//!     let row_gestures = NodeGestures::new()
//!         .gesture(GestureSpec::exclusive([
//!             GestureSpec::tap(TapConfig::new().count(2)),
//!             GestureSpec::tap(TapConfig::new()),
//!         ]))
//!         .simultaneous_gesture(PanConfig::horizontal())
//!         .compile()?;
//!
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let row = tx.create();
//!     tx.set_children(NodeId::ROOT, &[row]);
//!     row_gestures.write(&mut tx, row);
//!     tx.commit_into(&mut ChangeSet::default());
//!     Ok(())
//! }
//! ```
//!
//! Runs inside host scenes on Skia desktop (`install_gestures` / `layout` feature), Web
//! (`nativeview-gestures-web`), and Flutter (`libnv_runtime`), with automatic surface-level
//! recognition fallback on hosts without a host gesture engine. See `docs/` for full guides.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

mod angular;
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
mod compose;
mod config;
mod custom;
#[cfg(feature = "devtools")]
#[cfg_attr(docsrs, doc(cfg(feature = "devtools")))]
pub mod devtools;
pub mod direct;
mod engine;
mod events;
mod graph;
mod handle;
mod recognizer;
#[cfg(feature = "layout")]
mod runtime;
pub mod runtime_service;
mod table;
#[cfg(feature = "view")]
#[cfg_attr(docsrs, doc(cfg(feature = "view")))]
pub mod view;

pub use direct::DirectGesturesEngine;
pub use runtime_service::{
    gestures_runtime_service, register_gestures_direct_service, unregister_gestures_direct_service,
    wire_to_direct_gestures_service, GesturesRuntimeServiceHandle, GesturesRuntimeServiceOps,
};

pub use angular::{
    AngularBounds, AngularDetentIndex, AngularDetents, AngularDrag, AngularDragConfig,
    AngularDragPhase, AngularDragSample, AngularPivot, DEFAULT_ANGULAR_MIN_RADIUS,
    DEFAULT_ANGULAR_RUBBER_BAND_RANGE_RAD, DEFAULT_ANGULAR_STOP_VELOCITY_RAD_S,
    DEFAULT_MAX_ANGULAR_VELOCITY_RAD_S, nearest_equivalent_angle, signed_turns, wrap_angle_0_tau,
    wrap_angle_delta,
};
pub use compose::{Composition, GestureSpec, GraphError, NodeGestures, RelationKind, TreePriority};
pub use config::{
    ButtonMask, CustomConfig, LongPressConfig, ManualConfig, OffsetRange, PARAM_WORDS, PanConfig,
    PinchConfig, PointerFilter, PointerKinds, RotateConfig, SwipeConfig, SwipeDirection, TapConfig,
};
pub use custom::{
    CUSTOM_INSTANCES_PER_KIND, CustomGesturePayload, EdgeSwipeRecognizer, GestureAction,
    GestureRecognizer, MAX_CUSTOM_KINDS, RecognizerCx, RecognizerFactory, RecognizerRegistry,
    RegistryError, ScreenEdge, TwoFingerTapRecognizer,
};
#[cfg(feature = "devtools")]
pub use devtools::{
    DEFAULT_GESTURE_LOG_CAPACITY, GestureDevToolsRecorder, GestureLogState, GestureNodeSnapshot,
    GesturePointerId, GestureTransitionEntry, gestures_devtools_plugin, inspect_gesture_node,
    inspect_gesture_nodes,
};
pub use engine::{
    CommandAction, GestureCommand, GestureCommandQueue, GestureEngineState, GestureHost,
    GestureStateManager, HostEngineMark, MAX_ATTACHED_NODES, MAX_INSTANCES, MAX_PENDING_COMMANDS,
    Notice, Said, host_engine_installed,
};
pub use events::{
    CustomEvent, GestureCommon, GestureEvent, GestureTarget, LongPressEvent, PanEvent, PinchEvent,
    RotateEvent, StateChangeEvent, SwipeEvent, TapEvent, TouchPoint, TouchSnapshot,
};
pub use graph::{
    GRAPH_MAGIC, GestureGraphRes, GestureGraphView, GestureGroupIndex, GroupDesc, LeafDesc,
    MAX_GRAPH_GROUPS, MAX_GRAPH_LEAVES, MAX_GRAPH_RELATIONS, NO_PARENT, RelationDesc,
};
pub use handle::{GestureHandle, RecognizerKindId};
pub use nativeview_engine::ext::gesture::GestureState;
pub use recognizer::Recognizer;
#[cfg(feature = "layout")]
pub use runtime::{RuntimeGestureEngine, install_gestures};
pub use table::{GestureNodeFlags, GestureTable, GestureTableValue, derived_touch_action};
#[cfg(feature = "view")]
pub use view::{
    AngularDragHandle, AngularDragModifier, Gesture, GestureEventType, GestureModifier,
    IntoGesture, ManualTouchAction, NodeAngularDragExt, NodeGestureExt,
};

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/composition-and-custom.mdx")]
    mod composition_and_custom {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
