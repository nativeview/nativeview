//! C-ABI callbacks and async completion tracking for the Apple notifications core.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use nativeview_abi::NvModStatus;

use super::super::with_inner;
use super::check;
use super::ffi::{RawDataEntry, RawEvent, RawPending, RawPushMessage, RawStr};
use crate::spec::{
    NotificationDataEntry, NotificationEventKind, NotificationEventRecord, NotificationPermission,
    PendingNotificationInfo, PushMessageRecord, PushRegistration, PushTransportKind,
};
use crate::MAX_NOTIFICATION_ACTIONS;

const NO_ACTION_INDEX: u32 = u32::MAX;

/// # Safety
/// `data..data+count` must be readable entries for the duration of the call.
unsafe fn decode_data(data: *const RawDataEntry, count: usize) -> Vec<NotificationDataEntry> {
    if data.is_null() {
        return Vec::new();
    }
    // SAFETY: guaranteed by the caller.
    let entries = unsafe { std::slice::from_raw_parts(data, count) };
    entries
        .iter()
        // SAFETY: entry slices are borrowed for the callback duration.
        .filter_map(|e| unsafe {
            Some(crate::data_entry(
                e.key.to_string()?,
                e.value.to_string().unwrap_or_default(),
            ))
        })
        .filter(|e| crate::validate_notification_data(std::slice::from_ref(e)).is_ok())
        .collect()
}

pub(super) unsafe extern "C" fn on_event(ctx: *mut c_void, ev: *const RawEvent) {
    if ev.is_null() {
        return;
    }
    with_inner(ctx, |inner| {
        // SAFETY: `ev` is non-null and its slices are valid for this synchronous callback.
        let ev = unsafe { &*ev };
        // SAFETY: `ev.id` is valid for this synchronous callback.
        let id = unsafe { ev.id.to_string() };
        let (Some(kind), Some(id)) = (NotificationEventKind::from_repr(ev.kind), id) else {
            return;
        };
        let dismissed = kind == NotificationEventKind::Dismissed;
        let mut record = NotificationEventRecord {
            kind,
            id,
            action_id: None,
            action_index: None,
            reply_text: None,
            url: None,
            data: Vec::new(),
            is_remote: ev.is_remote != 0,
            foreground: ev.foreground != 0,
        };
        if !dismissed {
            // SAFETY: slices valid for the callback duration.
            unsafe {
                record.action_id = ev
                    .action_id
                    .to_string()
                    .filter(|a| crate::validate_notification_action_id(a).is_ok());
                record.url = ev
                    .url
                    .to_string()
                    .filter(|u| crate::validate_notification_url(u).is_ok());
                record.data = decode_data(ev.data, ev.data_count);
                if kind == NotificationEventKind::Replied {
                    record.reply_text = Some(ev.reply_text.to_string().unwrap_or_default());
                }
            }
            record.action_index = (ev.action_index != NO_ACTION_INDEX
                && (ev.action_index as usize) < MAX_NOTIFICATION_ACTIONS)
                .then_some(ev.action_index);
        }
        inner.on_os_event_record(record);
    });
}

pub(super) unsafe extern "C" fn on_push_token(ctx: *mut c_void, token: RawStr, sandbox: u8) {
    with_inner(ctx, |inner| {
        // SAFETY: `token` is valid for this synchronous callback.
        if let Some(token) = unsafe { token.to_string() }.filter(|t| !t.is_empty()) {
            inner.on_push_token_changed(apns_registration(token, sandbox));
        }
    });
}

pub(super) unsafe extern "C" fn on_push_message(ctx: *mut c_void, msg: *const RawPushMessage) {
    if msg.is_null() {
        return;
    }
    with_inner(ctx, |inner| {
        // SAFETY: `msg` is non-null and its slices are valid for this synchronous callback.
        let msg = unsafe { &*msg };
        // SAFETY: `msg.id` is valid for this synchronous callback.
        let Some(id) = (unsafe { msg.id.to_string() }) else {
            return;
        };
        // SAFETY: as above.
        inner.on_push_message(unsafe {
            PushMessageRecord {
                id,
                title: msg.title.to_string(),
                body: msg.body.to_string(),
                url: msg
                    .url
                    .to_string()
                    .filter(|u| crate::validate_notification_url(u).is_ok()),
                silent: msg.silent != 0,
                data: decode_data(msg.data, msg.data_count),
                received_unix_ms: msg.received_unix_ms,
            }
        });
    });
}

fn apns_registration(token: String, sandbox: u8) -> PushRegistration {
    PushRegistration {
        transport: PushTransportKind::Apns,
        token,
        web_push_p256dh: None,
        web_push_auth: None,
        sandbox: sandbox != 0,
    }
}

/// One pending async completion; `cancelled` suppresses delivery after `cancel`/drop.
pub(super) struct Pending<T> {
    pub(super) request_id: u64,
    pub(super) cancelled: Arc<AtomicBool>,
    pub(super) registry: Weak<Registry>,
    pub(super) on_done: Box<dyn FnOnce(Result<T, NvModStatus>) + Send>,
}

pub(super) type Registry = Mutex<Vec<(u64, Arc<AtomicBool>)>>;

impl<T> Pending<T> {
    fn complete(self, result: Result<T, NvModStatus>) {
        if let Some(registry) = self.registry.upgrade() {
            registry
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(id, _)| *id != self.request_id);
        }
        if !self.cancelled.load(Ordering::Acquire) {
            (self.on_done)(result);
        }
    }
}

pub(super) unsafe extern "C" fn on_perm_done(ctx: *mut c_void, status: i32, perm: u8) {
    if ctx.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctx` came from `Box::into_raw` in `request_permission`; the core calls it once.
        let pending = unsafe { Box::from_raw(ctx.cast::<Pending<NotificationPermission>>()) };
        (*pending).complete(check(status).map(|()| {
            NotificationPermission::from_repr(perm).unwrap_or(NotificationPermission::NotDetermined)
        }));
    }));
}

pub(super) unsafe extern "C" fn on_register_done(
    ctx: *mut c_void,
    status: i32,
    token: RawStr,
    sandbox: u8,
) {
    if ctx.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctx` came from `Box::into_raw` in `register_push`; the core calls it once.
        let pending = unsafe { Box::from_raw(ctx.cast::<Pending<PushRegistration>>()) };
        // SAFETY: `token` is valid for this synchronous callback.
        let result =
            check(status).and_then(|()| unsafe { token.to_string() }.ok_or(NvModStatus::IoError));
        (*pending).complete(result.map(|t| apns_registration(t, sandbox)));
    }));
}

pub(super) unsafe extern "C" fn collect_pending(ctx: *mut c_void, item: *const RawPending) {
    if ctx.is_null() || item.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctx` is the `Vec` borrowed by `list_pending`; `item` is non-null for the call.
        let (out, p) = unsafe { (&mut *ctx.cast::<Vec<PendingNotificationInfo>>(), &*item) };
        // SAFETY: slices valid for the callback duration.
        let Some(id) = (unsafe { p.id.to_string() }) else {
            return;
        };
        out.push(PendingNotificationInfo {
            id,
            // SAFETY: as above.
            title: unsafe { p.title.to_string() }.unwrap_or_default(),
            // SAFETY: as above.
            channel_id: unsafe { p.channel_id.to_string() },
            next_fire_unix_ms: (p.next_fire_unix_ms >= 0).then_some(p.next_fire_unix_ms),
            repeats: p.repeats != 0,
        });
    }));
}

pub(super) unsafe extern "C" fn collect_delivered(ctx: *mut c_void, id: RawStr) {
    if ctx.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctx` is the `Vec` borrowed by `list_delivered`; `id` is valid for the call.
        if let Some(id) = unsafe { id.to_string() } {
            // SAFETY: `ctx` is the `Vec` exclusively borrowed by `list_delivered` for this call.
            unsafe { &mut *ctx.cast::<Vec<String>>() }.push(id);
        }
    }));
}
