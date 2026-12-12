//! Opt-in NativeView DevTools plugin and auditing wrapper for [`crate::SecureStoreBackend`] and
//! `KeychainVault` (`devtools` feature).
//!
//! Secret values stay masked by default across both the interactive DevTools UI and headless
//! snapshots (`nv debug plugin`, `nv mcp`), with an explicit per-row or global `Reveal` toggle in
//! the UI for controlled local inspection.

mod audit;
mod ui;

use nativeview_engine::devtools::{
    register_global_devtools_plugin, DevToolsPluginMeta, PluginActionDesc, PluginParamDesc,
    PluginValue,
};
use nativeview_view::devtools::ViewDevToolsPlugin;

pub use audit::{
    AuditedSecureStore, SecureStoreAuditEntry, SecureStoreInspector, SecureStoreOp,
    TrackedCredential,
};
use audit::{mask_secret_preview, SecureStoreSnapshot};

/// Stable DevTools plugin identifier for the SecureStore & Vault inspector.
pub const SECURE_STORE_DEVTOOLS_PLUGIN_ID: &str = "nv.secure_store";

fn arg_str<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a str> {
    args.iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| v.as_str())
}

fn require_arg_str<'a>(args: &'a [(String, PluginValue)], name: &str) -> Result<&'a str, String> {
    arg_str(args, name).ok_or_else(|| format!("missing required string parameter `{name}`"))
}

fn secure_store_plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: SECURE_STORE_DEVTOOLS_PLUGIN_ID.to_owned(),
        title: "SecureStore".to_owned(),
        category: "state".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "list_keys".to_owned(),
                description: "List tracked credential metadata (values always stay masked)"
                    .to_owned(),
                params: vec![PluginParamDesc {
                    name: "service".to_owned(),
                    kind: "string".to_owned(),
                    required: false,
                    description: "Optional service/namespace filter".to_owned(),
                }],
            },
            PluginActionDesc {
                name: "delete".to_owned(),
                description: "Delete a credential by (service, account) and append an audit entry"
                    .to_owned(),
                params: vec![
                    PluginParamDesc {
                        name: "service".to_owned(),
                        kind: "string".to_owned(),
                        required: true,
                        description: "Credential service/namespace identifier".to_owned(),
                    },
                    PluginParamDesc {
                        name: "account".to_owned(),
                        kind: "string".to_owned(),
                        required: true,
                        description: "Credential account/key identifier".to_owned(),
                    },
                ],
            },
            PluginActionDesc {
                name: "clear_audit".to_owned(),
                description: "Clear the bounded SecureStore audit log".to_owned(),
                params: vec![],
            },
        ],
    }
}

fn credential_to_value(c: &TrackedCredential) -> PluginValue {
    PluginValue::map([
        ("service", PluginValue::str(c.service.clone())),
        ("account", PluginValue::str(c.account.clone())),
        ("exists", PluginValue::Bool(c.exists)),
        ("byte_len", PluginValue::Int(c.byte_len as i64)),
        ("last_op", PluginValue::str(c.last_op.as_str())),
        ("op_count", PluginValue::Int(c.op_count as i64)),
        ("masked", PluginValue::Bool(true)),
        (
            "value_preview",
            PluginValue::str(mask_secret_preview(c.exists, c.byte_len)),
        ),
    ])
}

fn snapshot_to_plugin_value(snap: &SecureStoreSnapshot) -> PluginValue {
    let entries: Vec<PluginValue> = snap.entries.iter().map(credential_to_value).collect();
    let audit: Vec<PluginValue> = snap
        .audit
        .iter()
        .map(|a| {
            PluginValue::map([
                ("seq", PluginValue::Int(a.seq as i64)),
                ("op", PluginValue::str(a.op.as_str())),
                ("service", PluginValue::str(a.service.clone())),
                ("account", PluginValue::str(a.account.clone())),
                ("byte_len", PluginValue::Int(a.byte_len as i64)),
                ("succeeded", PluginValue::Bool(a.succeeded)),
                ("detail", PluginValue::str(a.detail.clone())),
            ])
        })
        .collect();
    PluginValue::map([
        ("masked_by_default", PluginValue::Bool(true)),
        ("service_count", PluginValue::Int(snap.services.len() as i64)),
        ("total_keys", PluginValue::Int(snap.total_keys as i64)),
        ("active_keys", PluginValue::Int(snap.active_keys as i64)),
        ("audit_count", PluginValue::Int(snap.audit.len() as i64)),
        (
            "services",
            PluginValue::list(snap.services.iter().cloned().map(PluginValue::Str)),
        ),
        ("keys", PluginValue::List(entries)),
        ("audit_log", PluginValue::List(audit)),
    ])
}

/// Creates a runtime NativeView DevTools plugin (`id = "nv.secure_store"`) inspecting `inspector`.
///
/// Accepts [`SecureStoreInspector`], [`AuditedSecureStore`], or `Arc<MemorySecureStore>`.
pub fn secure_store_devtools_plugin(
    inspector: impl Into<SecureStoreInspector>,
) -> ViewDevToolsPlugin {
    let inspector = inspector.into();
    let ui_insp = inspector.clone();
    let snap_insp = inspector.clone();
    let act_insp = inspector;

    ViewDevToolsPlugin::new(secure_store_plugin_meta(), move |ctx| {
        ui::build_secure_store_view(ui_insp.clone(), ctx)
    })
    .with_snapshot(move |_ctx| {
        let snap = snap_insp.capture_snapshot(None);
        snapshot_to_plugin_value(&snap)
    })
    .with_action_handler(move |action, args, _ctx| match action {
        "list_keys" => {
            let svc = arg_str(args, "service");
            let snap = act_insp.capture_snapshot(svc);
            let keys: Vec<PluginValue> = snap.entries.iter().map(credential_to_value).collect();
            Ok(PluginValue::map([
                ("count", PluginValue::Int(keys.len() as i64)),
                ("keys", PluginValue::List(keys)),
            ]))
        }
        "delete" => {
            let service = require_arg_str(args, "service")?;
            let account = require_arg_str(args, "account")?;
            let deleted = act_insp.delete_credential(service, account)?;
            Ok(PluginValue::map([
                ("deleted", PluginValue::Bool(deleted)),
                ("service", PluginValue::str(service)),
                ("account", PluginValue::str(account)),
            ]))
        }
        "clear_audit" => {
            let cleared = act_insp.clear_audit();
            Ok(PluginValue::map([("cleared", PluginValue::Int(cleared as i64))]))
        }
        other => Err(format!("unknown secure_store devtools action `{other}`")),
    })
}

/// Registers [`secure_store_devtools_plugin`] globally on the current UI thread for automatic
/// discovery by every live `DevToolsAgent`.
pub fn register_secure_store_devtools_plugin(inspector: impl Into<SecureStoreInspector>) {
    let inspector = inspector.into();
    register_global_devtools_plugin(SECURE_STORE_DEVTOOLS_PLUGIN_ID, move || {
        Box::new(secure_store_devtools_plugin(inspector.clone()))
    });
}
