//! Opt-in NativeView DevTools plugin for [`crate::KvStore`], [`crate::KvStoreManager`], and
//! [`crate::StorageBackend`] (`devtools` feature).

mod target;
mod ui;

use nativeview_engine::devtools::{
    register_global_devtools_plugin, DevToolsPluginMeta, PluginActionDesc, PluginParamDesc,
    PluginValue,
};
use nativeview_view::devtools::ViewDevToolsPlugin;

pub use target::StorageDevToolsTarget;
use target::{format_bytes_preview, StorageSnapshot, MAX_PREVIEW_CHARS};

/// Stable DevTools plugin identifier for the Storage KV inspector.
pub const STORAGE_DEVTOOLS_PLUGIN_ID: &str = "nv.storage";

fn arg_str<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a str> {
    args.iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| v.as_str())
}

fn require_arg_str<'a>(args: &'a [(String, PluginValue)], name: &str) -> Result<&'a str, String> {
    arg_str(args, name).ok_or_else(|| format!("missing required string parameter `{name}`"))
}

fn storage_plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: STORAGE_DEVTOOLS_PLUGIN_ID.to_owned(),
        title: "Storage".to_owned(),
        category: "state".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "get".to_owned(),
                description: "Read a single key from a storage namespace".to_owned(),
                params: vec![
                    PluginParamDesc {
                        name: "namespace".to_owned(),
                        kind: "string".to_owned(),
                        required: false,
                        description: "Optional storage namespace (defaults to active/default)"
                            .to_owned(),
                    },
                    PluginParamDesc {
                        name: "key".to_owned(),
                        kind: "string".to_owned(),
                        required: true,
                        description: "UTF-8 storage key".to_owned(),
                    },
                ],
            },
            PluginActionDesc {
                name: "put".to_owned(),
                description: "Insert or overwrite a UTF-8 key-value entry".to_owned(),
                params: vec![
                    PluginParamDesc {
                        name: "namespace".to_owned(),
                        kind: "string".to_owned(),
                        required: false,
                        description: "Optional storage namespace".to_owned(),
                    },
                    PluginParamDesc {
                        name: "key".to_owned(),
                        kind: "string".to_owned(),
                        required: true,
                        description: "UTF-8 storage key".to_owned(),
                    },
                    PluginParamDesc {
                        name: "value".to_owned(),
                        kind: "string".to_owned(),
                        required: true,
                        description: "UTF-8 value bytes to persist".to_owned(),
                    },
                ],
            },
            PluginActionDesc {
                name: "delete".to_owned(),
                description: "Delete a key from a storage namespace".to_owned(),
                params: vec![
                    PluginParamDesc {
                        name: "namespace".to_owned(),
                        kind: "string".to_owned(),
                        required: false,
                        description: "Optional storage namespace".to_owned(),
                    },
                    PluginParamDesc {
                        name: "key".to_owned(),
                        kind: "string".to_owned(),
                        required: true,
                        description: "UTF-8 storage key to delete".to_owned(),
                    },
                ],
            },
            PluginActionDesc {
                name: "clear".to_owned(),
                description: "Delete every key in a namespace (or all open namespaces if omitted)"
                    .to_owned(),
                params: vec![PluginParamDesc {
                    name: "namespace".to_owned(),
                    kind: "string".to_owned(),
                    required: false,
                    description: "Optional namespace to clear".to_owned(),
                }],
            },
            PluginActionDesc {
                name: "list_keys".to_owned(),
                description: "List ordered keys in a namespace matching an optional prefix"
                    .to_owned(),
                params: vec![
                    PluginParamDesc {
                        name: "namespace".to_owned(),
                        kind: "string".to_owned(),
                        required: false,
                        description: "Optional storage namespace".to_owned(),
                    },
                    PluginParamDesc {
                        name: "prefix".to_owned(),
                        kind: "string".to_owned(),
                        required: false,
                        description: "Optional UTF-8 key prefix filter".to_owned(),
                    },
                ],
            },
            PluginActionDesc {
                name: "compact".to_owned(),
                description: "Compact the WAL log for one or all namespaces".to_owned(),
                params: vec![PluginParamDesc {
                    name: "namespace".to_owned(),
                    kind: "string".to_owned(),
                    required: false,
                    description: "Optional namespace to compact".to_owned(),
                }],
            },
        ],
    }
}

fn snapshot_to_plugin_value(snap: &StorageSnapshot) -> PluginValue {
    let namespaces = snap
        .namespaces
        .iter()
        .map(|ns| {
            PluginValue::map([
                ("name", PluginValue::str(ns.name.clone())),
                ("key_count", PluginValue::Int(ns.key_count as i64)),
                ("payload_bytes", PluginValue::Int(ns.payload_bytes as i64)),
                (
                    "wal_bytes",
                    ns.wal_bytes
                        .map_or(PluginValue::Null, |b| PluginValue::Int(b as i64)),
                ),
            ])
        })
        .collect();
    let entries = snap
        .entries
        .iter()
        .map(|row| {
            PluginValue::map([
                ("namespace", PluginValue::str(row.namespace.clone())),
                ("key", PluginValue::str(row.key_display.clone())),
                ("key_utf8", PluginValue::Bool(row.key_is_utf8)),
                ("key_bytes", PluginValue::Int(row.key_bytes as i64)),
                ("value_preview", PluginValue::str(row.value_preview.clone())),
                ("value_bytes", PluginValue::Int(row.value_bytes as i64)),
                ("value_utf8", PluginValue::Bool(row.value_is_utf8)),
            ])
        })
        .collect();
    PluginValue::map([
        (
            "total_namespaces",
            PluginValue::Int(snap.namespaces.len() as i64),
        ),
        ("total_keys", PluginValue::Int(snap.total_keys as i64)),
        ("total_bytes", PluginValue::Int(snap.total_bytes as i64)),
        (
            "wal_bytes",
            snap.total_wal_bytes
                .map_or(PluginValue::Null, |b| PluginValue::Int(b as i64)),
        ),
        ("namespaces", PluginValue::List(namespaces)),
        ("entries", PluginValue::List(entries)),
    ])
}

/// Creates a runtime NativeView DevTools plugin (`id = "nv.storage"`) inspecting `target`.
///
/// Accepts `Arc<Mutex<KvStore>>`, `Arc<Mutex<KvStoreManager>>`, `Arc<dyn StorageBackend>`, or an
/// explicit [`StorageDevToolsTarget`].
pub fn storage_devtools_plugin(target: impl Into<StorageDevToolsTarget>) -> ViewDevToolsPlugin {
    let target = target.into();
    let ui_target = target.clone();
    let snap_target = target.clone();
    let act_target = target;

    ViewDevToolsPlugin::new(storage_plugin_meta(), move |ctx| {
        ui::build_storage_view(ui_target.clone(), ctx)
    })
    .with_snapshot(move |_ctx| {
        let snap = snap_target.capture_snapshot(None);
        snapshot_to_plugin_value(&snap)
    })
    .with_action_handler(move |action, args, _ctx| match action {
        "get" => {
            let ns = arg_str(args, "namespace");
            let key = require_arg_str(args, "key")?;
            let (resolved_ns, value) = act_target.get_key(ns, key.as_bytes())?;
            match value {
                Some(bytes) => {
                    let (preview, is_utf8) = format_bytes_preview(&bytes, MAX_PREVIEW_CHARS);
                    let utf8_val = if is_utf8 {
                        String::from_utf8(bytes.clone())
                            .map(PluginValue::Str)
                            .unwrap_or(PluginValue::Null)
                    } else {
                        PluginValue::Null
                    };
                    Ok(PluginValue::map([
                        ("found", PluginValue::Bool(true)),
                        ("namespace", PluginValue::str(resolved_ns)),
                        ("key", PluginValue::str(key)),
                        ("value_bytes", PluginValue::Int(bytes.len() as i64)),
                        ("value_preview", PluginValue::str(preview)),
                        ("value_utf8", utf8_val),
                    ]))
                }
                None => Ok(PluginValue::map([
                    ("found", PluginValue::Bool(false)),
                    ("namespace", PluginValue::str(resolved_ns)),
                    ("key", PluginValue::str(key)),
                    ("value_bytes", PluginValue::Int(0)),
                    ("value_preview", PluginValue::Null),
                    ("value_utf8", PluginValue::Null),
                ])),
            }
        }
        "put" => {
            let ns = arg_str(args, "namespace");
            let key = require_arg_str(args, "key")?;
            let value = require_arg_str(args, "value")?;
            let resolved_ns = act_target.put_key(ns, key.as_bytes(), value.as_bytes())?;
            Ok(PluginValue::map([
                ("ok", PluginValue::Bool(true)),
                ("namespace", PluginValue::str(resolved_ns)),
                ("key", PluginValue::str(key)),
                ("value_bytes", PluginValue::Int(value.len() as i64)),
            ]))
        }
        "delete" => {
            let ns = arg_str(args, "namespace");
            let key = require_arg_str(args, "key")?;
            let (resolved_ns, deleted) = act_target.delete_key(ns, key.as_bytes())?;
            Ok(PluginValue::map([
                ("deleted", PluginValue::Bool(deleted)),
                ("namespace", PluginValue::str(resolved_ns)),
                ("key", PluginValue::str(key)),
            ]))
        }
        "clear" => {
            let ns = arg_str(args, "namespace");
            let (resolved_ns, cleared) = act_target.clear_namespace(ns)?;
            Ok(PluginValue::map([
                ("namespace", PluginValue::str(resolved_ns)),
                ("cleared_keys", PluginValue::Int(cleared as i64)),
            ]))
        }
        "list_keys" => {
            let ns = arg_str(args, "namespace");
            let prefix = arg_str(args, "prefix").unwrap_or("");
            let keys = act_target.list_keys(ns, prefix.as_bytes())?;
            let items: Vec<PluginValue> = keys
                .iter()
                .map(|(k_ns, raw)| {
                    let (display, is_utf8) = format_bytes_preview(raw, 64);
                    PluginValue::map([
                        ("namespace", PluginValue::str(k_ns.clone())),
                        ("key", PluginValue::str(display)),
                        ("key_utf8", PluginValue::Bool(is_utf8)),
                        ("key_bytes", PluginValue::Int(raw.len() as i64)),
                    ])
                })
                .collect();
            Ok(PluginValue::map([
                ("count", PluginValue::Int(items.len() as i64)),
                ("keys", PluginValue::List(items)),
            ]))
        }
        "compact" => {
            let ns = arg_str(args, "namespace");
            let (count, before, after) = act_target.compact_namespace(ns)?;
            Ok(PluginValue::map([
                ("compacted_namespaces", PluginValue::Int(count as i64)),
                ("bytes_before", PluginValue::Int(before as i64)),
                ("bytes_after", PluginValue::Int(after as i64)),
            ]))
        }
        other => Err(format!("unknown storage devtools action `{other}`")),
    })
}

/// Registers [`storage_devtools_plugin`] globally on the current UI thread for automatic discovery
/// by every live `DevToolsAgent`.
pub fn register_storage_devtools_plugin(target: impl Into<StorageDevToolsTarget>) {
    let target = target.into();
    register_global_devtools_plugin(STORAGE_DEVTOOLS_PLUGIN_ID, move || {
        Box::new(storage_devtools_plugin(target.clone()))
    });
}
