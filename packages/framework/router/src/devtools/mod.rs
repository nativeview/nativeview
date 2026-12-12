//! Opt-in Router DevTools telemetry and runtime `"nv.router"` plugin (`devtools` feature).

mod events;
mod handle;
mod inspect;
mod plugin;
mod ui;

pub use events::{
    RouterEventKind, RouterEventLog, RouterHistoryEvent, DEFAULT_EVENT_LOG_CAPACITY,
};
pub use handle::{IntoRouterHandle, ReactiveRouterHandle, RouterDevToolsHandle};
pub use inspect::{
    track_router_node, untrack_router_node, HistoryEntrySnapshot, ModalEntrySnapshot, RouteDetails,
    RouterNodeKind, RouterNodeMeta, RouterSnapshotData, TabInfoSnapshot,
};
pub(crate) use plugin::attach_global_devtools_plugin;
pub use plugin::{
    router_devtools_plugin, router_devtools_plugin_with_deeplink, RouterDevToolsPlugin,
    ROUTER_PLUGIN_ID,
};
pub use ui::{
    TEST_ID_BACK_BTN, TEST_ID_CLEAR_LOG_BTN, TEST_ID_FORWARD_BTN, TEST_ID_MODAL_DISMISS_BTN,
    TEST_ID_POP_MODAL_BTN,
};
