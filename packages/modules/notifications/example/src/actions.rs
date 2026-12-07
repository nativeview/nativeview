//! Direct-FFI notification action helpers shared by `NotificationsShowcaseApp` buttons.

use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_app::DirectHostHandle;
use nativeview_notifications::{
    DirectNotificationsClient, NotificationRequest, NotificationsAsyncBackend as _,
    NotificationsBackend as _,
};
use nativeview_reactive::{SharedSignal, SharedSignalHandle};

use crate::state::NotificationsSnapshot;

/// Resolves a live [`DirectNotificationsClient`] from `host` without subscribing.
pub fn resolve_notifications_client(host: &DirectHostHandle) -> Option<DirectNotificationsClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays valid until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectNotificationsClient::from_env(env, Arc::clone(host.local_async())) }
}

/// Records an `NvModStatus` error into `snap`.
pub fn record_status_error(
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    op_label: &str,
    status: NvModStatus,
) {
    snap.with_mut(|cur| {
        cur.last_op = op_label.to_owned();
        cur.last_error = Some(format!("{status:?}"));
    });
}

/// Records an unbound Direct-FFI host status into `snap`.
pub fn record_unbound(snap: &SharedSignalHandle<NotificationsSnapshot>, op_label: &str) {
    snap.with_mut(|cur| {
        cur.last_op = op_label.to_owned();
        cur.last_error = Some("Notifications Direct-FFI host not bound".to_owned());
    });
}

/// Queries permission synchronously via `check_permission`.
pub fn trigger_check_permission(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
) {
    let Some(client) = resolve_notifications_client(host) else {
        record_unbound(snap, "Check Permission");
        return;
    };
    match client.check_permission() {
        Ok(perm) => snap.with_mut(|cur| {
            cur.permission = perm;
            cur.last_op = "Checked Permission".to_owned();
            cur.last_error = None;
        }),
        Err(status) => record_status_error(snap, "Check Permission", status),
    }
}

/// Prompts for permission asynchronously via `request_permission`.
pub fn trigger_request_permission(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    shared: &SharedSignal<NotificationsSnapshot>,
) {
    let Some(client) = resolve_notifications_client(host) else {
        record_unbound(snap, "Request Permission");
        return;
    };
    let shared_cb = shared.clone();
    let _ = client.request_permission(Box::new(move |res| {
        shared_cb.with_mut(|cur| match res {
            Ok(perm) => {
                cur.permission = perm;
                cur.last_op = "Requested Permission".to_owned();
                cur.last_error = None;
            }
            Err(status) => {
                cur.last_op = "Request Permission".to_owned();
                cur.last_error = Some(format!("{status:?}"));
            }
        });
    }));
}

/// Schedules or shows `request` and updates tracked active IDs on success.
pub fn trigger_post_notification(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    request: NotificationRequest,
    op_label: &str,
) {
    let Some(client) = resolve_notifications_client(host) else {
        record_unbound(snap, op_label);
        return;
    };
    let id = request.id.clone();
    match client.schedule_or_show(request) {
        Ok(()) => snap.with_mut(|cur| {
            if !cur.active_ids.iter().any(|existing| existing == &id) {
                cur.active_ids.push(id.clone());
            }
            cur.delivered_count = cur.delivered_count.saturating_add(1);
            cur.last_delivered_id = Some(id);
            cur.last_op = op_label.to_owned();
            cur.last_error = None;
        }),
        Err(status) => record_status_error(snap, op_label, status),
    }
}

/// Cancels the most recently posted notification ID if one exists.
pub fn trigger_cancel_last(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
) {
    let Some(client) = resolve_notifications_client(host) else {
        record_unbound(snap, "Cancel Last");
        return;
    };
    let target = snap.with(|cur| {
        cur.last_delivered_id
            .clone()
            .or_else(|| cur.active_ids.last().cloned())
    });
    let Some(id) = target else {
        snap.with_mut(|cur| {
            cur.last_op = "Cancel Last (none)".to_owned();
            cur.last_error = None;
        });
        return;
    };
    match client.cancel_notification(&id) {
        Ok(()) => snap.with_mut(|cur| {
            cur.active_ids.retain(|existing| existing != &id);
            cur.last_delivered_id = cur.active_ids.last().cloned();
            cur.last_op = format!("Cancelled {id}");
            cur.last_error = None;
        }),
        Err(status) => record_status_error(snap, "Cancel Last", status),
    }
}

/// Cancels every active notification via `cancel_all`.
pub fn trigger_cancel_all(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
) {
    let Some(client) = resolve_notifications_client(host) else {
        record_unbound(snap, "Cancel All");
        return;
    };
    match client.cancel_all() {
        Ok(()) => snap.with_mut(|cur| {
            cur.active_ids.clear();
            cur.last_delivered_id = None;
            cur.last_op = "Cancelled All".to_owned();
            cur.last_error = None;
        }),
        Err(status) => record_status_error(snap, "Cancel All", status),
    }
}

/// Atomically drains pending click/dismiss events via `poll_events`.
pub fn trigger_poll_events(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
) {
    let Some(client) = resolve_notifications_client(host) else {
        record_unbound(snap, "Poll Events");
        return;
    };
    match client.poll_events() {
        Ok(events) => snap.with_mut(|cur| {
            for ev in &events {
                cur.active_ids.retain(|id| id != &ev.id);
            }
            cur.last_delivered_id = cur.active_ids.last().cloned();
            cur.polled_events = events;
            cur.last_op = "Polled Events".to_owned();
            cur.last_error = None;
        }),
        Err(status) => record_status_error(snap, "Poll Events", status),
    }
}
