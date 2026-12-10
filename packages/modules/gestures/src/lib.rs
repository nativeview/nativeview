//! Composable multi-touch and trackpad gestures for [Native View Engine](https://docs.rs/nativeview).
//!
//! A node's gestures are a tree of recognizers ([`TapConfig`], [`LongPressConfig`],
//! [`PanConfig`], [`SwipeConfig`], [`PinchConfig`], [`RotateConfig`], [`ManualConfig`] and
//! registered custom recognizers) composed with `Simultaneous`, `Exclusive`, `Race` and
//! `Sequenced` ([`GestureSpec`]), related to gestures on other nodes through [`GestureHandle`]s,
//! and compiled into the sparse `nv.gesture` table ([`GestureTable`]: two words on gesture nodes,
//! nothing elsewhere).
//!
//! [`GestureEngineState`] recognizes them with zero steady-state allocations: every recognizer
//! follows one state machine (`Undetermined → Began → Active → End`, or `Failed` / `Cancelled`),
//! competes with the recognizers of the other nodes under the same contacts (innermost first,
//! [`TreePriority`]), and arbitrates with the host's scrolling and long-press menus. Recognized
//! gestures leave as 64-byte `NV_TABLE_GESTURE` events ([`GestureEvent`]).
//!
//! ```
//! use nativeview_gestures::{GestureSpec, NodeGestures, PanConfig, TapConfig};
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! let row_swipe = NodeGestures::new()
//!     .gesture(GestureSpec::exclusive([
//!         GestureSpec::tap(TapConfig::new().count(2)),
//!         GestureSpec::tap(TapConfig::new()),
//!     ]))
//!     .simultaneous_gesture(PanConfig::horizontal())
//!     .compile()
//!     .unwrap();
//!
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let row = tx.create();
//! tx.set_children(NodeId::ROOT, &[row]);
//! row_swipe.write(&mut tx, row);
//! tx.commit_into(&mut ChangeSet::default());
//! ```
//!
//! With the `layout` feature, [`install_gestures`] puts a [`RuntimeGestureEngine`] on a
//! `LaidOutScene`. With the `view` feature, [`view::NodeGestureExt`] attaches callback-bearing
//! [`view::Gesture`]s to `nativeview-view` nodes.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod compose;
mod config;
mod custom;
mod engine;
mod events;
mod graph;
mod handle;
mod recognizer;
#[cfg(feature = "layout")]
mod runtime;
mod table;
#[cfg(feature = "view")]
#[cfg_attr(docsrs, doc(cfg(feature = "view")))]
pub mod view;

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
pub use engine::{
    CommandAction, GestureCommand, GestureCommandQueue, GestureEngineState, GestureHost,
    GestureStateManager, HostEngineMark, MAX_ATTACHED_NODES, MAX_INSTANCES, MAX_PENDING_COMMANDS,
    host_engine_installed,
};
pub use events::{
    CustomEvent, GestureCommon, GestureEvent, GestureTarget, LongPressEvent, PanEvent, PinchEvent,
    RotateEvent, StateChangeEvent, SwipeEvent, TapEvent, TouchPoint, TouchSnapshot,
};
pub use graph::{
    GRAPH_MAGIC, GestureGraphRes, GestureGraphView, GroupDesc, LeafDesc, MAX_GRAPH_GROUPS,
    MAX_GRAPH_LEAVES, MAX_GRAPH_RELATIONS, NO_PARENT, RelationDesc,
};
pub use handle::{GestureHandle, RecognizerKindId};
pub use nativeview_engine::ext::gesture::GestureState;
pub use recognizer::Recognizer;
#[cfg(feature = "layout")]
pub use runtime::{RuntimeGestureEngine, install_gestures};
pub use table::{GestureNodeFlags, GestureTable, GestureTableValue, derived_touch_action};
#[cfg(feature = "view")]
pub use view::{
    Gesture, GestureEventType, GestureModifier, IntoGesture, ManualTouchAction, NodeGestureExt,
};
