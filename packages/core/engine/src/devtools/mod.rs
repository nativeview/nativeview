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
mod component_page;
mod diagnostics;
mod origin;
mod overrides;
mod plugin;
mod source;
mod types;

pub use a11y::{
    MIN_TARGET_EXTENT_PT, effective_semantic_role, is_inline_prose_link, is_interactive_target,
    small_target_message_for,
};
pub use agent::{DevToolsAgent, DevToolsContext, DevToolsEffects, DevToolsStore, ReadOnlyStore};
pub use app_query::{answer_app_query, ask_component_page, ask_origins, ask_reactivity_graph};
pub use codec::{DEVTOOLS_WIRE_MAGIC, DEVTOOLS_WIRE_VERSION, DevToolsDecodeError};
pub use component_page::{
    ComponentAxisMeta, ComponentInfo, ComponentPageAxisInfo, ComponentPageRequest,
    ComponentPageStatus, ComponentPageSurroundings, ComponentPropInfo, ComponentQuery,
    ComponentRecipeInfo, ComponentUseSite,
};
pub use diagnostics::{
    A11yAuditSnapshot, A11yIssueWire, A11yNodeWire, A11ySeverity, ActiveAnimationInfo,
    FlushDurationUs, FlushTraceWire, ReactiveDepRefWire, ReactiveEffectWire, ReactiveGraphWire,
    ReactiveMemoWire, ReactiveSignalWire, ReactiveSubRefWire, StepMs, TimeControlState, TimelineMs,
    TimelineSnapshot,
};
pub use origin::{ComponentUse, FieldPlaces, NodeOrigin, SourcePlace, SourceValue};
pub use plugin::{
    DevToolsPlugin, DevToolsPluginMeta, PluginActionDesc, PluginInspectContext, PluginParamDesc,
    PluginSurfaceFrame, PluginUiEvent, PluginUiEventKind, PluginValue,
    register_global_devtools_plugin, unregister_global_devtools_plugin,
};
pub use source::{
    ComponentCatalogEntry, ComponentCatalogProp, SourceAnswer, SourceChange, SourceEdit,
    SourcePlacement, SourceQuestion, SourceRequest,
};
pub use types::{
    BoxEdgesWire, DevToolsRequest, DevToolsResponse, HitTestResult, NodeDetailInfo, PSEUDO_ACTIVE,
    PSEUDO_DISABLED, PSEUDO_FOCUS, PSEUDO_FOCUS_VISIBLE, PSEUDO_HOVER, TreeNodeInfo, TreeSnapshot,
    WarningEntry, WireFieldSnapshot, WireTableSnapshot, WireValue,
};

/// Zero-cost `#[repr(transparent)]` post-scene DevTools overlay bitmask (`#[serde(transparent)]`).
#[repr(transparent)]
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct OverlayFlags(pub u8);

impl OverlayFlags {
    /// Empty overlay mask (`0`).
    pub const EMPTY: Self = Self(0);

    /// Wraps raw `InspectorFlags` bits.
    #[inline(always)]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// Returns the raw `u8` bitmask.
    #[inline(always)]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

impl From<u8> for OverlayFlags {
    #[inline(always)]
    fn from(bits: u8) -> Self {
        Self(bits)
    }
}

impl core::fmt::LowerHex for OverlayFlags {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::LowerHex::fmt(&self.0, f)
    }
}

/// Optional per-node layout/stacking diagnostics provided by layout-backed hosts (`nativeview-layout`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NodeDiagnostics {
    /// Resolved box-model edges, if computed.
    pub box_edges: Option<BoxEdgesWire>,
    /// `LayoutWarningFlags` raw bitmask.
    pub warnings: u8,
    /// `StackingReasonFlags` raw bitmask.
    pub stacking_reasons: u8,
    /// Effective stacking `z-index`, if applicable.
    pub z_index: Option<nativeview_abi::ZIndex>,
}

/// Optional per-node recomposition/paint heat counters provided by hosts with heat tracking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NodeHeatInfo {
    /// Cumulative dirty commits touching this node.
    pub dirty_commits: u32,
    /// Cumulative paint re-emissions.
    pub paint_reemits: u32,
    /// Cumulative layout-invalidating commits.
    pub layout_commits: u32,
}

/// Transport abstraction shared by docked in-process DevTools (Mode B) and remote WebSocket /
/// CLI DevTools (Mode A).
pub trait DevToolsTransport {
    /// Sends one [`DevToolsRequest`] and returns the corresponding [`DevToolsResponse`].
    fn send(&mut self, request: &DevToolsRequest) -> DevToolsResponse;
}

const MAX_TEXT_PREVIEW_CHARS: usize = 64;

pub(super) fn test_id_of(
    store: &nativeview_store::NodeStore,
    id: nativeview_abi::NodeId,
) -> Option<String> {
    let row = store.try_row::<nativeview_tables::tables::DebugId>(id)?;
    Some(row.test_id().to_owned()).filter(|s| !s.is_empty())
}

pub(super) fn primary_table_name(
    store: &nativeview_store::NodeStore,
    id: nativeview_abi::NodeId,
) -> String {
    if let Some(nr) = store.get(id) {
        let primary = nr.primary_slot();
        if !primary.is_none()
            && let Some(desc) = store.table_desc(primary)
        {
            return desc.name.to_owned();
        }
    }
    if store
        .try_row::<nativeview_tables::tables::TextContent>(id)
        .is_some()
    {
        return "nv.text".to_owned();
    }
    "container".to_owned()
}

pub(super) fn truncate_preview(text: &str) -> String {
    let trimmed = text.trim();
    let mut chars = trimmed.chars();
    let preview: String = chars.by_ref().take(MAX_TEXT_PREVIEW_CHARS).collect();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}
