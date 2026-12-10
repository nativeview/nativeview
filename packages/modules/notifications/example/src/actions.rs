//! Direct-FFI notification operations behind the `NotificationsShowcaseApp` buttons.

use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_app::DirectHostHandle;
use nativeview_notifications::{
    DirectNotificationsClient, ForegroundPresentation, NotificationRequest,
    NotificationsAsyncBackend as _, NotificationsBackend as _, PendingNotificationInfo,
    PushRegisterConfig,
};
use nativeview_reactive::{SharedSignal, SharedSignalHandle};

use crate::state::{
    NotificationsSnapshot, SHOWCASE_CHANNEL_ID, format_event_record, format_push_message,
    showcase_channel,
};

/// Resolves a live [`DirectNotificationsClient`] from `host` without subscribing.
pub fn resolve_notifications_client(host: &DirectHostHandle) -> Option<DirectNotificationsClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays valid until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectNotificationsClient::from_env(env, Arc::clone(host.local_async())) }
}

const UNBOUND: &str = "Notifications Direct-FFI host not bound";

fn record(cur: &mut NotificationsSnapshot, label: &str, result: Result<(), String>) {
    cur.last_op = label.to_owned();
    cur.last_error = result.err();
}

/// Runs `call` on the bound client and applies its result to the snapshot, recording `label` (or
/// the error status / an unbound host).
fn run<T>(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    label: &str,
    call: impl FnOnce(&DirectNotificationsClient) -> Result<T, NvModStatus>,
    apply: impl FnOnce(&mut NotificationsSnapshot, T),
) {
    let Some(client) = resolve_notifications_client(host) else {
        snap.with_mut(|cur| record(cur, label, Err(UNBOUND.to_owned())));
        return;
    };
    let result = call(&client);
    snap.with_mut(|cur| match result {
        Ok(value) => {
            apply(cur, value);
            record(cur, label, Ok(()));
        }
        Err(status) => record(cur, label, Err(format!("{status:?}"))),
    });
}

/// One list + drain pass: every part that succeeded is applied, the first failure is reported.
struct Synced {
    pending: Option<Vec<PendingNotificationInfo>>,
    delivered: Option<Vec<String>>,
    /// Drained events then push messages, oldest first.
    rows: Vec<String>,
    error: Option<NvModStatus>,
}

/// `Ok(value)`, or the type's empty value when the host does not support the query
/// (`Unsupported`); any other failure is recorded in `error` and yields `None`.
fn optional<T: Default>(
    result: Result<T, NvModStatus>,
    error: &mut Option<NvModStatus>,
) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(NvModStatus::Unsupported) => Some(T::default()),
        Err(status) => {
            error.get_or_insert(status);
            None
        }
    }
}

/// Reads the pending and delivered lists, then drains queued events and push messages. The lists
/// are read first, so a failing list query never loses records the drain already consumed.
fn sync_lists(client: &DirectNotificationsClient) -> Synced {
    let mut error = None;
    let pending = optional(client.list_pending(), &mut error);
    let delivered = optional(client.list_delivered(), &mut error);
    let mut rows = Vec::new();
    if let Some(events) = optional(client.poll_events(), &mut error) {
        rows.extend(events.iter().map(format_event_record));
    }
    if let Some(pushes) = optional(client.poll_push_messages(), &mut error) {
        rows.extend(pushes.iter().map(format_push_message));
    }
    Synced {
        pending,
        delivered,
        rows,
        error,
    }
}

/// Runs `call`, then reloads the lists and drains events through the same client. Drained events
/// and successful list reads are applied even when `call` or another query failed; `apply` may
/// report a partial failure of its own.
fn run_and_sync<T>(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    label: &str,
    call: impl FnOnce(&DirectNotificationsClient) -> Result<T, NvModStatus>,
    apply: impl FnOnce(&mut NotificationsSnapshot, T) -> Option<NvModStatus>,
) {
    let Some(client) = resolve_notifications_client(host) else {
        snap.with_mut(|cur| record(cur, label, Err(UNBOUND.to_owned())));
        return;
    };
    let value = call(&client);
    let synced = sync_lists(&client);
    snap.with_mut(|cur| {
        let mut error = match value {
            Ok(value) => apply(cur, value),
            Err(status) => Some(status),
        };
        if let Some(pending) = synced.pending {
            cur.pending = pending;
        }
        if let Some(delivered) = synced.delivered {
            cur.delivered = delivered;
        }
        cur.log(synced.rows);
        error = error.or(synced.error);
        record(
            cur,
            label,
            error.map_or(Ok(()), |status| Err(format!("{status:?}"))),
        );
    });
}

/// Loads capabilities, permission, and the push registration (each applied independently), then
/// syncs lists and events.
pub fn trigger_refresh(host: &DirectHostHandle, snap: &SharedSignalHandle<NotificationsSnapshot>) {
    run_and_sync(
        host,
        snap,
        "Refreshed",
        |client| {
            Ok((
                client.capabilities(),
                client.check_permission(),
                client.current_push_registration(),
            ))
        },
        |cur, (caps, permission, registration)| {
            let mut error = None;
            if let Ok(caps) = caps.map_err(|st| error.get_or_insert(st)) {
                cur.capabilities = Some(caps);
            }
            if let Ok(permission) = permission.map_err(|st| error.get_or_insert(st)) {
                cur.permission = permission;
            }
            if let Some(registration) = optional(registration, &mut error) {
                cur.registration = registration;
            }
            error
        },
    );
}

/// Drains queued interaction events and push messages and reloads the lists.
pub fn trigger_poll(host: &DirectHostHandle, snap: &SharedSignalHandle<NotificationsSnapshot>) {
    run_and_sync(host, snap, "Polled events", |_| Ok(()), |_, ()| None);
}

/// Prompts for permission asynchronously.
pub fn trigger_request_permission(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    shared: &SharedSignal<NotificationsSnapshot>,
) {
    let Some(client) = resolve_notifications_client(host) else {
        run(host, snap, "Request permission", |_| Ok(()), |_, ()| {});
        return;
    };
    let shared = shared.clone();
    let _ = client.request_permission(Box::new(move |res| {
        shared.with_mut(|cur| {
            let outcome = res
                .map(|perm| cur.permission = perm)
                .map_err(|st| format!("{st:?}"));
            record(cur, "Requested permission", outcome);
        });
    }));
}

/// Shows or schedules `request`.
pub fn trigger_post(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    request: NotificationRequest,
) {
    let label = if request.trigger.is_some() {
        format!("Scheduled {}", request.id)
    } else {
        format!("Sent {}", request.id)
    };
    let badge = request.badge;
    run_and_sync(
        host,
        snap,
        &label,
        move |client| client.schedule_or_show(request),
        move |cur, ()| {
            if badge.is_some() {
                cur.badge = badge;
            }
            None
        },
    );
}

pub fn trigger_cancel(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    id: &str,
) {
    run_and_sync(
        host,
        snap,
        &format!("Cancelled {id}"),
        |client| client.cancel_notification(id),
        |_, ()| None,
    );
}

pub fn trigger_cancel_all(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
) {
    run_and_sync(
        host,
        snap,
        "Cancelled all",
        |client| client.cancel_all(),
        |_, ()| None,
    );
}

pub fn trigger_upsert_channel(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
) {
    run(
        host,
        snap,
        &format!("Created channel {SHOWCASE_CHANNEL_ID}"),
        |client| client.upsert_channel(showcase_channel()),
        |cur, ()| cur.channel_created = true,
    );
}

pub fn trigger_delete_channel(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
) {
    run(
        host,
        snap,
        &format!("Deleted channel {SHOWCASE_CHANNEL_ID}"),
        |client| client.delete_channel(SHOWCASE_CHANNEL_ID),
        |cur, ()| cur.channel_created = false,
    );
}

pub fn trigger_badge(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    count: Option<u32>,
) {
    let label = count.map_or_else(|| "Cleared badge".to_owned(), |n| format!("Badge {n}"));
    run(
        host,
        snap,
        &label,
        |client| client.set_badge_count(count),
        |cur, ()| cur.badge = count,
    );
}

pub fn trigger_presentation(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    policy: ForegroundPresentation,
) {
    run(
        host,
        snap,
        "Updated foreground presentation",
        |client| client.set_foreground_presentation(policy),
        |cur, ()| cur.presentation = policy,
    );
}

pub fn trigger_register_push(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    shared: &SharedSignal<NotificationsSnapshot>,
) {
    let Some(client) = resolve_notifications_client(host) else {
        run(host, snap, "Register push", |_| Ok(()), |_, ()| {});
        return;
    };
    let shared = shared.clone();
    let _ = client.register_push(
        PushRegisterConfig::default(),
        Box::new(move |res| {
            shared.with_mut(|cur| {
                let outcome = res
                    .map(|reg| cur.registration = Some(reg))
                    .map_err(|st| format!("{st:?}"));
                record(cur, "Registered for push", outcome);
            });
        }),
    );
}

pub fn trigger_unregister_push(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    shared: &SharedSignal<NotificationsSnapshot>,
) {
    let Some(client) = resolve_notifications_client(host) else {
        run(host, snap, "Unregister push", |_| Ok(()), |_, ()| {});
        return;
    };
    let shared = shared.clone();
    let _ = client.unregister_push(Box::new(move |res| {
        shared.with_mut(|cur| {
            let outcome = res
                .map(|()| cur.registration = None)
                .map_err(|st| format!("{st:?}"));
            record(cur, "Unregistered from push", outcome);
        });
    }));
}
