//! Lean `nativeview-view` integration leaf for `packages/modules/widgets`.
//!
//! Exposes:
//! - [`producer`]: [`ViewWidgetProducer`], [`ViewWidgetProducerBuilder`],
//!   [`ViewWidgetBatchSession`], [`WidgetEntryState`], and [`use_widget_entry`] /
//!   [`try_use_widget_entry`].
//! - [`frame`]: heap-pinned, `Send + Sync` [`OwnedWidgetFrame`] snapshots of `NvSceneView`.
//! - [`worker`] (non-wasm): optional zero-Tokio single-thread [`WidgetLocalWorker`] with LRU
//!   session cache and configurable idle TTL eviction.
//! - [`widget_style`]: [`widget_style()`] / [`WidgetStyleBuilder`] / [`widget_style_modifier`]
//!   writing `nv.widget.style` directly via `nativeview_view::Modifier` or `&mut Transaction`.
//! - [`action`]: [`WidgetActionCallExt`], [`WidgetActionModifier`], [`widget_action_effect`],
//!   [`WidgetDomainDispatcher`], and press/toggle/RPC action modifiers writing `nv.widget.action`
//!   directly onto `NodeStore`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod action;
pub mod producer;
pub mod style;

pub use action::{
    provide_widget_domain, provide_widget_domain_dispatcher, provide_widget_domain_flat,
    push_widget_toggle_event, widget_action_effect, widget_action_modifier, widget_press_action,
    widget_press_action_for_domain, widget_press_action_with, widget_rpc_press_action,
    widget_rpc_press_action_with, widget_rpc_toggle_action, widget_rpc_toggle_action_with,
    widget_toggle_action, widget_toggle_action_for_domain, widget_toggle_action_with,
    InlineWidgetAction, StaticWidgetAction, WidgetActionCallExt, WidgetActionModifier,
    WidgetDomainDispatcher, WriteWidgetAction, WIDGET_TOGGLE_EVENT,
};
pub use nativeview_widgets::frame::{self, OwnedWidgetFrame};
#[cfg(not(target_arch = "wasm32"))]
pub use nativeview_widgets::worker::{
    self, WidgetLocalWorker, WidgetWorkerConfig, WidgetWorkerStats,
};
pub use producer::{
    try_use_widget_entry, use_widget_entry, ViewWidgetBatchSession, ViewWidgetProducer,
    ViewWidgetProducerBuilder, WidgetEntryState,
};
pub use nativeview_widgets::{
    WidgetAnimCurve, WidgetContentTransition, WidgetPresenceTransition, MAX_WIDGET_ANIM_DURATION_MS,
};
pub use style::{widget_style, widget_style_modifier, WidgetStyleBuilder};
