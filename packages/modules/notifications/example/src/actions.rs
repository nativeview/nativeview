//! Direct-FFI notification operations behind the `NotificationsShowcaseApp` buttons.

use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_app::DirectHostHandle;
use nativeview_notifications::{
    DirectNotificationsClient, ForegroundPresentation, NotificationRequest,
    NotificationsAsyncBackend as _, NotificationsBackend as _, PushRegisterConfig,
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
        snap.with_mut(|cur| {
            record(
                cur,
                label,
                Err("Notifications Direct-FFI host not bound".to_owned()),
            );
        });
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

/// Reloads the pending and delivered lists and drains queued events and push messages into the log.
fn sync_lists(
    client: &DirectNotificationsClient,
    cur: &mut NotificationsSnapshot,
) -> Result<(), NvModStatus> {
    let events = client.poll_events()?;
    let pushes = client.poll_push_messages()?;
    cur.log(events.iter().map(format_event_record));
    cur.log(pushes.iter().map(format_push_message));
    cur.pending = client.list_pending()?;
    cur.delivered = client.list_delivered()?;
    Ok(())
}

/// Like [`run`], then reloads the lists and drains events through the same client.
fn run_and_sync<T>(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<NotificationsSnapshot>,
    label: &str,
    call: impl FnOnce(&DirectNotificationsClient) -> Result<T, NvModStatus>,
    apply: impl FnOnce(&mut NotificationsSnapshot, T),
) {
    run(
        host,
        snap,
        label,
        |client| {
            let value = call(client)?;
            let mut synced = NotificationsSnapshot::default();
            sync_lists(client, &mut synced)?;
            Ok((value, synced))
        },
        |cur, (value, synced)| {
            apply(cur, value);
            cur.pending = synced.pending;
            cur.delivered = synced.delivered;
            cur.log(synced.event_log.into_iter().rev());
        },
    );
}

/// Loads capabilities, permission, and the push registration, then syncs lists and events.
pub fn trigger_refresh(host: &DirectHostHandle, snap: &SharedSignalHandle<NotificationsSnapshot>) {
    run_and_sync(
        host,
        snap,
        "Refreshed",
        |client| {
            let caps = client.capabilities()?;
            let permission = client.check_permission()?;
            let registration = client.current_push_registration()?;
            Ok((caps, permission, registration))
        },
        |cur, (caps, permission, registration)| {
            cur.capabilities = Some(caps);
            cur.permission = permission;
            cur.registration = registration;
        },
    );
}

/// Drains queued interaction events and push messages and reloads the lists.
pub fn trigger_poll(host: &DirectHostHandle, snap: &SharedSignalHandle<NotificationsSnapshot>) {
    run_and_sync(host, snap, "Polled events", |_| Ok(()), |_, ()| {});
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
        |_, ()| {},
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
        |_, ()| {},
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
