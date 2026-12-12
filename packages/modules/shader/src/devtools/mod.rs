//! Opt-in runtime `nv.shader` DevTools plugin, live `Shader` node inspection, uniform/pause
//! controller, and compile-diagnostics log (`devtools` feature).

mod plugin;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use nativeview_engine::devtools::PluginValue;
use nativeview_store::{NodeId, NodeStore};

use crate::{
    Shader, ShaderFlags, ShaderLanguage, ShaderPreset, ShaderSource, ShaderUniformValue,
    ShaderUniforms,
};

pub use plugin::{shader_devtools_plugin, ShaderDevToolsPlugin};

/// Stable DevTools plugin identifier for the shader diagnostics panel.
pub const SHADER_PLUGIN_ID: &str = "nv.shader";

/// Maximum number of compile/validation diagnostics retained by [`ShaderDevToolsController`].
pub const SHADER_DIAGNOSTIC_CAPACITY: usize = 128;

const ALL_LANGUAGES: [ShaderLanguage; 6] = [
    ShaderLanguage::Sksl,
    ShaderLanguage::GlslEs300,
    ShaderLanguage::Wgsl,
    ShaderLanguage::Msl,
    ShaderLanguage::Hlsl,
    ShaderLanguage::Spirv,
];

/// Severity level for a recorded [`ShaderDiagnostic`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShaderDiagnosticSeverity {
    /// Non-fatal validation or fallback warning.
    Warning,
    /// Shader compilation or validation error.
    Error,
}

impl ShaderDiagnosticSeverity {
    /// Stable lowercase identifier.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

/// Compile or validation diagnostic recorded by a shader renderer leaf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderDiagnostic {
    /// Optional `Shader` node ID associated with this diagnostic.
    pub node_id: Option<u32>,
    /// Target shading language that emitted the diagnostic, if known.
    pub language: Option<ShaderLanguage>,
    /// Severity level (`Warning` or `Error`).
    pub severity: ShaderDiagnosticSeverity,
    /// Human-readable compiler or validator diagnostic message.
    pub message: String,
}

impl ShaderDiagnostic {
    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            (
                "node_id",
                self.node_id
                    .map_or(PluginValue::Null, |id| PluginValue::Int(i64::from(id))),
            ),
            (
                "language",
                self.language
                    .map_or(PluginValue::Null, |l| PluginValue::str(l.as_str())),
            ),
            ("severity", PluginValue::str(self.severity.as_str())),
            ("message", PluginValue::str(self.message.clone())),
        ])
    }
}

#[derive(Debug, Default)]
struct ControllerState {
    global_paused: bool,
    node_paused_overrides: BTreeMap<u32, bool>,
    uniform_overrides: BTreeMap<u32, ShaderUniforms>,
    diagnostics: VecDeque<ShaderDiagnostic>,
    revision: u64,
}

/// Thread-safe, cloneable controller for pausing/resuming shaders, overriding uniforms, and
/// recording compile diagnostics from host shader renderer leaves.
#[derive(Debug, Clone, Default)]
pub struct ShaderDevToolsController {
    inner: Arc<Mutex<ControllerState>>,
}

impl ShaderDevToolsController {
    /// Creates an empty controller with animations unpaused and no diagnostics.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(ControllerState::default())),
        }
    }

    /// Returns `true` when the global "Pause All" override is active.
    #[must_use]
    pub fn is_all_paused(&self) -> bool {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).global_paused
    }

    /// Enables or disables the global "Pause All" override.
    pub fn set_all_paused(&self, paused: bool) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.global_paused != paused {
            guard.global_paused = paused;
            guard.revision = guard.revision.wrapping_add(1);
        }
    }

    /// Sets or clears a per-node pause override (`None` clears the override).
    pub fn set_node_paused(&self, node_id: NodeId, paused: Option<bool>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match paused {
            Some(flag) => {
                guard.node_paused_overrides.insert(node_id.raw(), flag);
            }
            None => {
                guard.node_paused_overrides.remove(&node_id.raw());
            }
        }
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Computes whether `node_id` is effectively paused given its table `row_paused` flag.
    #[must_use]
    pub fn effective_paused(&self, node_id: NodeId, row_paused: bool) -> bool {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.global_paused {
            return true;
        }
        guard
            .node_paused_overrides
            .get(&node_id.raw())
            .copied()
            .unwrap_or(row_paused)
    }

    /// Inserts or updates a live uniform override for `node_id`.
    pub fn set_uniform_override(
        &self,
        node_id: NodeId,
        name: impl AsRef<str>,
        value: ShaderUniformValue,
    ) -> bool {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.uniform_overrides.entry(node_id.raw()).or_default();
        if entry.set(name, value) {
            guard.revision = guard.revision.wrapping_add(1);
            true
        } else {
            false
        }
    }

    /// Returns any live uniform overrides registered for `node_id`.
    #[must_use]
    pub fn uniform_overrides(&self, node_id: NodeId) -> Option<ShaderUniforms> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.uniform_overrides.get(&node_id.raw()).cloned()
    }

    /// Clears uniform overrides for one node, or for all nodes when `node_id` is `None`.
    pub fn clear_uniform_overrides(&self, node_id: Option<NodeId>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match node_id {
            Some(id) => {
                guard.uniform_overrides.remove(&id.raw());
            }
            None => guard.uniform_overrides.clear(),
        }
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Appends a compile/validation diagnostic into the bounded ring buffer.
    pub fn push_diagnostic(&self, diag: ShaderDiagnostic) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.diagnostics.len() >= SHADER_DIAGNOSTIC_CAPACITY {
            guard.diagnostics.pop_front();
        }
        guard.diagnostics.push_back(diag);
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Convenience helper recording a compiler or validation error.
    pub fn record_error(
        &self,
        node_id: Option<NodeId>,
        language: Option<ShaderLanguage>,
        message: impl Into<String>,
    ) {
        self.push_diagnostic(ShaderDiagnostic {
            node_id: node_id.map(NodeId::raw),
            language,
            severity: ShaderDiagnosticSeverity::Error,
            message: message.into(),
        });
    }

    /// Convenience helper recording a non-fatal warning.
    pub fn record_warning(
        &self,
        node_id: Option<NodeId>,
        language: Option<ShaderLanguage>,
        message: impl Into<String>,
    ) {
        self.push_diagnostic(ShaderDiagnostic {
            node_id: node_id.map(NodeId::raw),
            language,
            severity: ShaderDiagnosticSeverity::Warning,
            message: message.into(),
        });
    }

    /// Returns all recorded compile/validation diagnostics from oldest to newest.
    #[must_use]
    pub fn diagnostics(&self) -> Vec<ShaderDiagnostic> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.diagnostics.iter().cloned().collect()
    }

    /// Clears all recorded compile/validation diagnostics.
    pub fn clear_diagnostics(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.diagnostics.clear();
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Monotonic revision counter bumped whenever controller state changes.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).revision
    }
}

/// Decoded uniform entry shown in the shader inspector and headless snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderUniformInfo {
    /// Uniform identifier.
    pub name: String,
    /// Value type label (`float`, `vec2`, `vec3`, `vec4`, `color`, `int`).
    pub kind: &'static str,
    /// Formatted value string for display.
    pub formatted: String,
    /// `true` when this value comes from a [`ShaderDevToolsController`] override.
    pub overridden: bool,
}

impl ShaderUniformInfo {
    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("name", PluginValue::str(self.name.clone())),
            ("kind", PluginValue::str(self.kind)),
            ("value", PluginValue::str(self.formatted.clone())),
            ("overridden", PluginValue::Bool(self.overridden)),
        ])
    }
}

/// Decoded snapshot of one live [`Shader`] node in a [`NodeStore`].
#[derive(Debug, Clone, PartialEq)]
pub struct ShaderNodeInfo {
    /// Raw [`NodeId`] value.
    pub node_id: u32,
    /// Configured [`ShaderPreset`] (or [`ShaderPreset::Custom`]).
    pub preset: ShaderPreset,
    /// Target shading languages present in [`Shader::source`] when custom.
    pub custom_languages: Vec<ShaderLanguage>,
    /// Deterministic `xxh64` content hash of [`Shader::source`], if attached.
    pub source_hash: Option<u64>,
    /// Current `iTime` value in seconds.
    pub time_s: f32,
    /// Whether `SHADER_FLAG_ANIMATE` is set on the table row.
    pub animate: bool,
    /// Whether `SHADER_FLAG_PAUSED` is set on the table row.
    pub paused: bool,
    /// Effective pause state after applying [`ShaderDevToolsController`] overrides.
    pub effective_paused: bool,
    /// Whether `SHADER_FLAG_CLIP_TO_BOUNDS` is set.
    pub clip_to_bounds: bool,
    /// Decoded uniform entries from `Shader::uniforms` merged with controller overrides.
    pub uniforms: Vec<ShaderUniformInfo>,
}

impl ShaderNodeInfo {
    /// Concise program label (preset name or `custom(sksl, wgsl, ...)`).
    #[must_use]
    pub fn program_label(&self) -> String {
        if self.preset.is_builtin() {
            self.preset.as_str().to_owned()
        } else if self.custom_languages.is_empty() {
            "custom(empty)".to_owned()
        } else {
            let langs: Vec<&str> = self
                .custom_languages
                .iter()
                .map(|l| l.as_str())
                .collect();
            format!("custom({})", langs.join(", "))
        }
    }

    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("node_id", PluginValue::Int(i64::from(self.node_id))),
            ("preset", PluginValue::str(self.preset.as_str())),
            (
                "custom_languages",
                PluginValue::list(
                    self.custom_languages
                        .iter()
                        .map(|l| PluginValue::str(l.as_str())),
                ),
            ),
            (
                "source_hash",
                self.source_hash
                    .map_or(PluginValue::Null, |h| PluginValue::str(format!("0x{h:016x}"))),
            ),
            ("time_s", PluginValue::Float(f64::from(self.time_s))),
            ("animate", PluginValue::Bool(self.animate)),
            ("paused", PluginValue::Bool(self.paused)),
            (
                "effective_paused",
                PluginValue::Bool(self.effective_paused),
            ),
            ("clip_to_bounds", PluginValue::Bool(self.clip_to_bounds)),
            (
                "uniform_count",
                PluginValue::Int(self.uniforms.len() as i64),
            ),
            (
                "uniforms",
                PluginValue::list(self.uniforms.iter().map(ShaderUniformInfo::to_plugin_value)),
            ),
        ])
    }
}

pub(crate) fn format_uniform_value(val: ShaderUniformValue) -> (&'static str, String) {
    match val {
        ShaderUniformValue::Float(v) => ("float", format!("{v:.3}")),
        ShaderUniformValue::Vec2([x, y]) => ("vec2", format!("({x:.3}, {y:.3})")),
        ShaderUniformValue::Vec3([x, y, z]) => ("vec3", format!("({x:.3}, {y:.3}, {z:.3})")),
        ShaderUniformValue::Vec4([x, y, z, w]) => {
            ("vec4", format!("({x:.3}, {y:.3}, {z:.3}, {w:.3})"))
        }
        ShaderUniformValue::Color(c) => (
            "color",
            format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a),
        ),
        ShaderUniformValue::Int(i) => ("int", i.to_string()),
    }
}

/// Inspects a single [`Shader`] node directly from `store`, returning `None` if `id` has no
/// [`Shader`] row.
#[must_use]
pub fn inspect_shader_node(
    store: &NodeStore,
    id: NodeId,
    controller: &ShaderDevToolsController,
) -> Option<ShaderNodeInfo> {
    let row = store.try_row::<Shader>(id)?;
    let flags = ShaderFlags(row.shader_flags());
    let (custom_languages, source_hash) = match store.resource::<ShaderSource>(row.source()) {
        Some(src) => {
            let langs = ALL_LANGUAGES
                .iter()
                .copied()
                .filter(|&lang| src.has(lang))
                .collect();
            (langs, Some(src.content_hash()))
        }
        None => (Vec::new(), None),
    };

    let overrides = controller.uniform_overrides(id);
    let mut uniforms: Vec<ShaderUniformInfo> = Vec::new();
    if let Some(uview) = store.resource::<ShaderUniforms>(row.uniforms()) {
        for entry in uview.iter() {
            let (val, overridden) = match overrides.as_ref().and_then(|o| o.get(entry.name)) {
                Some(ov) => (ov, true),
                None => (entry.value, false),
            };
            let (kind, formatted) = format_uniform_value(val);
            uniforms.push(ShaderUniformInfo {
                name: entry.name.to_owned(),
                kind,
                formatted,
                overridden,
            });
        }
    }
    if let Some(ov) = overrides {
        for entry in ov.entries() {
            if !uniforms.iter().any(|u| u.name == entry.name) {
                let (kind, formatted) = format_uniform_value(entry.value);
                uniforms.push(ShaderUniformInfo {
                    name: entry.name.clone(),
                    kind,
                    formatted,
                    overridden: true,
                });
            }
        }
    }

    Some(ShaderNodeInfo {
        node_id: id.raw(),
        preset: row.preset(),
        custom_languages,
        source_hash,
        time_s: row.time_s(),
        animate: flags.animate(),
        paused: flags.paused(),
        effective_paused: controller.effective_paused(id, flags.paused()),
        clip_to_bounds: flags.clip_to_bounds(),
        uniforms,
    })
}

/// Inspects every live [`Shader`] node in `store` in node-list order.
#[must_use]
pub fn inspect_shader_nodes(
    store: &NodeStore,
    controller: &ShaderDevToolsController,
) -> Vec<ShaderNodeInfo> {
    store
        .live_nodes()
        .filter_map(|id| inspect_shader_node(store, id, controller))
        .collect()
}
