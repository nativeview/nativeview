//! Opt-in binary DevTools protocol (`devtools` feature).
//!
//! Defines the host-agnostic [`DevToolsRequest`] / [`DevToolsResponse`] contract and compact
//! `NV_DEVTOOLS` binary framing (`nativeview_codec`, zero runtime `serde_json`) shared by:
//! - In-process docked DevTools panels (Mode B, default)
//! - Detached DevTools windows / browser tabs over `nv dev` WebSocket (Mode A)
//! - `nv debug` CLI & future `nv mcp` agents

mod a11y;
mod agent;
mod app_query;
mod codec;
mod diagnostics;
mod origin;
mod overrides;
mod plugin;
mod source;
mod types;

pub use agent::{
    DevToolsAgent, DevToolsContext, DevToolsEffects, DevToolsStore, NodeDiagnostics, NodeHeatInfo,
    ReadOnlyStore,
};
pub use app_query::{answer_app_query, ask_origins, ask_reactivity_graph};
pub use codec::{DevToolsDecodeError, DEVTOOLS_WIRE_MAGIC, DEVTOOLS_WIRE_VERSION};
pub use diagnostics::{
    A11yAuditSnapshot, A11yIssueWire, A11yNodeWire, A11ySeverity, ActiveAnimationInfo,
    FlushTraceWire, ReactiveDepRefWire, ReactiveEffectWire, ReactiveGraphWire, ReactiveMemoWire,
    ReactiveSignalWire, ReactiveSubRefWire, TimeControlState, TimelineSnapshot,
};
pub use origin::{ComponentUse, FieldPlaces, NodeOrigin, SourcePlace, SourceValue};
pub use plugin::{
    register_global_devtools_plugin, unregister_global_devtools_plugin, DevToolsPlugin,
    DevToolsPluginMeta, PluginActionDesc, PluginInspectContext, PluginParamDesc,
    PluginSurfaceFrame, PluginUiEvent, PluginUiEventKind, PluginValue,
};
pub use source::{SourceAnswer, SourceChange, SourceEdit, SourceQuestion, SourceRequest};
pub use types::{
    BoxEdgesWire, DevToolsRequest, DevToolsResponse, HitTestResult, NodeDetailInfo,
    TreeNodeInfo, TreeSnapshot, WarningEntry, WireFieldSnapshot,
    WireTableSnapshot, WireValue, PSEUDO_ACTIVE, PSEUDO_DISABLED, PSEUDO_FOCUS,
    PSEUDO_FOCUS_VISIBLE, PSEUDO_HOVER,
};

/// Transport abstraction shared by docked in-process DevTools (Mode B) and remote WebSocket /
/// CLI DevTools (Mode A).
pub trait DevToolsTransport {
    /// Sends one [`DevToolsRequest`] and returns the corresponding [`DevToolsResponse`].
    fn send(&mut self, request: &DevToolsRequest) -> DevToolsResponse;
}
