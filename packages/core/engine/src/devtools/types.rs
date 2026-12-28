//! Protocol message and snapshot types for [`super`].

use nativeview_abi::ZIndex;
use nativeview_store::inspect::{FieldSnapshot, InspectValue, OverrideValue, TableSnapshot};
use nativeview_store::{GridLine, Length, NodeId, Rgba, WordValue};
use serde::{Deserialize, Serialize};

use super::component_page::{ComponentInfo, ComponentPageRequest, ComponentPageStatus};
use super::diagnostics::{A11yAuditSnapshot, ReactiveGraphWire, TimelineSnapshot};
use super::origin::{ComponentUse, SourcePlace};
use super::plugin::{DevToolsPluginMeta, PluginSurfaceFrame, PluginUiEvent, PluginValue};
use super::source::{SourceAnswer, SourceRequest};
use crate::LayoutRect;

/// Forced `:hover` pseudo-state bit.
pub const PSEUDO_HOVER: u8 = 1 << 0;
/// Forced `:active` pseudo-state bit.
pub const PSEUDO_ACTIVE: u8 = 1 << 1;
/// Forced `:focus` pseudo-state bit.
pub const PSEUDO_FOCUS: u8 = 1 << 2;
/// Forced `:focus-visible` pseudo-state bit.
pub const PSEUDO_FOCUS_VISIBLE: u8 = 1 << 3;
/// Forced `:disabled` pseudo-state bit.
pub const PSEUDO_DISABLED: u8 = 1 << 4;

/// Wire-portable value mirroring [`InspectValue`] / [`OverrideValue`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WireValue {
    /// Optional field unset (`None`).
    None,
    /// Boolean flag.
    Bool(bool),
    /// Unsigned 32-bit integer.
    U32(u32),
    /// Signed 32-bit integer.
    I32(i32),
    /// 32-bit IEEE float.
    F32(f32),
    /// Unsigned 64-bit integer.
    U64(u64),
    /// Signed 64-bit integer.
    I64(i64),
    /// 64-bit IEEE float.
    F64(f64),
    /// Packed `RGBA8888` color word.
    Color(u32),
    /// Packed `Length` word.
    Length(u32),
    /// Packed `GridLine` word.
    GridLine(u32),
    /// Enum discriminant with optional variant & set name.
    Enum {
        /// Raw discriminant.
        raw: u32,
        /// Variant name, if known.
        variant: Option<String>,
        /// Enum type name, if known.
        set_name: Option<String>,
    },
    /// Bitflag mask with active flag names.
    Flags {
        /// Raw bitmask.
        raw: u32,
        /// Flag set type name, if known.
        set_name: Option<String>,
        /// Active flag names.
        active: Vec<String>,
    },
    /// UTF-8 string.
    Str(String),
    /// Raw `NodeId`.
    Node(u32),
    /// Raw `ResourceId`.
    Resource(u32),
}

impl From<&InspectValue> for WireValue {
    fn from(v: &InspectValue) -> Self {
        match v {
            InspectValue::None => Self::None,
            InspectValue::Bool(b) => Self::Bool(*b),
            InspectValue::U32(x) => Self::U32(*x),
            InspectValue::I32(x) => Self::I32(*x),
            InspectValue::F32(x) => Self::F32(*x),
            InspectValue::U64(x) => Self::U64(*x),
            InspectValue::I64(x) => Self::I64(*x),
            InspectValue::F64(x) => Self::F64(*x),
            InspectValue::Color(c) => Self::Color(c.to_bits()),
            InspectValue::Length(l) => Self::Length(l.to_word()),
            InspectValue::GridLine(g) => Self::GridLine(g.to_word()),
            InspectValue::Enum {
                raw,
                variant,
                set_name,
            } => Self::Enum {
                raw: *raw,
                variant: variant.map(str::to_owned),
                set_name: set_name.map(str::to_owned),
            },
            InspectValue::Flags {
                raw,
                set_name,
                active,
            } => Self::Flags {
                raw: *raw,
                set_name: set_name.map(str::to_owned),
                active: active.iter().map(|&s| s.to_owned()).collect(),
            },
            InspectValue::Str(s) => Self::Str(s.clone()),
            InspectValue::Node(id) => Self::Node(id.raw()),
            InspectValue::Resource(rid) => Self::Resource(rid.0),
        }
    }
}

impl WireValue {
    /// Converts this wire value into a [`nativeview_store::inspect::OverrideValue`].
    pub fn to_override_value(&self) -> Option<OverrideValue> {
        Some(match self {
            Self::None => OverrideValue::None,
            Self::Bool(b) => OverrideValue::Bool(*b),
            Self::U32(v) => OverrideValue::U32(*v),
            Self::I32(v) => OverrideValue::I32(*v),
            Self::F32(v) => OverrideValue::F32(*v),
            Self::U64(v) => OverrideValue::U64(*v),
            Self::I64(v) => OverrideValue::I64(*v),
            Self::F64(v) => OverrideValue::F64(*v),
            Self::Color(bits) => OverrideValue::Color(Rgba::from_bits(*bits)),
            Self::Length(bits) => OverrideValue::Length(Length::from_word(*bits)),
            Self::GridLine(bits) => OverrideValue::GridLine(GridLine::from_word(*bits)),
            Self::Enum { raw, variant, .. } => match variant {
                Some(name) => OverrideValue::EnumName(name.clone()),
                None => OverrideValue::EnumRaw(*raw),
            },
            Self::Flags { raw, .. } => OverrideValue::FlagsRaw(*raw),
            Self::Str(s) => OverrideValue::Str(s.clone()),
            Self::Node(raw) => OverrideValue::Node(NodeId::from_raw_or_null(*raw)),
            Self::Resource(_) => return None,
        })
    }

    /// Formats a concise human-readable display string.
    pub fn display_compact(&self) -> String {
        match self {
            Self::None => "none".to_owned(),
            Self::Bool(b) => b.to_string(),
            Self::U32(v) => v.to_string(),
            Self::I32(v) => v.to_string(),
            Self::F32(v) => {
                if v.is_finite() && (v - v.round()).abs() < 1e-4 {
                    format!("{}", v.round() as i64)
                } else {
                    let s = format!("{v:.3}");
                    s.trim_end_matches('0').trim_end_matches('.').to_owned()
                }
            }
            Self::U64(v) => v.to_string(),
            Self::I64(v) => v.to_string(),
            Self::F64(v) => format!("{v}"),
            Self::Color(bits) => {
                let c = Rgba::from_bits(*bits);
                if c.a() == 255 {
                    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
                } else {
                    format!("#{:02x}{:02x}{:02x}{:02x}", c.r(), c.g(), c.b(), c.a())
                }
            }
            Self::Length(bits) => {
                nativeview_store::inspect::format_length(Length::from_word(*bits))
            }
            Self::GridLine(bits) => match GridLine::from_word(*bits) {
                GridLine::Auto => "auto".to_owned(),
                GridLine::Line(n) => n.to_string(),
                GridLine::Span(n) => format!("span {n}"),
            },
            Self::Enum { raw, variant, .. } => match variant {
                Some(v) => v.clone(),
                None => raw.to_string(),
            },
            Self::Flags { raw, active, .. } => {
                if active.is_empty() {
                    if *raw == 0 {
                        "0".to_owned()
                    } else {
                        format!("0x{raw:x}")
                    }
                } else {
                    active.join("|")
                }
            }
            Self::Str(s) => format!("{s:?}"),
            Self::Node(raw) => {
                if *raw == 0 {
                    "null".to_owned()
                } else {
                    format!("#{raw}")
                }
            }
            Self::Resource(raw) => {
                if *raw == 0 {
                    "res:none".to_owned()
                } else {
                    format!("res:{raw}")
                }
            }
        }
    }
}

/// Wire snapshot of a single table field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireFieldSnapshot {
    /// Rust/ABI field name.
    pub name: String,
    /// Raw [`nativeview_abi::table::FieldKind`] discriminant.
    pub kind: u8,
    /// True if optional.
    pub optional: bool,
    /// Effect mask.
    pub effects: u8,
    /// True if value equals table default.
    pub is_default: bool,
    /// True if explicit bit set on inherited table.
    pub is_explicit: bool,
    /// Decoded value.
    pub value: WireValue,
    /// True if `variants` represent bitflags rather than a closed enum.
    pub is_flags: bool,
    /// Available `(name, value)` pairs for enum/flag pickers in DevTools UI.
    pub variants: Vec<(String, u32)>,
    /// Places that set the field. The first set the value shown ([`super::FieldPlaces::places`]).
    pub places: Vec<SourcePlace>,
}

impl From<&FieldSnapshot> for WireFieldSnapshot {
    fn from(f: &FieldSnapshot) -> Self {
        let (is_flags, variants) = match f.value_set {
            Some(vs) => (
                vs.flags,
                vs.values
                    .iter()
                    .map(|&(name, val)| (name.to_owned(), val))
                    .collect(),
            ),
            None => (false, Vec::new()),
        };
        Self {
            name: f.name.to_owned(),
            kind: f.kind as u8,
            optional: f.optional,
            effects: f.effects,
            is_default: f.is_default,
            is_explicit: f.is_explicit,
            value: WireValue::from(&f.value),
            is_flags,
            variants,
            places: Vec::new(),
        }
    }
}

/// Wire snapshot of one attached table on a node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireTableSnapshot {
    /// Stable 64-bit `TableKey`.
    pub key: u64,
    /// Canonical table name (e.g. `"nv.layout"`).
    pub name: String,
    /// True if inherited table.
    pub inherited: bool,
    /// Active listener event names.
    pub events: Vec<String>,
    /// Decoded fields.
    pub fields: Vec<WireFieldSnapshot>,
}

impl From<&TableSnapshot> for WireTableSnapshot {
    fn from(t: &TableSnapshot) -> Self {
        Self {
            key: t.key.0,
            name: t.name.to_owned(),
            inherited: t.inherited,
            events: t.events.iter().map(|&e| e.to_owned()).collect(),
            fields: t.fields.iter().map(WireFieldSnapshot::from).collect(),
        }
    }
}

/// Resolved CSS box-model edges in logical points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoxEdgesWire {
    /// `[top, right, bottom, left]` margins.
    pub margin: [f32; 4],
    /// `[top, right, bottom, left]` borders.
    pub border: [f32; 4],
    /// `[top, right, bottom, left]` paddings.
    pub padding: [f32; 4],
    /// Inner content width.
    pub content_w: f32,
    /// Inner content height.
    pub content_h: f32,
}

pub use super::OverlayFlags;

/// Summary row for one node in a [`TreeSnapshot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeNodeInfo {
    /// Generational [`NodeId`].
    pub node_id: NodeId,
    /// Parent [`NodeId`] ([`NodeId::NULL`] for root).
    pub parent_id: NodeId,
    /// Depth from requested root (`0` for root).
    pub depth: u16,
    /// Direct child count in `NodeStore`.
    pub child_count: u32,
    /// Primary realizing table name (e.g. `"nv.text"`, `"nv.button"`, or `"container"`).
    pub primary_table: String,
    /// Immediate owning `#[component]` name, if tracked.
    pub component: Option<String>,
    /// `test_id` string if attached.
    pub test_id: Option<String>,
    /// Short truncated preview of `TextContent::text`, if present.
    pub text_preview: Option<String>,
    /// Element origin place.
    pub place: Option<SourcePlace>,
    /// Call-site place when this node starts a component boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component_used: Option<SourcePlace>,
    /// Laid-out border box in logical coordinates.
    pub rect: Option<LayoutRect>,
    /// `LayoutWarningFlags` raw bitmask.
    pub warnings: u8,
    /// Cumulative dirty commits from `InspectorHeatTracker`.
    pub dirty_commits: u32,
    /// True if this node has active ephemeral DevTools overrides.
    pub has_overrides: bool,
}

/// Live element/component tree snapshot returned by [`DevToolsRequest::GetTree`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeSnapshot {
    /// Logical viewport width.
    pub viewport_w: f32,
    /// Logical viewport height.
    pub viewport_h: f32,
    /// HiDPI display scale factor.
    pub scale_factor: f32,
    /// Total live nodes in `NodeStore`.
    pub total_live_nodes: u32,
    /// Active `InspectorFlags` bitmask.
    pub overlay_flags: OverlayFlags,
    /// Currently selected/pinned `NodeId`, if any.
    pub selected_node: Option<u32>,
    /// Currently hovered `NodeId`, if any.
    pub hovered_node: Option<u32>,
    /// Flat pre-order list of tree nodes.
    pub nodes: Vec<TreeNodeInfo>,
}

/// Detailed inspection payload returned by [`DevToolsRequest::GetNodeDetail`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeDetailInfo {
    /// Generational [`NodeId`].
    pub node_id: NodeId,
    /// Parent [`NodeId`] ([`NodeId::NULL`] for root).
    pub parent_id: NodeId,
    /// Direct child raw `NodeId`s.
    pub children: Vec<u32>,
    /// Primary realizing table name.
    pub primary_table: String,
    /// `test_id`, if set.
    pub test_id: Option<String>,
    /// Components around the node, outermost first.
    pub components: Vec<ComponentUse>,
    /// Element origin place.
    pub place: Option<SourcePlace>,
    /// Laid-out border box in logical coordinates.
    pub rect: Option<LayoutRect>,
    /// Resolved box-model edges, if available.
    pub box_edges: Option<BoxEdgesWire>,
    /// `LayoutWarningFlags` bitmask.
    pub warnings: u8,
    /// `StackingReasonFlags` bitmask.
    pub stacking_reasons: u8,
    /// Explicit stacking `z-index`, if set.
    pub z_index: Option<ZIndex>,
    /// Cumulative dirty commits.
    pub dirty_commits: u32,
    /// Cumulative paint re-emissions.
    pub paint_reemits: u32,
    /// Cumulative layout-invalidating commits.
    pub layout_commits: u32,
    /// Active forced pseudo-state bitmask (`PSEUDO_*`).
    pub forced_pseudo: u8,
    /// `(table_key, field_name)` pairs currently overridden in session.
    pub overridden_fields: Vec<(u64, String)>,
    /// All decoded attached tables.
    pub tables: Vec<WireTableSnapshot>,
}

/// Hit-test result returned by [`DevToolsRequest::HitTest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitTestResult {
    /// Deepest hit `NodeId`, if any.
    pub hit_node: Option<u32>,
    /// Ancestor chain from root to `hit_node`.
    pub ancestors: Vec<u32>,
    /// Components around `hit_node`, outermost first.
    pub components: Vec<ComponentUse>,
    /// The element that created `hit_node`.
    pub place: Option<SourcePlace>,
    /// Laid-out border box of `hit_node`.
    pub rect: Option<LayoutRect>,
}

/// Single diagnostic layout warning entry returned by [`DevToolsRequest::GetWarnings`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WarningEntry {
    /// Generational [`NodeId`].
    pub node_id: NodeId,
    /// Primary realizing table name.
    pub primary_table: String,
    /// Owning component name, if tracked.
    pub component: Option<String>,
    /// `test_id`, if set.
    pub test_id: Option<String>,
    /// The element that created the node.
    pub place: Option<SourcePlace>,
    /// `LayoutWarningFlags` bitmask.
    pub warnings: u8,
    /// Laid-out border box, if present.
    pub rect: Option<LayoutRect>,
}

/// Request sent from a DevTools client (`nv debug` CLI, docked panel, or detached UI) to a live host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DevToolsRequest {
    /// Queries the live element/component tree starting at `root` (or `NodeId::ROOT` when `None`).
    GetTree {
        /// Subtree root `NodeId` (`None` = `NodeId::ROOT`).
        root: Option<u32>,
        /// Maximum traversal depth (`0` = unlimited up to engine cap).
        max_depth: u16,
    },
    /// Queries full details and decoded tables for one `NodeId`.
    GetNodeDetail {
        /// Target raw `NodeId`.
        node_id: u32,
        /// When `true`, include fields equal to compile-time defaults.
        include_defaults: bool,
    },
    /// Hit-tests at logical viewport coordinates `(x, y)`.
    HitTest {
        /// Logical X coordinate.
        x: f32,
        /// Logical Y coordinate.
        y: f32,
        /// When `true`, also select/pin the hit node in the host's visual overlay.
        select: bool,
    },
    /// Collects all live nodes currently reporting non-empty `LayoutWarningFlags`.
    GetWarnings,
    /// Updates the host's post-scene visual overlay flags and/or highlighted nodes.
    SetOverlay {
        /// Optional new `InspectorFlags` bitmask.
        flags: Option<u8>,
        /// Optional update to selected node (`Some(None)` clears, `Some(Some(id))` pins).
        selected: Option<Option<u32>>,
        /// Optional update to hovered node.
        hovered: Option<Option<u32>>,
    },
    /// Applies an ephemeral field override to `node_id`'s `table.field`.
    SetFieldOverride {
        /// Target raw `NodeId`.
        node_id: u32,
        /// Canonical table name (e.g. `"nv.visual"`, `"nv.layout"`).
        table: String,
        /// Field name on `table`.
        field: String,
        /// Typed value when provided by structured UI; ignored if `raw_text` is `Some`.
        value: WireValue,
        /// Optional text input parsed on the host via `OverrideValue::parse_for_field`.
        raw_text: Option<String>,
    },
    /// Resets ephemeral overrides for one node (`Some(id)`) or all nodes (`None`).
    ResetOverrides {
        /// Target raw `NodeId` (`None` = reset all).
        node_id: Option<u32>,
    },
    /// Forces pseudo-state bits (`PSEUDO_*`) on `node_id` (`0` clears forced states).
    SetForcedPseudo {
        /// Target raw `NodeId`.
        node_id: u32,
        /// `PSEUDO_*` bitmask.
        pseudo_mask: u8,
    },
    /// Queries the live `Signal -> Memo -> Effect -> Node` causality graph and recent flushes.
    GetReactivityGraph,
    /// Queries the live semantic Accessibility tree and automated WCAG audit findings.
    GetA11yAudit,
    /// Queries active animations, time-control state, and reactive recomposition timeline.
    GetTimeline,
    /// Updates animation/frame playback (`paused`, `time_scale`, and optional `step_ms` scrub).
    SetTimeControl {
        /// Optional pause/resume state update.
        paused: Option<bool>,
        /// Optional playback speed multiplier (`0.05..=8.0`).
        time_scale: Option<f32>,
        /// Optional single-frame scrub delta in milliseconds (`> 0.0`).
        step_ms: Option<f32>,
    },
    /// Lists metadata for all runtime-registered DevTools plugins.
    ListPlugins,
    /// Queries a plugin's structured headless snapshot (for `nv debug plugin` and `nv mcp`).
    GetPluginSnapshot {
        /// Target plugin identifier.
        plugin_id: String,
    },
    /// Invokes a named action on a registered DevTools plugin.
    InvokePluginAction {
        /// Target plugin identifier.
        plugin_id: String,
        /// Action name declared in [`DevToolsPluginMeta::actions`].
        action: String,
        /// Named arguments.
        args: Vec<(String, PluginValue)>,
    },
    /// Mounts (or resets) a plugin's NativeView UI surface and returns Frame 0 `NV02` bytes.
    MountPluginUi {
        /// Target plugin identifier.
        plugin_id: String,
        /// Active DevTools dark-mode flag.
        dark_mode: bool,
    },
    /// Polls a plugin's NativeView UI surface for incremental `NV02` updates.
    PollPluginUi {
        /// Target plugin identifier.
        plugin_id: String,
        /// Active DevTools dark-mode flag.
        dark_mode: bool,
        /// Currently selected node in `Elements`, if any.
        selected_node: Option<u32>,
    },
    /// Dispatches a user interaction event into a plugin's isolated NativeView surface.
    DispatchPluginUiEvent {
        /// Target plugin identifier.
        plugin_id: String,
        /// Event targeted at a remote plugin `NodeId`.
        event: PluginUiEvent,
        /// Active DevTools dark-mode flag.
        dark_mode: bool,
    },
    /// Renders a plugin's optional node-attached NativeView section for `node_id`.
    RenderPluginNodeSection {
        /// Target plugin identifier.
        plugin_id: String,
        /// Inspected node raw `NodeId`.
        node_id: u32,
        /// Active DevTools dark-mode flag.
        dark_mode: bool,
    },
    /// Changes the source of the app. `nv dev` answers it.
    Source(SourceRequest),
    /// Opens, updates surroundings of, queries, or closes the in-app Component Page overlay.
    SetComponentPage(ComponentPageRequest),
}

/// Response returned by a live host for a [`DevToolsRequest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DevToolsResponse {
    /// Element/component tree snapshot.
    Tree(TreeSnapshot),
    /// Detailed node & table inspection payload.
    NodeDetail(NodeDetailInfo),
    /// Hit-test lookup result.
    HitTest(HitTestResult),
    /// Layout warnings list.
    Warnings(Vec<WarningEntry>),
    /// Live reactivity causality graph and flush trace.
    ReactivityGraph(ReactiveGraphWire),
    /// Live semantic Accessibility tree and WCAG audit findings.
    A11yAudit(A11yAuditSnapshot),
    /// Combined animation and reactive recomposition timeline snapshot.
    Timeline(TimelineSnapshot),
    /// Metadata for all registered runtime DevTools plugins.
    PluginList(Vec<DevToolsPluginMeta>),
    /// Structured headless data returned by `GetPluginSnapshot` or `InvokePluginAction`.
    PluginData {
        /// Plugin identifier that produced the payload.
        plugin_id: String,
        /// Structured payload value.
        value: PluginValue,
    },
    /// `NV02` NativeView UI surface frame returned by a plugin UI request.
    PluginFrame(PluginSurfaceFrame),
    /// What came of a [`DevToolsRequest::Source`].
    Source(SourceAnswer),
    /// Live status of the in-app Component Page overlay.
    ComponentPage(ComponentPageStatus),
    /// Structured component metadata returned by `SourceRequest::Component` / `nv_get_component`.
    Component(ComponentInfo),
    /// Mutation acknowledgement.
    Ack {
        /// Whether the command succeeded / changed state.
        ok: bool,
        /// Human-readable status summary.
        message: String,
    },
    /// Structured error response (`404`, `400`, `501`).
    Error {
        /// Numeric status code (`404` = not found, `400` = invalid input, `501` = unsupported).
        code: u16,
        /// Human-readable error message.
        message: String,
    },
}
