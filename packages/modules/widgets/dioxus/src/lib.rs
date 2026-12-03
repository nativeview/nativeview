//! Lean Dioxus 0.7 integration leaf for `packages/modules/widgets`.
//!
//! Exposes:
//! - [`producer`]: [`DioxusWidgetProducer`], [`DioxusWidgetBatchSession`], [`WidgetEntryState`],
//!   and [`use_widget_entry`] / [`try_use_widget_entry`].
//! - [`frame`]: heap-pinned, `Send + Sync` [`OwnedWidgetFrame`] snapshots of `NveSceneView`.
//! - [`worker`] (non-wasm): optional zero-Tokio single-thread [`WidgetLocalWorker`] with LRU
//!   session cache and configurable idle TTL eviction.
//! - [`ui`]: [`widget_style()`] / [`WidgetStyleBuilder`] / [`widget_style_attr`],
//!   [`widget_action_attr`], [`WidgetDomainDispatcher`], and `PressAction` / `ToggleAction`
//!   adapters (with optional `app-rpc` feature wiring `DioxusQueryBridge`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod frame;
pub mod producer;
pub mod ui;
#[cfg(not(target_arch = "wasm32"))]
pub mod worker;

pub use frame::OwnedWidgetFrame;
pub use producer::{
    try_use_widget_entry, use_widget_entry, DioxusWidgetBatchSession, DioxusWidgetProducer,
    DioxusWidgetProducerBuilder, WidgetEntryState,
};
#[cfg(feature = "app-rpc")]
pub use ui::{
    rpc_press_action_app, rpc_press_action_app_optimistic, rpc_toggle_action_app,
    rpc_toggle_action_app_optimistic,
};
pub use ui::{
    press_action, press_action_for_domain, press_action_with, provide_widget_domain,
    provide_widget_domain_dispatcher, rpc_press_action, rpc_press_action_with, rpc_toggle_action,
    rpc_toggle_action_with, toggle_action, toggle_action_for_domain, toggle_action_with,
    widget_action_attr, widget_style, widget_style_attr, WidgetDomainDispatcher,
    WidgetPressActionExt, WidgetStyleBuilder, WidgetToggleActionExt,
};
#[cfg(not(target_arch = "wasm32"))]
pub use worker::{WidgetLocalWorker, WidgetWorkerConfig, WidgetWorkerStats};
