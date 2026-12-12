//! Opt-in NativeView DevTools simulator plugin for `nativeview-notifications` (`nv.notifications`).

use std::sync::{Arc, Mutex};

use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginParamDesc, PluginValue,
    register_global_devtools_plugin,
};
use nativeview_reactive::LocalSignal;
use nativeview_view::devtools::ViewDevToolsPlugin;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
};
use nativeview_view::{AnyView, IntoAnyView, Match, Node};

use crate::{
    MemoryNotifications, NotificationPermission, NotificationRequest, NotificationsBackend,
    PushMessageRecord,
};

/// Stable DevTools plugin identifier for notifications simulation.
pub const NOTIFICATIONS_PLUGIN_ID: &str = "nv.notifications";

const MAX_LOG: usize = 64;

#[derive(Default)]
struct SimulatorLog {
    seq: u64,
    events: Vec<String>,
}

impl SimulatorLog {
    fn push(&mut self, entry: String) {
        if self.events.len() >= MAX_LOG {
            let _ = self.events.remove(0);
        }
        self.events.push(entry);
    }

    fn next_id(&mut self, prefix: &str) -> String {
        self.seq = self.seq.wrapping_add(1);
        format!("{prefix}-{}", self.seq)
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

fn perm_label(perm: NotificationPermission) -> &'static str {
    match perm {
        NotificationPermission::Granted => "Granted",
        NotificationPermission::Denied => "Denied",
        NotificationPermission::NotDetermined => "NotDetermined",
        NotificationPermission::Provisional => "Provisional",
    }
}

fn parse_perm(raw: &str) -> Result<NotificationPermission, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "granted" => Ok(NotificationPermission::Granted),
        "denied" => Ok(NotificationPermission::Denied),
        "not_determined" | "notdetermined" | "undetermined" => {
            Ok(NotificationPermission::NotDetermined)
        }
        "provisional" => Ok(NotificationPermission::Provisional),
        other => Err(format!(
            "invalid permission `{other}` (expected granted|denied|not_determined|provisional)"
        )),
    }
}

fn next_perm(perm: NotificationPermission) -> NotificationPermission {
    match perm {
        NotificationPermission::NotDetermined => NotificationPermission::Granted,
        NotificationPermission::Granted => NotificationPermission::Denied,
        NotificationPermission::Denied | NotificationPermission::Provisional => {
            NotificationPermission::NotDetermined
        }
    }
}

fn fire_push_inner(
    backend: &MemoryNotifications,
    log: &Mutex<SimulatorLog>,
    title: &str,
    body: &str,
    deep_link: Option<&str>,
) -> Result<String, String> {
    let id = log.lock().unwrap_or_else(|e| e.into_inner()).next_id("push");
    let msg = PushMessageRecord {
        id: id.clone(),
        title: Some(title.to_owned()),
        body: Some(body.to_owned()),
        url: deep_link.map(str::to_owned),
        silent: false,
        data: Vec::new(),
        received_unix_ms: 0,
    };
    backend
        .simulate_push_received(msg)
        .map_err(|st| format!("simulate_push_received failed: {st:?}"))?;
    let mut req = NotificationRequest::new(id.clone(), title).body(body);
    if let Some(url) = deep_link {
        req = req.url(url);
    }
    let delivered = backend.schedule_or_show(req).is_ok();
    let suffix = deep_link.map(|u| format!(" -> {u}")).unwrap_or_default();
    log.lock().unwrap_or_else(|e| e.into_inner()).push(format!(
        "push[{id}] {title}: {body}{suffix}{}",
        if delivered { "" } else { " (blocked)" }
    ));
    Ok(id)
}

fn fire_local_inner(
    backend: &MemoryNotifications,
    log: &Mutex<SimulatorLog>,
    title: &str,
    body: &str,
) -> Result<String, String> {
    let id = log.lock().unwrap_or_else(|e| e.into_inner()).next_id("local");
    let req = NotificationRequest::new(id.clone(), title).body(body);
    backend
        .schedule_or_show(req)
        .map_err(|st| format!("schedule_or_show failed: {st:?}"))?;
    log.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(format!("local[{id}] {title}: {body}"));
    Ok(id)
}

fn simulate_tap_inner(
    backend: &MemoryNotifications,
    log: &Mutex<SimulatorLog>,
    id: &str,
) -> Result<(), String> {
    backend
        .simulate_click(id, None)
        .map_err(|st| format!("simulate_click failed: {st:?}"))?;
    log.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(format!("tap[{id}]"));
    Ok(())
}

fn build_snapshot(backend: &MemoryNotifications, log: &Mutex<SimulatorLog>) -> PluginValue {
    let perm = backend
        .check_permission()
        .unwrap_or(NotificationPermission::NotDetermined);
    let active = backend.active_notifications();
    let pending = backend.pending_notifications();
    let events = log.lock().unwrap_or_else(|e| e.into_inner()).events.clone();
    PluginValue::map([
        ("permission", PluginValue::str(perm_label(perm))),
        (
            "badge_count",
            backend
                .badge_count()
                .map(|b| PluginValue::Int(i64::from(b)))
                .unwrap_or(PluginValue::Null),
        ),
        ("active_count", PluginValue::Int(active.len() as i64)),
        ("pending_count", PluginValue::Int(pending.len() as i64)),
        (
            "active",
            PluginValue::list(active.iter().map(|n| {
                PluginValue::map([
                    ("id", PluginValue::str(&n.id)),
                    ("title", PluginValue::str(&n.title)),
                    ("body", PluginValue::str(&n.body)),
                    (
                        "url",
                        n.url.as_deref().map(PluginValue::str).unwrap_or(PluginValue::Null),
                    ),
                ])
            })),
        ),
        (
            "pending",
            PluginValue::list(pending.iter().map(|n| {
                PluginValue::map([
                    ("id", PluginValue::str(&n.id)),
                    ("title", PluginValue::str(&n.title)),
                ])
            })),
        ),
        (
            "events",
            PluginValue::list(events.into_iter().map(PluginValue::str)),
        ),
    ])
}

/// Builds the interactive NativeView DevTools plugin (`nv.notifications`) backed by `backend`.
pub fn notifications_devtools_plugin(backend: Arc<MemoryNotifications>) -> ViewDevToolsPlugin {
    let log = Arc::new(Mutex::new(SimulatorLog::default()));
    let meta = DevToolsPluginMeta {
        id: NOTIFICATIONS_PLUGIN_ID.to_owned(),
        title: "Notifications".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "fire_push".into(),
                description: "Simulate an inbound remote push notification".into(),
                params: vec![
                    param("title", "string", true, "Notification title"),
                    param("body", "string", true, "Notification body"),
                    param("deep_link", "string", false, "Optional deep-link URL"),
                ],
            },
            PluginActionDesc {
                name: "simulate_tap".into(),
                description: "Simulate tapping a delivered notification by id".into(),
                params: vec![param("id", "string", true, "Notification id to tap")],
            },
            PluginActionDesc {
                name: "set_permission".into(),
                description: "Set simulated OS notification permission state".into(),
                params: vec![param(
                    "state",
                    "string",
                    true,
                    "granted|denied|not_determined|provisional",
                )],
            },
            PluginActionDesc {
                name: "clear_all".into(),
                description: "Cancel all notifications and clear the event log".into(),
                params: vec![],
            },
        ],
    };

    let (b_ui, l_ui) = (Arc::clone(&backend), Arc::clone(&log));
    let (b_snap, l_snap) = (Arc::clone(&backend), Arc::clone(&log));
    let (b_act, l_act) = (Arc::clone(&backend), Arc::clone(&log));

    ViewDevToolsPlugin::new(meta, move |ctx| {
        let rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();
        let bump = move || rev.set(rev.get().wrapping_add(1));

        let (b1, l1) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let (b2, l2) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let (b3, l3) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let (b4, l4) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let (b5, l5) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let (b_body, l_body) = (Arc::clone(&b_ui), Arc::clone(&l_ui));

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_button("nv-notif-fire-push", "Fire Push", pal, move || {
                    let _ = fire_push_inner(
                        &b1,
                        &l1,
                        "Simulated Push",
                        "New remote message received",
                        Some("nv://notifications/push"),
                    );
                    bump();
                }),
                dt_button("nv-notif-fire-local", "Fire Local", pal, move || {
                    let _ = fire_local_inner(&b2, &l2, "Local Reminder", "Scheduled local alert");
                    bump();
                }),
                dt_button("nv-notif-sim-tap", "Simulate Tap", pal, move || {
                    if let Some(first) = b3.active_notifications().first() {
                        let _ = simulate_tap_inner(&b3, &l3, &first.id);
                    }
                    bump();
                }),
                dt_button("nv-notif-toggle-perm", "Toggle Permission", pal, move || {
                    let cur = b4
                        .check_permission()
                        .unwrap_or(NotificationPermission::NotDetermined);
                    let next = next_perm(cur);
                    b4.set_permission(next);
                    l4.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(format!("permission -> {}", perm_label(next)));
                    bump();
                }),
                dt_button("nv-notif-clear-all", "Clear All", pal, move || {
                    let _ = b5.cancel_all();
                    b5.clear_history();
                    l5.lock().unwrap_or_else(|e| e.into_inner()).events.clear();
                    bump();
                }),
            ],
        )
        .into_any_view();

        let body = Match::new(
            move || (ctx.refresh_tick.get(), rev.get()),
            move |_: &(u64, u64)| {
                let p = pal();
                let perm = b_body
                    .check_permission()
                    .unwrap_or(NotificationPermission::NotDetermined);
                let (fg, bg) = match perm {
                    NotificationPermission::Granted => (p.success, p.success_bg),
                    NotificationPermission::Denied => (p.error, p.error_bg),
                    _ => (p.warn, p.warn_bg),
                };
                let active = b_body.active_notifications();
                let pending = b_body.pending_notifications();
                let events = l_body.lock().unwrap_or_else(|e| e.into_inner()).events.clone();

                let mut queue_rows: Vec<AnyView> = active
                    .iter()
                    .map(|n| dt_kv(format!("delivered:{}", n.id), n.title.clone(), pal))
                    .chain(
                        pending
                            .iter()
                            .map(|n| dt_kv(format!("pending:{}", n.id), n.title.clone(), pal)),
                    )
                    .collect();
                if queue_rows.is_empty() {
                    queue_rows.push(dt_empty("No pending or delivered notifications.", pal));
                }
                let event_rows: Vec<AnyView> = if events.is_empty() {
                    vec![dt_empty("No notification events recorded yet.", pal)]
                } else {
                    events
                        .iter()
                        .rev()
                        .take(12)
                        .enumerate()
                        .map(|(i, e)| dt_kv(format!("#{}", events.len() - i), e.clone(), pal))
                        .collect()
                };

                Node::new()
                    .child(
                        dt_section(
                            "Permission & Status",
                            pal,
                            vec![
                                dt_badge(perm_label(perm), fg, bg),
                                dt_kv("Delivered", active.len().to_string(), pal),
                                dt_kv("Pending", pending.len().to_string(), pal),
                            ],
                        )
                        .into_any_view(),
                    )
                    .child(dt_section("Pending & Delivered", pal, queue_rows).into_any_view())
                    .child(dt_section("Recent Events", pal, event_rows).into_any_view())
                    .into_any_view()
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_snapshot(move |_| build_snapshot(&b_snap, &l_snap))
    .with_action_handler(move |action, args, _| {
        let arg = |k: &str| args.iter().find(|(n, _)| n == k).and_then(|(_, v)| v.as_str());
        match action {
            "fire_push" => {
                let title = arg("title").ok_or("missing required argument `title`")?;
                let body = arg("body").ok_or("missing required argument `body`")?;
                let id = fire_push_inner(&b_act, &l_act, title, body, arg("deep_link"))?;
                Ok(PluginValue::map([("id", PluginValue::str(id))]))
            }
            "simulate_tap" => {
                let id = arg("id").ok_or("missing required argument `id`")?;
                simulate_tap_inner(&b_act, &l_act, id)?;
                Ok(PluginValue::map([("tapped", PluginValue::str(id))]))
            }
            "set_permission" => {
                let perm = parse_perm(arg("state").ok_or("missing required argument `state`")?)?;
                b_act.set_permission(perm);
                l_act
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(format!("permission -> {}", perm_label(perm)));
                Ok(PluginValue::map([("permission", PluginValue::str(perm_label(perm)))]))
            }
            "clear_all" => {
                let _ = b_act.cancel_all();
                b_act.clear_history();
                l_act.lock().unwrap_or_else(|e| e.into_inner()).events.clear();
                Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
            }
            other => Err(format!("unknown notifications action `{other}`")),
        }
    })
}

/// Registers the `nv.notifications` DevTools plugin globally on the current UI thread.
pub fn register_notifications_devtools(backend: Arc<MemoryNotifications>) {
    register_global_devtools_plugin(NOTIFICATIONS_PLUGIN_ID, move || {
        Box::new(notifications_devtools_plugin(Arc::clone(&backend)))
    });
}

#[cfg(test)]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_engine::devtools::{DevToolsPlugin, PluginInspectContext, PluginValue};
    use nativeview_store::NodeStore;
    use nativeview_view::devtools::PluginTestHost;

    use super::*;

    #[test]
    fn notifications_plugin_headless_actions_and_nv02_roundtrip() {
        let backend = Arc::new(MemoryNotifications::with_permission(
            NotificationPermission::Granted,
        ));
        let mut plugin = notifications_devtools_plugin(Arc::clone(&backend));
        assert_eq!(plugin.meta().id, NOTIFICATIONS_PLUGIN_ID);

        let store = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        let pushed = plugin
            .invoke(
                "fire_push",
                &[
                    ("title".into(), PluginValue::str("Order Ready")),
                    ("body".into(), PluginValue::str("Pickup at counter 3")),
                    ("deep_link".into(), PluginValue::str("nv://orders/42")),
                ],
                &pctx,
            )
            .expect("fire_push");
        let id = pushed.get("id").and_then(PluginValue::as_str).unwrap().to_owned();
        assert_eq!(
            plugin.snapshot(&pctx).get("active_count").and_then(PluginValue::as_i64),
            Some(1)
        );
        plugin
            .invoke("simulate_tap", &[("id".into(), PluginValue::str(&id))], &pctx)
            .expect("simulate_tap");
        assert_eq!(backend.poll_events().unwrap().len(), 1);
        plugin
            .invoke("set_permission", &[("state".into(), PluginValue::str("denied"))], &pctx)
            .expect("set_permission");
        plugin.invoke("clear_all", &[], &pctx).expect("clear_all");

        let mut host = PluginTestHost::mount(&mut plugin, &pctx);
        host.press("nv-notif-toggle-perm", &mut plugin, &pctx);
        assert_eq!(backend.check_permission().unwrap(), NotificationPermission::NotDetermined);
        assert!(host.has_text("NotDetermined"));
    }
}
