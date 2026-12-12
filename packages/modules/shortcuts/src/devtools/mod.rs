//! Runtime DevTools plugin (`nv.shortcuts`) inspecting live [`ShortcutRegistry`] scopes/bindings,
//! automatic conflict detection across overlapping scopes, live `Shortcuts` (`nv.shortcuts`)
//! store table inspection, and a key-resolution simulator (`devtools` feature).

mod inspect;
mod ui;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginParamDesc, PluginValue,
};
use nativeview_view::devtools::ViewDevToolsPlugin;

pub use inspect::{
    detect_shortcut_conflicts, inspect_shortcuts_store, ShortcutBindingInfo, ShortcutConflict,
    ShortcutScopeInfo, ShortcutStoreNodeInfo,
};

use inspect::{format_rule_labels, snapshot_registry};

use crate::keys::PlatformKeyStyle;
use crate::registry::{PackedShortcutRule, ShortcutInput, ShortcutRegistry};
use crate::ActiveShortcuts;

/// Uniform read access to a shared [`ShortcutRegistry`] (`Rc<RefCell<_>>` or `Arc<Mutex<_>>`).
pub trait ShortcutRegistryAccess: Clone + 'static {
    /// Runs `f` with a shared borrow of the underlying [`ShortcutRegistry`].
    fn with_registry<R>(&self, f: impl FnOnce(&ShortcutRegistry) -> R) -> R;
}

impl ShortcutRegistryAccess for Rc<RefCell<ShortcutRegistry>> {
    #[inline]
    fn with_registry<R>(&self, f: impl FnOnce(&ShortcutRegistry) -> R) -> R {
        let guard = self.borrow();
        f(&guard)
    }
}

impl ShortcutRegistryAccess for Arc<Mutex<ShortcutRegistry>> {
    #[inline]
    fn with_registry<R>(&self, f: impl FnOnce(&ShortcutRegistry) -> R) -> R {
        let guard = self.lock().unwrap_or_else(|e| e.into_inner());
        f(&guard)
    }
}

/// Result of running the `simulate_key` resolver action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulatedKeyResult {
    /// Human-readable input chord description.
    pub query: String,
    /// Platform style evaluated (`"apple"` or `"standard"`).
    pub platform: &'static str,
    /// Resolved [`crate::ShortcutId`] raw value, if any.
    pub matched_id: Option<u32>,
    /// Apple-style label of the matched binding, if any.
    pub apple_label: Option<String>,
    /// Standard-style label of the matched binding, if any.
    pub standard_label: Option<String>,
    /// Whether any live store `nv.shortcuts` rule requested `preventDefault()`.
    pub prevent_default: bool,
}

impl SimulatedKeyResult {
    fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("query", PluginValue::str(self.query.clone())),
            ("platform", PluginValue::str(self.platform)),
            ("matched", PluginValue::Bool(self.matched_id.is_some())),
            (
                "shortcut_id",
                self.matched_id
                    .map_or(PluginValue::Null, |id| PluginValue::Int(i64::from(id))),
            ),
            (
                "apple_label",
                match &self.apple_label {
                    Some(s) => PluginValue::str(s.clone()),
                    None => PluginValue::Null,
                },
            ),
            (
                "standard_label",
                match &self.standard_label {
                    Some(s) => PluginValue::str(s.clone()),
                    None => PluginValue::Null,
                },
            ),
            ("prevent_default", PluginValue::Bool(self.prevent_default)),
        ])
    }
}

fn param(name: &str, kind: &str, required: bool, description: &str) -> PluginParamDesc {
    PluginParamDesc {
        name: name.into(),
        kind: kind.into(),
        required,
        description: description.into(),
    }
}

fn shortcuts_plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: "nv.shortcuts".into(),
        title: "Shortcuts".into(),
        category: "input".into(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "list_shortcuts".into(),
                description: "List all scopes, registered shortcuts, and live nv.shortcuts store nodes."
                    .into(),
                params: vec![],
            },
            PluginActionDesc {
                name: "detect_conflicts".into(),
                description: "Detect duplicate (modifiers, trigger) bindings across overlapping active scopes."
                    .into(),
                params: vec![],
            },
            PluginActionDesc {
                name: "simulate_key".into(),
                description: "Simulate resolving a key press against the ShortcutRegistry and live store rules."
                    .into(),
                params: vec![
                    param("key", "string", true, "W3C KeyboardEvent.key value (e.g. \"k\", \"Escape\")."),
                    param("code", "string", false, "Optional W3C KeyboardEvent.code (e.g. \"KeyK\")."),
                    param("primary", "bool", false, "Whether platform primary modifier (Meta/Ctrl) is held."),
                    param("shift", "bool", false, "Whether Shift is held."),
                    param("alt", "bool", false, "Whether Alt / Option is held."),
                    param("in_text_input", "bool", false, "Whether focus is inside a text input."),
                    param("platform", "string", false, "Platform style: \"apple\" (default) or \"standard\"."),
                ],
            },
        ],
    }
}

fn arg_lookup<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a PluginValue> {
    args.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

/// Builds the Shortcuts DevTools plugin (`"nv.shortcuts"`) inspecting `registry`
/// (`Rc<RefCell<ShortcutRegistry>>` or `Arc<Mutex<ShortcutRegistry>>`) and live `nv.shortcuts`
/// store nodes.
pub fn shortcuts_devtools_plugin<R: ShortcutRegistryAccess>(registry: R) -> ViewDevToolsPlugin {
    let store_nodes: Rc<RefCell<Vec<ShortcutStoreNodeInfo>>> = Rc::new(RefCell::new(Vec::new()));
    let last_sim: Rc<RefCell<Option<SimulatedKeyResult>>> = Rc::new(RefCell::new(None));

    let sync_nodes = Rc::clone(&store_nodes);
    let (ui_reg, ui_nodes, ui_sim) = (
        registry.clone(),
        Rc::clone(&store_nodes),
        Rc::clone(&last_sim),
    );
    let (snap_reg, snap_sim) = (registry.clone(), Rc::clone(&last_sim));
    let (act_reg, act_sim) = (registry, Rc::clone(&last_sim));

    ViewDevToolsPlugin::new(shortcuts_plugin_meta(), move |ctx| {
        ui::build_shortcuts_tab(ctx, ui_reg.clone(), Rc::clone(&ui_nodes), Rc::clone(&ui_sim))
    })
    .with_on_sync(move |pctx| {
        *sync_nodes.borrow_mut() = inspect_shortcuts_store(pctx.store);
    })
    .with_snapshot(move |pctx| {
        let (scopes, bindings, conflicts) = snap_reg.with_registry(snapshot_registry);
        let nodes = inspect_shortcuts_store(pctx.store);
        let sim_val = snap_sim
            .borrow()
            .as_ref()
            .map_or(PluginValue::Null, SimulatedKeyResult::to_plugin_value);
        PluginValue::map([
            ("scope_count", PluginValue::Int(scopes.len() as i64)),
            ("binding_count", PluginValue::Int(bindings.len() as i64)),
            ("conflict_count", PluginValue::Int(conflicts.len() as i64)),
            (
                "scopes",
                PluginValue::list(scopes.iter().map(ShortcutScopeInfo::to_plugin_value)),
            ),
            (
                "bindings",
                PluginValue::list(bindings.iter().map(ShortcutBindingInfo::to_plugin_value)),
            ),
            (
                "conflicts",
                PluginValue::list(conflicts.iter().map(ShortcutConflict::to_plugin_value)),
            ),
            (
                "store_nodes",
                PluginValue::list(nodes.iter().map(ShortcutStoreNodeInfo::to_plugin_value)),
            ),
            ("last_simulation", sim_val),
        ])
    })
    .with_action_handler(move |action, args, pctx| match action {
        "list_shortcuts" => {
            let (scopes, bindings, _) = act_reg.with_registry(snapshot_registry);
            let nodes = inspect_shortcuts_store(pctx.store);
            Ok(PluginValue::map([
                (
                    "scopes",
                    PluginValue::list(scopes.iter().map(ShortcutScopeInfo::to_plugin_value)),
                ),
                (
                    "bindings",
                    PluginValue::list(bindings.iter().map(ShortcutBindingInfo::to_plugin_value)),
                ),
                (
                    "store_nodes",
                    PluginValue::list(nodes.iter().map(ShortcutStoreNodeInfo::to_plugin_value)),
                ),
            ]))
        }
        "detect_conflicts" => {
            let conflicts = act_reg.with_registry(detect_shortcut_conflicts);
            Ok(PluginValue::map([
                ("count", PluginValue::Int(conflicts.len() as i64)),
                (
                    "conflicts",
                    PluginValue::list(conflicts.iter().map(ShortcutConflict::to_plugin_value)),
                ),
            ]))
        }
        "simulate_key" => {
            let key = arg_lookup(args, "key")
                .and_then(PluginValue::as_str)
                .ok_or_else(|| "missing required string argument `key`".to_owned())?;
            let code = arg_lookup(args, "code")
                .and_then(PluginValue::as_str)
                .unwrap_or("");
            let primary = arg_lookup(args, "primary")
                .and_then(PluginValue::as_bool)
                .unwrap_or(false);
            let shift = arg_lookup(args, "shift")
                .and_then(PluginValue::as_bool)
                .unwrap_or(false);
            let alt = arg_lookup(args, "alt")
                .and_then(PluginValue::as_bool)
                .unwrap_or(false);
            let in_text_input = arg_lookup(args, "in_text_input")
                .and_then(PluginValue::as_bool)
                .unwrap_or(false);
            let platform_str = arg_lookup(args, "platform")
                .and_then(PluginValue::as_str)
                .unwrap_or("apple");
            let (platform, platform_name) = match platform_str.trim().to_ascii_lowercase().as_str()
            {
                "apple" | "macos" | "mac" => (PlatformKeyStyle::Apple, "apple"),
                "standard" | "win" | "windows" | "linux" => {
                    (PlatformKeyStyle::Standard, "standard")
                }
                other => return Err(format!("invalid `platform`: `{other}`")),
            };
            let explicit_ctrl = arg_lookup(args, "ctrl")
                .and_then(PluginValue::as_bool)
                .unwrap_or(false);
            let explicit_meta = arg_lookup(args, "meta")
                .and_then(PluginValue::as_bool)
                .unwrap_or(false);
            let ctrl = explicit_ctrl || (primary && platform == PlatformKeyStyle::Standard);
            let meta = explicit_meta || (primary && platform == PlatformKeyStyle::Apple);

            let input = ShortcutInput {
                key,
                code,
                meta,
                ctrl,
                shift,
                alt,
                in_text_input,
                ..ShortcutInput::default()
            };

            let (matched_id, apple_label, standard_label, reg_pd) = act_reg.with_registry(|reg| {
                let matched = reg.resolve(&input, platform);
                if let Some(id) = matched {
                    let rule = reg
                        .raw_bindings()
                        .into_iter()
                        .find(|(bid, _, _)| *bid == id)
                        .map(|(_, _, r)| r);
                    let (a, s) = rule.map(format_rule_labels).unzip();
                    (
                        Some(id.0),
                        a,
                        s,
                        rule.is_some_and(PackedShortcutRule::prevent_default),
                    )
                } else {
                    (None, None, None, false)
                }
            });

            let mut active_cache = ActiveShortcuts::new();
            active_cache.refresh_from_store(pctx.store);
            let store_pd = active_cache.matches_prevent_default(&input, platform);

            let mut query = String::new();
            if primary {
                query.push_str("Primary+");
            }
            if shift {
                query.push_str("Shift+");
            }
            if alt {
                query.push_str("Alt+");
            }
            query.push_str(key);
            if !code.is_empty() {
                query.push_str(&format!(" [{code}]"));
            }
            if in_text_input {
                query.push_str(" (in_text_input)");
            }

            let result = SimulatedKeyResult {
                query,
                platform: platform_name,
                matched_id,
                apple_label,
                standard_label,
                prevent_default: reg_pd || store_pd,
            };
            let val = result.to_plugin_value();
            *act_sim.borrow_mut() = Some(result);
            Ok(val)
        }
        other => Err(format!("unknown nv.shortcuts action `{other}`")),
    })
}
