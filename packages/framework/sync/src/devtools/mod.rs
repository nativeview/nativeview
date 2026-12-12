//! Opt-in NativeView DevTools plugin for [`crate::RoomHandle`] and [`crate::SyncClient`]
//! (`devtools` feature).
//!
//! Exposes a live interactive NativeView tab (`id = "nv.sync"`, title `"Sync & CRDT"`, category
//! `"state"`) displaying room connection/authority state, active peers & presence, CRDT document
//! slots (LWW registers, RGA lists, OR-Sets, PN/G-Counters), and a bounded op/conflict log,
//! alongside structured headless `snapshot()` and `invoke()` actions for `nv debug plugin` and
//! `nv mcp`.

mod inspect;
mod ui;

use nativeview_engine::devtools::{
    register_global_devtools_plugin, DevToolsPluginMeta, PluginActionDesc, PluginParamDesc,
    PluginValue,
};
use nativeview_view::devtools::ViewDevToolsPlugin;

pub use inspect::{SyncDevToolsLog, SyncDevToolsTarget, SyncLogEntry, SyncLogKind};
use inspect::{CrdtEntrySnapshot, PeerSnapshot, SyncSnapshot};

/// Stable DevTools plugin identifier for the Sync & CRDT inspector.
pub const SYNC_DEVTOOLS_PLUGIN_ID: &str = "nv.sync";

fn arg_str<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a str> {
    args.iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| v.as_str())
}

fn sync_plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: SYNC_DEVTOOLS_PLUGIN_ID.to_owned(),
        title: "Sync & CRDT".to_owned(),
        category: "state".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "get_state".to_owned(),
                description: "Return room connection, authority, outbox, and peer count summary"
                    .to_owned(),
                params: vec![],
            },
            PluginActionDesc {
                name: "list_entries".to_owned(),
                description: "List CRDT document slots with kind, version, and current value/length"
                    .to_owned(),
                params: vec![PluginParamDesc {
                    name: "kind".to_owned(),
                    kind: "string".to_owned(),
                    required: false,
                    description:
                        "Optional slot kind filter (lww, rga_list, or_set, pn_counter, g_counter)"
                            .to_owned(),
                }],
            },
            PluginActionDesc {
                name: "list_peers".to_owned(),
                description: "List active peers and presence cursor/metadata snapshots".to_owned(),
                params: vec![],
            },
            PluginActionDesc {
                name: "clear_log".to_owned(),
                description: "Clear recorded op/conflict log entries and client rejections"
                    .to_owned(),
                params: vec![],
            },
            PluginActionDesc {
                name: "flush".to_owned(),
                description: "Flush local deltas and enqueue an anti-entropy SyncDigest probe"
                    .to_owned(),
                params: vec![],
            },
        ],
    }
}

fn state_summary_value(snap: &SyncSnapshot) -> PluginValue {
    PluginValue::map([
        ("room_id", PluginValue::str(snap.room_id.clone())),
        ("local_peer_id", PluginValue::Int(snap.local_peer_id as i64)),
        ("status", PluginValue::str(snap.status)),
        ("authority_mode", PluginValue::str(snap.authority_mode)),
        ("room_epoch", PluginValue::Int(i64::from(snap.room_epoch))),
        ("dirty_slots", PluginValue::Int(snap.dirty_slots as i64)),
        ("pending_outbox", PluginValue::Int(snap.pending_outbox as i64)),
        ("pending_acks", PluginValue::Int(snap.pending_acks as i64)),
        ("active_peers", PluginValue::Int(snap.peers.len() as i64)),
        ("slot_count", PluginValue::Int(snap.entries.len() as i64)),
        ("rejection_count", PluginValue::Int(snap.rejections.len() as i64)),
        ("log_count", PluginValue::Int(snap.log.len() as i64)),
    ])
}

fn peer_to_value(p: &PeerSnapshot) -> PluginValue {
    let cursor = match p.cursor_coords() {
        Some((x, y)) => PluginValue::map([
            ("x", PluginValue::Float(f64::from(x))),
            ("y", PluginValue::Float(f64::from(y))),
        ]),
        None => PluginValue::Null,
    };
    PluginValue::map([
        ("peer_id", PluginValue::Int(p.peer_id as i64)),
        ("is_self", PluginValue::Bool(p.is_self)),
        ("seq", PluginValue::Int(i64::from(p.seq))),
        ("last_seen_ms", PluginValue::Int(p.last_seen_ms as i64)),
        ("cursor", cursor),
        ("meta_bytes", PluginValue::Int(p.meta_bytes as i64)),
        ("meta_preview", PluginValue::str(p.meta_preview.clone())),
    ])
}

fn entry_to_value(e: &CrdtEntrySnapshot) -> PluginValue {
    PluginValue::map([
        ("slot_id", PluginValue::Int(i64::from(e.slot_id))),
        ("key", PluginValue::str(e.key_hex.clone())),
        ("label", PluginValue::str(e.label.clone())),
        ("kind", PluginValue::str(e.kind)),
        ("data_version", PluginValue::Int(i64::from(e.data_version))),
        ("dirty", PluginValue::Bool(e.dirty)),
        ("has_value", PluginValue::Bool(e.has_value)),
        (
            "subscriber_count",
            PluginValue::Int(i64::from(e.subscriber_count)),
        ),
        ("value", PluginValue::str(e.value_summary.clone())),
        (
            "length",
            e.item_len
                .map_or(PluginValue::Null, |n| PluginValue::Int(n as i64)),
        ),
    ])
}

fn snapshot_to_plugin_value(snap: &SyncSnapshot) -> PluginValue {
    let peers: Vec<PluginValue> = snap.peers.iter().map(peer_to_value).collect();
    let entries: Vec<PluginValue> = snap.entries.iter().map(entry_to_value).collect();
    let rejections: Vec<PluginValue> = snap
        .rejections
        .iter()
        .map(|r| {
            PluginValue::map([
                ("op_peer", PluginValue::Int(r.op_peer as i64)),
                ("op_seq", PluginValue::Int(r.op_seq as i64)),
                ("reason", PluginValue::str(r.reason)),
                ("detail", PluginValue::str(r.detail.clone())),
            ])
        })
        .collect();
    let logs: Vec<PluginValue> = snap
        .log
        .iter()
        .map(|l| {
            PluginValue::map([
                ("seq", PluginValue::Int(l.seq as i64)),
                ("kind", PluginValue::str(l.kind.as_str())),
                ("summary", PluginValue::str(l.summary.clone())),
                ("detail", PluginValue::str(l.detail.clone())),
            ])
        })
        .collect();
    PluginValue::map([
        ("state", state_summary_value(snap)),
        ("peers", PluginValue::List(peers)),
        ("entries", PluginValue::List(entries)),
        ("rejections", PluginValue::List(rejections)),
        ("log", PluginValue::List(logs)),
    ])
}

/// Creates a runtime NativeView DevTools plugin (`id = "nv.sync"`) inspecting `target` with a
/// fresh default [`SyncDevToolsLog`].
///
/// Accepts [`crate::RoomHandle`] or `Arc<Mutex<crate::SyncClient>>`.
pub fn sync_devtools_plugin(target: impl Into<SyncDevToolsTarget>) -> ViewDevToolsPlugin {
    sync_devtools_plugin_with_log(target, SyncDevToolsLog::default())
}

/// Creates a runtime NativeView DevTools plugin (`id = "nv.sync"`) inspecting `target` paired
/// with a shared [`SyncDevToolsLog`] for recording application-level ops, conflicts, and
/// human-readable [`crate::StateKey`] names.
pub fn sync_devtools_plugin_with_log(
    target: impl Into<SyncDevToolsTarget>,
    log: SyncDevToolsLog,
) -> ViewDevToolsPlugin {
    let target = target.into();
    let ui_target = target.clone();
    let ui_log = log.clone();
    let snap_target = target.clone();
    let snap_log = log.clone();
    let act_target = target;
    let act_log = log;

    ViewDevToolsPlugin::new(sync_plugin_meta(), move |ctx| {
        ui::build_sync_view(ui_target.clone(), ui_log.clone(), ctx)
    })
    .with_snapshot(move |_ctx| {
        let snap = snap_target.capture_snapshot(&snap_log);
        snapshot_to_plugin_value(&snap)
    })
    .with_action_handler(move |action, args, _ctx| match action {
        "get_state" => {
            let snap = act_target.capture_snapshot(&act_log);
            Ok(state_summary_value(&snap))
        }
        "list_entries" => {
            let kind_filter = arg_str(args, "kind");
            let snap = act_target.capture_snapshot(&act_log);
            let entries: Vec<PluginValue> = snap
                .entries
                .iter()
                .filter(|e| kind_filter.is_none_or(|k| e.kind == k))
                .map(entry_to_value)
                .collect();
            Ok(PluginValue::map([
                ("count", PluginValue::Int(entries.len() as i64)),
                ("entries", PluginValue::List(entries)),
            ]))
        }
        "list_peers" => {
            let snap = act_target.capture_snapshot(&act_log);
            let peers: Vec<PluginValue> = snap.peers.iter().map(peer_to_value).collect();
            Ok(PluginValue::map([
                ("count", PluginValue::Int(peers.len() as i64)),
                ("peers", PluginValue::List(peers)),
            ]))
        }
        "clear_log" => {
            let (cleared_log, cleared_rej) = act_target.clear_logs(&act_log);
            Ok(PluginValue::map([
                ("cleared_log_entries", PluginValue::Int(cleared_log as i64)),
                ("cleared_rejections", PluginValue::Int(cleared_rej as i64)),
            ]))
        }
        "flush" => {
            let message = act_target.flush_or_resync(&act_log);
            let snap = act_target.capture_snapshot(&act_log);
            Ok(PluginValue::map([
                ("ok", PluginValue::Bool(true)),
                ("message", PluginValue::str(message)),
                ("pending_outbox", PluginValue::Int(snap.pending_outbox as i64)),
            ]))
        }
        other => Err(format!("unknown sync devtools action `{other}`")),
    })
}

/// Registers [`sync_devtools_plugin_with_log`] globally on the current UI thread for automatic
/// discovery by every live `DevToolsAgent`.
pub fn register_sync_devtools_plugin(
    target: impl Into<SyncDevToolsTarget>,
    log: SyncDevToolsLog,
) {
    let target = target.into();
    register_global_devtools_plugin(SYNC_DEVTOOLS_PLUGIN_ID, move || {
        Box::new(sync_devtools_plugin_with_log(target.clone(), log.clone()))
    });
}
