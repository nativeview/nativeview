//! Rust binding of the canonical Apple core (`apple/Sources/NativeViewNotificationsAppleCore`),
//! compiled with `NV_NOTIFICATIONS_APPLE_RUST_BUILD` so its symbols never collide with a SwiftPM copy.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use nativeview_abi::NvModStatus;

use super::{
    NativeNotificationsInner, PermCallback, PlatformHost, PushCallback,
};
use crate::spec::{
    ForegroundPresentation, LiveSurfaceKind, NotificationDataEntry, NotificationEventKind,
    NotificationEventRecord, NotificationPermission, NotificationRequest,
    NotificationsCapabilities, PendingNotificationInfo, PushMessageRecord, PushRegisterConfig,
    PushRegistration, PushTransportKind,
};
use crate::{MAX_NOTIFICATION_ACTIONS, MAX_NOTIFICATION_ATTACHMENTS};

pub mod bridge;
mod ffi;
use ffi::*;

const NO_ACTION_INDEX: u32 = u32::MAX;
const FG_BANNER: u8 = 0x1;
const FG_SOUND: u8 = 0x2;
const FG_BADGE: u8 = 0x4;
const FG_LIST: u8 = 0x8;

fn check(rc: i32) -> Result<(), NvModStatus> {
    if rc == 0 { Ok(()) } else { Err(NvModStatus::from_i32(rc)) }
}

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

/// Runs `f` with the live inner state behind a callback `ctx` (a boxed `Weak`), catching panics.
fn with_inner(ctx: *mut c_void, f: impl FnOnce(&NativeNotificationsInner)) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` is the boxed `Weak` owned by `OsHost`, alive until destroy returns.
        let weak = unsafe { &*(ctx as *const Weak<NativeNotificationsInner>) };
        if let Some(inner) = weak.upgrade() {
            f(&inner);
        }
    }));
}

unsafe extern "C" fn on_event(ctx: *mut c_void, ev: *const RawEvent) {
    with_inner(ctx, |inner| {
        // SAFETY: `ev` and its slices are valid for this synchronous callback.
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

unsafe extern "C" fn on_push_token(ctx: *mut c_void, token: RawStr, sandbox: u8) {
    with_inner(ctx, |inner| {
        // SAFETY: `token` is valid for this synchronous callback.
        if let Some(token) = unsafe { token.to_string() }.filter(|t| !t.is_empty()) {
            inner.on_push_token_changed(apns_registration(token, sandbox));
        }
    });
}

unsafe extern "C" fn on_push_message(ctx: *mut c_void, msg: *const RawPushMessage) {
    with_inner(ctx, |inner| {
        // SAFETY: `msg` and its slices are valid for this synchronous callback.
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
struct Pending<T> {
    request_id: u64,
    cancelled: Arc<AtomicBool>,
    registry: Weak<Registry>,
    on_done: Box<dyn FnOnce(Result<T, NvModStatus>) + Send>,
}

type Registry = Mutex<Vec<(u64, Arc<AtomicBool>)>>;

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

unsafe extern "C" fn on_perm_done(ctx: *mut c_void, status: i32, perm: u8) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctx` came from `Box::into_raw` in `request_permission`; the core calls it once.
        let pending = unsafe { Box::from_raw(ctx.cast::<Pending<NotificationPermission>>()) };
        (*pending).complete(check(status).map(|()| NotificationPermission::from_repr(perm).unwrap_or(NotificationPermission::NotDetermined)));
    }));
}

unsafe extern "C" fn on_register_done(ctx: *mut c_void, status: i32, token: RawStr, sandbox: u8) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctx` came from `Box::into_raw` in `register_push`; the core calls it once.
        let pending = unsafe { Box::from_raw(ctx.cast::<Pending<PushRegistration>>()) };
        // SAFETY: `token` is valid for this synchronous callback.
        let result =
            check(status).and_then(|()| unsafe { token.to_string() }.ok_or(NvModStatus::IoError));
        (*pending).complete(result.map(|t| apns_registration(t, sandbox)));
    }));
}

pub fn is_bundled() -> bool {
    // SAFETY: pure query against `NSBundle.mainBundle`.
    unsafe { nv_notifications_apple_rs_is_bundled() != 0 }
}

pub struct OsHost {
    raw: *mut NvNotificationsAppleHost,
    ctx: *mut Weak<NativeNotificationsInner>,
    next_id: AtomicU64,
    pending: Arc<Registry>,
    /// `request_id` -> core sequence number of in-flight async requests (bounded), for `cancel`.
    core_seqs: Mutex<Vec<(u64, u64)>>,
}

// SAFETY: the core synchronizes callbacks internally; `raw`/`ctx` only mutate in `Drop`.
unsafe impl Send for OsHost {}
// SAFETY: every core entry point is thread-safe.
unsafe impl Sync for OsHost {}

impl Drop for OsHost {
    fn drop(&mut self) {
        for (_, flag) in self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
        {
            flag.store(true, Ordering::Release);
        }
        // SAFETY: destroy waits for in-flight callbacks (and fails pending registrations) before
        // `ctx` is freed.
        unsafe {
            nv_notifications_apple_rs_destroy(self.raw);
            drop(Box::from_raw(self.ctx));
        }
    }
}

impl OsHost {
    pub fn new(weak: Weak<NativeNotificationsInner>) -> Self {
        let ctx = Box::into_raw(Box::new(weak));
        let cbs = RawCallbacks {
            ctx: ctx.cast(),
            on_event,
            on_push_token,
            on_push_message,
        };
        // SAFETY: `ctx` outlives the host (freed in `Drop` after destroy). Replayed cold-launch
        // events are delivered synchronously here.
        let raw = unsafe { nv_notifications_apple_rs_create(&cbs) };
        assert!(
            !raw.is_null(),
            "nv_notifications_apple_create returned null"
        );
        Self {
            raw,
            ctx,
            next_id: AtomicU64::new(1),
            pending: Arc::new(Mutex::new(Vec::new())),
            core_seqs: Mutex::new(Vec::new()),
        }
    }

    /// Registers a cancellable completion and returns its id plus the boxed context.
    fn track<T>(
        &self,
        on_done: Box<dyn FnOnce(Result<T, NvModStatus>) + Send>,
    ) -> (u64, *mut c_void) {
        let request_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let cancelled = Arc::new(AtomicBool::new(false));
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((request_id, Arc::clone(&cancelled)));
        let pending = Box::new(Pending {
            request_id,
            cancelled,
            registry: Arc::downgrade(&self.pending),
            on_done,
        });
        (request_id, Box::into_raw(pending).cast())
    }

    fn still_pending(&self, request_id: u64) -> Option<u64> {
        let list = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        list.iter()
            .any(|(id, _)| *id == request_id)
            .then_some(request_id)
    }

    /// Live shared state behind the callback context (registration cache).
    fn inner(&self) -> Option<Arc<NativeNotificationsInner>> {
        // SAFETY: `ctx` is the boxed `Weak` owned by `self`, freed only in `Drop`.
        unsafe { &*self.ctx }.upgrade()
    }

    pub fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        let mut perm: u8 = 0;
        // SAFETY: valid host and out pointer.
        check(unsafe { nv_notifications_apple_rs_check_permission(self.raw, &mut perm) })?;
        Ok(NotificationPermission::from_repr(perm).unwrap_or(NotificationPermission::NotDetermined))
    }

    pub fn request_permission(&self, on_done: PermCallback) -> Option<u64> {
        let (request_id, ctx) = self.track(on_done);
        // SAFETY: the core invokes `on_perm_done` exactly once with `ctx`.
        let seq =
            unsafe { nv_notifications_apple_rs_request_permission(self.raw, on_perm_done, ctx) };
        self.track_seq(request_id, seq);
        self.still_pending(request_id)
    }

    pub fn cancel_request(&self, request_id: u64) {
        {
            let mut list = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pos) = list.iter().position(|(id, _)| *id == request_id) {
                list.swap_remove(pos).1.store(true, Ordering::Release);
            }
        }
        let seqs: Vec<u64> = {
            let mut seqs = self.core_seqs.lock().unwrap_or_else(|e| e.into_inner());
            let matched = seqs
                .iter()
                .filter(|(id, _)| *id == request_id)
                .map(|(_, seq)| *seq)
                .collect();
            seqs.retain(|(id, _)| *id != request_id);
            matched
        };
        // Releases the core's pending node (and its timer) now; the suppressed completion frees
        // the boxed context. Called without any lock held: the completion runs synchronously.
        for seq in seqs {
            // SAFETY: valid host handle.
            unsafe { nv_notifications_apple_rs_cancel_request(self.raw, seq) };
        }
    }

    fn track_seq(&self, request_id: u64, seq: u64) {
        if seq == 0 {
            return;
        }
        let mut seqs = self.core_seqs.lock().unwrap_or_else(|e| e.into_inner());
        if seqs.len() >= 256 {
            seqs.remove(0);
        }
        seqs.push((request_id, seq));
    }

    pub fn show(&self, req: &NotificationRequest) -> Result<(), NvModStatus> {
        let actions: Vec<RawAction> = req
            .actions
            .iter()
            .map(|a| RawAction {
                id: RawStr::of(&a.id),
                label: RawStr::of(&a.label),
                input_placeholder: RawStr::opt(a.input_placeholder.as_deref()),
                submit_label: RawStr::opt(a.submit_label.as_deref()),
                kind: a.kind as u8,
                destructive: u8::from(a.destructive),
                foreground: u8::from(a.foreground),
            })
            .collect();
        let attachments: Vec<RawAttachment> = req
            .attachments
            .iter()
            .take(MAX_NOTIFICATION_ATTACHMENTS)
            .map(|a| RawAttachment {
                uri: RawStr::of(&a.uri),
                mime_type: RawStr::opt(a.mime_type.as_deref()),
                kind: a.kind as u8,
            })
            .collect();
        let data: Vec<RawDataEntry> = req
            .data
            .iter()
            .map(|e| RawDataEntry {
                key: RawStr::of(&e.key),
                value: RawStr::of(&e.value),
            })
            .collect();
        let trigger = req.trigger.as_ref().map_or(
            RawTrigger {
                value_i64: 0,
                kind: 0,
                hour: 0,
                minute: 0,
                weekday: 0,
                repeats: 0,
            },
            |t| RawTrigger {
                value_i64: t.value_i64,
                kind: t.kind as u8,
                hour: t.hour,
                minute: t.minute,
                weekday: t.weekday,
                repeats: u8::from(t.repeats),
            },
        );
        let raw_live = req.live.as_ref().map(|lv| RawLive {
            rev: lv.rev,
            compact_label: RawStr::opt(lv.compact_label.as_deref()),
            timer_target_unix_ms: lv.timer.as_ref().map_or(0, |t| t.target_unix_ms),
            dismiss_after_epoch_s: lv.dismiss_after_epoch_s.unwrap_or(0),
            stale_after_epoch_s: lv.stale_after_epoch_s.unwrap_or(0),
            progress_value: lv.progress.as_ref().and_then(|p| p.value).unwrap_or(0.0),
            accent_rgba: lv.progress.as_ref().and_then(|p| p.accent_rgba).unwrap_or(0),
            phase: lv.phase as u8,
            has_progress: u8::from(lv.progress.is_some()),
            progress_indeterminate: u8::from(
                lv.progress.as_ref().is_some_and(|p| p.value.is_none()),
            ),
            has_accent: u8::from(lv.progress.as_ref().is_some_and(|p| p.accent_rgba.is_some())),
            has_timer: u8::from(lv.timer.is_some()),
            timer_count_down: u8::from(lv.timer.as_ref().is_some_and(|t| t.count_down)),
            has_dismiss_after: u8::from(lv.dismiss_after_epoch_s.is_some()),
            has_stale_after: u8::from(lv.stale_after_epoch_s.is_some()),
        });
        let raw_req = RawShowRequest {
            id: RawStr::of(&req.id),
            title: RawStr::of(&req.title),
            body: RawStr::of(&req.body),
            subtitle: RawStr::opt(req.subtitle.as_deref()),
            tag: RawStr::opt(req.tag.as_deref()),
            channel_id: RawStr::opt(req.channel_id.as_deref()),
            url: RawStr::opt(req.url.as_deref()),
            actions: actions.as_ptr(),
            action_count: actions.len(),
            attachments: attachments.as_ptr(),
            attachment_count: attachments.len(),
            data: data.as_ptr(),
            data_count: data.len(),
            trigger,
            badge: req.badge.unwrap_or(0),
            has_badge: u8::from(req.badge.is_some()),
            urgency: req.urgency as u8,
            silent: u8::from(req.silent),
            live: raw_live.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
        };
        // SAFETY: every pointer borrows from `req` or the local vectors for this call.
        check(unsafe { nv_notifications_apple_rs_show(self.raw, &raw_req) })
    }

    pub fn cancel(&self, id: &str) -> Result<(), NvModStatus> {
        // SAFETY: `id` bytes stay valid for the call.
        check(unsafe { nv_notifications_apple_rs_cancel(self.raw, id.as_ptr(), id.len()) })
    }

    pub fn cancel_all(&self) -> Result<(), NvModStatus> {
        // SAFETY: valid host handle.
        check(unsafe { nv_notifications_apple_rs_cancel_all(self.raw) })
    }
}

unsafe extern "C" fn collect_pending(ctx: *mut c_void, item: *const RawPending) {
    // SAFETY: `ctx` is the `Vec` borrowed by `list_pending`; `item` is valid for the call.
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
}

unsafe extern "C" fn collect_delivered(ctx: *mut c_void, id: RawStr) {
    // SAFETY: `ctx` is the `Vec` borrowed by `list_delivered`; `id` is valid for the call.
    if let Some(id) = unsafe { id.to_string() } {
        // SAFETY: `ctx` is the `Vec` exclusively borrowed by `list_delivered` for this call.
        unsafe { &mut *ctx.cast::<Vec<String>>() }.push(id);
    }
}

impl PlatformHost for OsHost {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        let mut raw = RawCapabilities::default();
        // SAFETY: the core fully writes the caller-owned struct before returning.
        unsafe { nv_notifications_apple_rs_capabilities(&raw mut raw) };
        Ok(NotificationsCapabilities {
            supports_scheduling: raw.supports_scheduling != 0,
            supports_repeating_schedule: raw.supports_repeating_schedule != 0,
            supports_action_buttons: raw.supports_action_buttons != 0,
            supports_inline_reply: raw.supports_inline_reply != 0,
            supports_attachments: raw.supports_attachments != 0,
            supports_app_badge: raw.supports_app_badge != 0,
            supports_remote_push: raw.supports_remote_push != 0,
            supports_silent_push: raw.supports_silent_push != 0,
            supports_foreground_policy: raw.supports_foreground_policy != 0,
            max_actions: raw.max_actions,
            max_attachments: raw.max_attachments,
            push_transport: PushTransportKind::from_repr(raw.push_transport)
                .unwrap_or(PushTransportKind::None),
            live_surface: LiveSurfaceKind::from_repr(raw.live_surface)
                .unwrap_or(LiveSurfaceKind::None),
            supports_live_promoted: raw.supports_live_promoted != 0,
            supports_live_progress: raw.supports_live_progress != 0,
            supports_live_timer: raw.supports_live_timer != 0,
            ..NotificationsCapabilities::default()
        })
    }

    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        let mut out = Vec::new();
        // SAFETY: the core calls `collect_pending` synchronously before returning.
        check(unsafe {
            nv_notifications_apple_rs_list_pending(
                self.raw,
                collect_pending,
                std::ptr::from_mut(&mut out).cast(),
            )
        })?;
        Ok(out)
    }

    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        let mut out = Vec::new();
        // SAFETY: the core calls `collect_delivered` synchronously before returning.
        check(unsafe {
            nv_notifications_apple_rs_list_delivered(
                self.raw,
                collect_delivered,
                std::ptr::from_mut(&mut out).cast(),
            )
        })?;
        Ok(out)
    }

    fn set_badge_count(&self, count: Option<u32>) -> Result<(), NvModStatus> {
        // SAFETY: valid host handle.
        check(unsafe {
            nv_notifications_apple_rs_set_badge_count(
                self.raw,
                u8::from(count.is_some()),
                count.unwrap_or(0),
            )
        })
    }

    fn set_foreground_presentation(
        &self,
        policy: ForegroundPresentation,
    ) -> Result<(), NvModStatus> {
        let flags = (u8::from(policy.show_banner) * FG_BANNER)
            | (u8::from(policy.play_sound) * FG_SOUND)
            | (u8::from(policy.update_badge) * FG_BADGE)
            | (u8::from(policy.add_to_list) * FG_LIST);
        // SAFETY: valid host handle.
        check(unsafe { nv_notifications_apple_rs_set_foreground_presentation(self.raw, flags) })
    }

    fn register_push(&self, config: &PushRegisterConfig, on_done: PushCallback) -> Option<u64> {
        let (request_id, ctx) = self.track(on_done);
        // SAFETY: the core invokes `on_register_done` exactly once with `ctx`.
        let seq = unsafe {
            nv_notifications_apple_rs_register_push(
                self.raw,
                u8::from(config.request_provisional),
                on_register_done,
                ctx,
            )
        };
        self.track_seq(request_id, seq);
        self.still_pending(request_id)
    }

    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        // SAFETY: valid host handle.
        let result = check(unsafe { nv_notifications_apple_rs_unregister_push(self.raw) });
        if result.is_ok()
            && let Some(inner) = self.inner()
        {
            inner.clear_push_registration();
        }
        on_done(result);
        None
    }

    fn current_push_registration(&self) -> Option<PushRegistration> {
        self.inner().and_then(|inner| {
            inner
                .registration
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        })
    }
}
