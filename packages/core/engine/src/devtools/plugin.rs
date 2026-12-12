//! Runtime-extensible DevTools plugin contract & registry (`devtools` feature).
//!
//! Plugins can supply:
//! - Live NativeView UI (`view!` rendered in an isolated `ReactiveSurface` and streamed as `NV02`
//!   frames via [`PluginSurfaceFrame`] — zero second UI IR, works identically across docked Mode B,
//!   detached Mode A, Web DOM, and remote `nv pair` devices).
//! - Optional node-attached UI sections rendered inside the `Elements` inspector for selected nodes.
//! - Optional structured headless data ([`PluginValue`]) and typed actions for `nv debug` CLI and
//!   `nv mcp` AI agent tools.

use std::cell::RefCell;
use std::fmt;

use nativeview_abi::NodeId;
use nativeview_store::NodeStore;
use serde::{Deserialize, Serialize};

use super::agent::{DevToolsAgent, DevToolsContext};
use super::types::{DevToolsRequest, DevToolsResponse};
use crate::Viewport;

/// Wire-portable structured data value for headless plugin snapshots and typed action arguments
/// (zero runtime `serde_json` dependency).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PluginValue {
    /// Null / absent value.
    Null,
    /// Boolean flag.
    Bool(bool),
    /// Signed 64-bit integer.
    Int(i64),
    /// 64-bit floating-point number.
    Float(f64),
    /// UTF-8 string.
    Str(String),
    /// Ordered sequence of values.
    List(Vec<PluginValue>),
    /// Ordered key-value map.
    Map(Vec<(String, PluginValue)>),
}

impl PluginValue {
    /// Builds a string value.
    #[inline]
    pub fn str(s: impl Into<String>) -> Self {
        Self::Str(s.into())
    }

    /// Builds a map value from key-value pairs.
    #[inline]
    pub fn map(entries: impl IntoIterator<Item = (impl Into<String>, PluginValue)>) -> Self {
        Self::Map(
            entries
                .into_iter()
                .map(|(k, v)| (k.into(), v))
                .collect(),
        )
    }

    /// Builds a list value.
    #[inline]
    pub fn list(items: impl IntoIterator<Item = PluginValue>) -> Self {
        Self::List(items.into_iter().collect())
    }

    /// Borrows this value as a string slice if it is [`Self::Str`].
    #[inline]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Extracts a bool if this value is [`Self::Bool`].
    #[inline]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Extracts an integer if this value is [`Self::Int`].
    #[inline]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// Extracts a float if this value is [`Self::Float`] or [`Self::Int`].
    #[inline]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(n) => Some(*n),
            Self::Int(n) => Some(*n as f64),
            _ => None,
        }
    }

    /// Looks up a field in [`Self::Map`] by key.
    pub fn get(&self, key: &str) -> Option<&PluginValue> {
        match self {
            Self::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Parses a CLI `--arg k=v` string into a typed [`PluginValue`] (`true`/`false`/`null`/number/string).
    pub fn parse_loose(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed == "null" {
            return Self::Null;
        }
        if trimmed == "true" {
            return Self::Bool(true);
        }
        if trimmed == "false" {
            return Self::Bool(false);
        }
        if let Ok(i) = trimmed.parse::<i64>() {
            return Self::Int(i);
        }
        if let Ok(f) = trimmed.parse::<f64>()
            && f.is_finite()
        {
            return Self::Float(f);
        }
        Self::Str(raw.to_owned())
    }
}

/// Parameter descriptor for a plugin action (used by `nv debug` CLI help and `nv mcp` schemas).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginParamDesc {
    /// Parameter name (e.g. `"path"`, `"key"`).
    pub name: String,
    /// Parameter type hint (`"string"`, `"bool"`, `"int"`, `"float"`, `"any"`).
    pub kind: String,
    /// Whether callers must supply this parameter.
    pub required: bool,
    /// Concise human/agent-facing description.
    pub description: String,
}

/// Action descriptor exposed by a [`DevToolsPlugin`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginActionDesc {
    /// Machine-readable action name (e.g. `"navigate"`, `"invalidate"`, `"clear"`).
    pub name: String,
    /// Concise description of the action's effect.
    pub description: String,
    /// Ordered parameter specifications.
    pub params: Vec<PluginParamDesc>,
}

/// Discovery metadata for a registered runtime [`DevToolsPlugin`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevToolsPluginMeta {
    /// Stable unique plugin identifier (e.g. `"nv.router"`, `"nv.theme"`, `"app.cart"`).
    pub id: String,
    /// Short tab / menu label displayed in DevTools chrome.
    pub title: String,
    /// Logical grouping (e.g. `"core"`, `"network"`, `"state"`, `"rendering"`, `"app"`).
    pub category: String,
    /// Whether this plugin provides a NativeView `view!` tab surface over `NV02`.
    pub has_ui: bool,
    /// Whether this plugin provides a node-attached NativeView section inside `Elements`.
    pub has_node_inspector: bool,
    /// Headless actions callable via `InvokePluginAction`, `nv debug plugin`, and `nv mcp`.
    pub actions: Vec<PluginActionDesc>,
}

/// Encoded `NV02` `NodeStore` frame (full snapshot or incremental delta) emitted by a plugin's
/// isolated NativeView `ReactiveSurface`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSurfaceFrame {
    /// Owning plugin identifier.
    pub plugin_id: String,
    /// When `true`, the receiver resets its [`nativeview_store::wire::SubtreeMirror`] before
    /// applying `nv02_bytes` (e.g. initial mount or theme/root remount).
    pub reset: bool,
    /// Monotonic surface frame revision (`0` when no surface exists).
    pub revision: u64,
    /// Raw 4-byte-aligned `NV02` frame bytes (`empty` when nothing changed since last poll).
    pub nv02_bytes: Vec<u8>,
}

/// Input event kind forwarded from a DevTools client back to a plugin's isolated `ReactiveSurface`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PluginUiEventKind {
    /// Activation / click on the target node (`EventKind::Press`).
    Press,
    /// Primary/auxiliary pointer down at local coordinates.
    PointerDown {
        /// Surface-local logical X.
        x: f32,
        /// Surface-local logical Y.
        y: f32,
        /// Pointer button index (`0` = primary).
        button: u8,
    },
    /// Pointer release at local coordinates.
    PointerUp {
        /// Surface-local logical X.
        x: f32,
        /// Surface-local logical Y.
        y: f32,
        /// Pointer button index (`0` = primary).
        button: u8,
    },
    /// Pointer hover/drag movement.
    PointerMove {
        /// Surface-local logical X.
        x: f32,
        /// Surface-local logical Y.
        y: f32,
    },
    /// Text edit / value update on an editable plugin input node.
    TextInput {
        /// Current text string.
        text: String,
    },
    /// Keyboard key press on a focused plugin node.
    KeyDown {
        /// Logical key name (e.g. `"Enter"`, `"Escape"`, `"ArrowDown"`).
        key: String,
        /// Modifier bitmask (`Shift=1, Ctrl=2, Alt=4, Meta=8`).
        modifiers: u8,
    },
    /// Scroll wheel / gesture delta on a scrollable plugin container.
    Scroll {
        /// Horizontal delta in logical pixels.
        dx: f32,
        /// Vertical delta in logical pixels.
        dy: f32,
    },
}

/// Targeted UI event forwarded from a mirrored DevTools plugin view back to the plugin surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginUiEvent {
    /// Remote plugin [`NodeId`] raw value (resolved via `SubtreeMirror::local_to_remote`).
    pub node_id: u32,
    /// Concrete event payload.
    pub kind: PluginUiEventKind,
}

/// Read-only inspection context passed to [`DevToolsPlugin`] callbacks on every request.
pub struct PluginInspectContext<'a> {
    /// Live inspected application [`NodeStore`].
    pub store: &'a NodeStore,
    /// Inspected surface logical viewport.
    pub viewport: Viewport,
    /// Currently selected node in DevTools `Elements`, if any.
    pub selected_node: Option<NodeId>,
    /// Whether the requesting DevTools UI is currently in dark mode.
    pub dark_mode: bool,
}

/// Runtime-extensible DevTools plugin trait (`devtools` feature).
///
/// Modules and applications implement this directly for headless plugins or wrap a normal
/// NativeView `view!` closure via `nativeview_view::devtools::ViewDevToolsPlugin`.
pub trait DevToolsPlugin: 'static {
    /// Returns discovery metadata (`id`, `title`, capabilities, and action descriptors).
    fn meta(&self) -> DevToolsPluginMeta;

    /// Returns an optional structured snapshot for `nv debug plugin snapshot` and `nv mcp`.
    fn snapshot(&mut self, _ctx: &PluginInspectContext<'_>) -> PluginValue {
        PluginValue::Null
    }

    /// Executes a named headless action with typed arguments.
    fn invoke(
        &mut self,
        action: &str,
        _args: &[(String, PluginValue)],
        _ctx: &PluginInspectContext<'_>,
    ) -> Result<PluginValue, String> {
        Err(format!("unknown plugin action `{action}`"))
    }

    /// Mounts (or resets) this plugin's NativeView tab surface and returns Frame 0 `NV02` bytes.
    fn mount_ui(&mut self, _ctx: &PluginInspectContext<'_>) -> Option<PluginSurfaceFrame> {
        None
    }

    /// Polls this plugin's NativeView tab surface and returns an incremental `NV02` delta if dirty.
    fn poll_ui(&mut self, _ctx: &PluginInspectContext<'_>) -> Option<PluginSurfaceFrame> {
        None
    }

    /// Dispatches a user interaction event from the DevTools panel into the plugin's isolated
    /// NativeView surface and returns the resulting `NV02` delta.
    fn dispatch_ui_event(
        &mut self,
        _event: &PluginUiEvent,
        _ctx: &PluginInspectContext<'_>,
    ) -> Option<PluginSurfaceFrame> {
        None
    }

    /// Renders an optional NativeView inspector section attached to `node_id` in `Elements`.
    fn render_node_section(
        &mut self,
        _node_id: NodeId,
        _ctx: &PluginInspectContext<'_>,
    ) -> Option<PluginSurfaceFrame> {
        None
    }
}

type GlobalPluginFactory = Box<dyn Fn() -> Box<dyn DevToolsPlugin>>;

struct GlobalPluginEntry {
    id: String,
    generation: u64,
    factory: GlobalPluginFactory,
}

thread_local! {
    static GLOBAL_PLUGINS: RefCell<(u64, Vec<GlobalPluginEntry>)> = const { RefCell::new((0, Vec::new())) };
}

/// Registers (or replaces) a runtime DevTools plugin factory on the current UI thread.
///
/// Every live [`DevToolsAgent`] on this thread automatically picks up newly registered global
/// plugins on its next `ListPlugins` or plugin request—allowing modules (`router`, `query`,
/// `theme`, `storage`, etc.) and user apps to attach DevTools panels dynamically at runtime without
/// modifying host boilerplate.
pub fn register_global_devtools_plugin<F>(id: impl Into<String>, factory: F)
where
    F: Fn() -> Box<dyn DevToolsPlugin> + 'static,
{
    let id = id.into();
    GLOBAL_PLUGINS.with(|cell| {
        let mut guard = cell.borrow_mut();
        guard.0 = guard.0.wrapping_add(1);
        let epoch = guard.0;
        if let Some(existing) = guard.1.iter_mut().find(|e| e.id == id) {
            existing.generation = epoch;
            existing.factory = Box::new(factory);
        } else {
            guard.1.push(GlobalPluginEntry {
                id,
                generation: epoch,
                factory: Box::new(factory),
            });
        }
    });
}

/// Removes a previously registered global DevTools plugin factory on the current UI thread.
pub fn unregister_global_devtools_plugin(id: &str) -> bool {
    GLOBAL_PLUGINS.with(|cell| {
        let mut guard = cell.borrow_mut();
        let before = guard.1.len();
        guard.1.retain(|e| e.id != id);
        let removed = guard.1.len() != before;
        if removed {
            guard.0 = guard.0.wrapping_add(1);
        }
        removed
    })
}

/// Per-agent ordered registry of live [`DevToolsPlugin`] instances.
#[derive(Default)]
pub(crate) struct PluginRegistry {
    plugins: Vec<RegisteredPlugin>,
    synced_global_gen: u64,
}

struct RegisteredPlugin {
    id: String,
    from_global: bool,
    global_gen: u64,
    plugin: Box<dyn DevToolsPlugin>,
}

impl fmt::Debug for PluginRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids: Vec<&str> = self.plugins.iter().map(|p| p.id.as_str()).collect();
        f.debug_struct("PluginRegistry")
            .field("plugins", &ids)
            .finish()
    }
}

impl PluginRegistry {
    pub(crate) fn register(&mut self, plugin: Box<dyn DevToolsPlugin>) {
        let id = plugin.meta().id;
        if let Some(slot) = self.plugins.iter_mut().find(|p| p.id == id) {
            slot.from_global = false;
            slot.plugin = plugin;
        } else {
            self.plugins.push(RegisteredPlugin {
                id,
                from_global: false,
                global_gen: 0,
                plugin,
            });
        }
    }

    pub(crate) fn unregister(&mut self, id: &str) -> bool {
        let before = self.plugins.len();
        self.plugins.retain(|p| p.id != id);
        self.plugins.len() != before
    }

    pub(crate) fn sync_global(&mut self) {
        let current_gen = GLOBAL_PLUGINS.with(|cell| cell.borrow().0);
        if current_gen == self.synced_global_gen {
            return;
        }
        let to_install: Vec<(String, u64, Box<dyn DevToolsPlugin>)> = GLOBAL_PLUGINS.with(|cell| {
            let guard = cell.borrow();
            let mut out = Vec::new();
            for entry in &guard.1 {
                let needs_install = match self.plugins.iter().find(|p| p.id == entry.id) {
                    None => true,
                    Some(existing) if existing.from_global && existing.global_gen != entry.generation => true,
                    Some(_) => false,
                };
                if needs_install {
                    out.push((entry.id.clone(), entry.generation, (entry.factory)()));
                }
            }
            out
        });
        let live_global_ids: Vec<String> = GLOBAL_PLUGINS.with(|cell| {
            cell.borrow().1.iter().map(|e| e.id.clone()).collect()
        });
        self.plugins
            .retain(|p| !p.from_global || live_global_ids.iter().any(|id| id == &p.id));
        for (id, epoch, plugin) in to_install {
            if let Some(slot) = self.plugins.iter_mut().find(|p| p.id == id) {
                slot.from_global = true;
                slot.global_gen = epoch;
                slot.plugin = plugin;
            } else {
                self.plugins.push(RegisteredPlugin {
                    id,
                    from_global: true,
                    global_gen: epoch,
                    plugin,
                });
            }
        }
        self.synced_global_gen = current_gen;
    }

    pub(crate) fn list_meta(&mut self) -> Vec<DevToolsPluginMeta> {
        self.sync_global();
        self.plugins.iter().map(|p| p.plugin.meta()).collect()
    }

    pub(crate) fn get_mut(&mut self, id: &str) -> Option<&mut dyn DevToolsPlugin> {
        self.sync_global();
        self.plugins
            .iter_mut()
            .find(|p| p.id == id)
            .map(|p| p.plugin.as_mut())
    }
}

impl DevToolsAgent {
    /// Registers (or replaces by `meta().id`) a runtime [`DevToolsPlugin`] on this surface agent.
    pub fn register_plugin(&mut self, plugin: Box<dyn DevToolsPlugin>) {
        self.plugins.register(plugin);
    }

    /// Unregisters a runtime [`DevToolsPlugin`] by its `id`.
    pub fn unregister_plugin(&mut self, id: &str) -> bool {
        self.plugins.unregister(id)
    }

    /// Returns metadata for all registered plugins (including synced global runtime plugins).
    pub fn list_plugins(&mut self) -> Vec<DevToolsPluginMeta> {
        self.plugins.list_meta()
    }

    pub(crate) fn handle_plugin_request(
        &mut self,
        req: &DevToolsRequest,
        store: &NodeStore,
        ctx: &DevToolsContext<'_>,
    ) -> Option<DevToolsResponse> {
        let make_ctx = |selected_override: Option<Option<u32>>, dark_mode: bool| {
            let selected_node = match selected_override {
                Some(raw) => raw.and_then(NodeId::from_raw),
                None => ctx.selected_node,
            };
            PluginInspectContext {
                store,
                viewport: ctx.viewport,
                selected_node,
                dark_mode,
            }
        };

        let resp = match req {
            DevToolsRequest::ListPlugins => DevToolsResponse::PluginList(self.plugins.list_meta()),
            DevToolsRequest::GetPluginSnapshot { plugin_id } => {
                let pctx = make_ctx(None, true);
                match self.plugins.get_mut(plugin_id) {
                    Some(plugin) => DevToolsResponse::PluginData {
                        plugin_id: plugin_id.clone(),
                        value: plugin.snapshot(&pctx),
                    },
                    None => plugin_not_found(plugin_id),
                }
            }
            DevToolsRequest::InvokePluginAction {
                plugin_id,
                action,
                args,
            } => {
                let pctx = make_ctx(None, true);
                match self.plugins.get_mut(plugin_id) {
                    Some(plugin) => match plugin.invoke(action, args, &pctx) {
                        Ok(value) => DevToolsResponse::PluginData {
                            plugin_id: plugin_id.clone(),
                            value,
                        },
                        Err(message) => DevToolsResponse::Error { code: 400, message },
                    },
                    None => plugin_not_found(plugin_id),
                }
            }
            DevToolsRequest::MountPluginUi {
                plugin_id,
                dark_mode,
            } => {
                let pctx = make_ctx(None, *dark_mode);
                match self.plugins.get_mut(plugin_id) {
                    Some(plugin) => match plugin.mount_ui(&pctx) {
                        Some(frame) => DevToolsResponse::PluginFrame(frame),
                        None => DevToolsResponse::Error {
                            code: 501,
                            message: format!("plugin `{plugin_id}` does not provide a UI surface"),
                        },
                    },
                    None => plugin_not_found(plugin_id),
                }
            }
            DevToolsRequest::PollPluginUi {
                plugin_id,
                dark_mode,
                selected_node,
            } => {
                let pctx = make_ctx(Some(*selected_node), *dark_mode);
                match self.plugins.get_mut(plugin_id) {
                    Some(plugin) => match plugin.poll_ui(&pctx) {
                        Some(frame) => DevToolsResponse::PluginFrame(frame),
                        None => DevToolsResponse::PluginFrame(PluginSurfaceFrame {
                            plugin_id: plugin_id.clone(),
                            reset: false,
                            revision: 0,
                            nv02_bytes: Vec::new(),
                        }),
                    },
                    None => plugin_not_found(plugin_id),
                }
            }
            DevToolsRequest::DispatchPluginUiEvent {
                plugin_id,
                event,
                dark_mode,
            } => {
                let pctx = make_ctx(None, *dark_mode);
                match self.plugins.get_mut(plugin_id) {
                    Some(plugin) => match plugin.dispatch_ui_event(event, &pctx) {
                        Some(frame) => DevToolsResponse::PluginFrame(frame),
                        None => DevToolsResponse::PluginFrame(PluginSurfaceFrame {
                            plugin_id: plugin_id.clone(),
                            reset: false,
                            revision: 0,
                            nv02_bytes: Vec::new(),
                        }),
                    },
                    None => plugin_not_found(plugin_id),
                }
            }
            DevToolsRequest::RenderPluginNodeSection {
                plugin_id,
                node_id,
                dark_mode,
            } => {
                let Some(id) = NodeId::from_raw(*node_id) else {
                    return Some(DevToolsResponse::Error {
                        code: 400,
                        message: "invalid node id 0".to_owned(),
                    });
                };
                let pctx = make_ctx(Some(Some(*node_id)), *dark_mode);
                match self.plugins.get_mut(plugin_id) {
                    Some(plugin) => match plugin.render_node_section(id, &pctx) {
                        Some(frame) => DevToolsResponse::PluginFrame(frame),
                        None => DevToolsResponse::PluginFrame(PluginSurfaceFrame {
                            plugin_id: plugin_id.clone(),
                            reset: false,
                            revision: 0,
                            nv02_bytes: Vec::new(),
                        }),
                    },
                    None => plugin_not_found(plugin_id),
                }
            }
            _ => return None,
        };
        Some(resp)
    }
}

fn plugin_not_found(id: &str) -> DevToolsResponse {
    DevToolsResponse::Error {
        code: 404,
        message: format!("devtools plugin `{id}` not registered"),
    }
}
