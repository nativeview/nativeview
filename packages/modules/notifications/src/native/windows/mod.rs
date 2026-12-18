mod ffi;
mod push;

use std::ffi::c_void;
use std::sync::{Arc, Weak};

use nativeview_abi::NvModStatus;

use self::ffi::*;
use crate::c_abi::NvNotifCPushMessage;
use self::push::PushRegistrar;
use super::{NativeNotificationsInner, PlatformHost};
use crate::contract::MAX_NOTIFICATION_PENDING_LIST;
use crate::spec::{
    NotificationDataEntry, NotificationEventKind, NotificationEventRecord, NotificationPermission,
    NotificationRequest, NotificationsCapabilities, PendingNotificationInfo, PushRegisterConfig,
    PushRegistration, PushTransportKind,
};
use crate::validate::{
    validate_notification_action_id, validate_notification_id, validate_notification_reply,
    validate_notification_url,
};

/// Toast-mode registration for [`super::NativeNotifications::configure_windows_toasts`].
///
/// Unpackaged apps set `aumid` (for example `"Acme.Mail"`), `display_name`, and
/// `activator_clsid` (`"{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}"`, a GUID owned by the app, which
/// receives clicks, action presses, and inline replies); `icon_path` is an optional absolute
/// `.png`/`.ico` path. Packaged (MSIX) apps use their package identity and only set
/// `activator_clsid` to the manifest's `ToastNotificationActivation` CLSID.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowsToastConfig {
    /// AppUserModelID (unpackaged only), at most 128 bytes without whitespace or `\\`.
    pub aumid: String,
    /// Name shown as the toast source in Windows Settings and Action Center (unpackaged only).
    pub display_name: String,
    /// Optional absolute path of a `.png`/`.ico` source icon (unpackaged only).
    pub icon_path: String,
    /// `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}` CLSID of the COM activator receiving clicks.
    pub activator_clsid: String,
}

pub struct OsHost {
    handle: Arc<Handle>,
    push: PushRegistrar,
}

impl Drop for OsHost {
    fn drop(&mut self) {
        // Abort an in-flight WNS wait; its worker owns an `Arc<Handle>` and frees the C host when
        // it returns (within one 20 ms poll).
        self.push.cancel_all(&self.handle);
    }
}

unsafe extern "C" fn on_raw_win_event(ctx: *mut c_void, event: *const RawEvent) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() || event.is_null() {
            return;
        }
        // SAFETY: `ctx` is the boxed `Weak` owned by `Handle`, alive until destroy completes.
        let weak = unsafe { &*(ctx as *const Weak<NativeNotificationsInner>) };
        // SAFETY: the core passes a valid event whose slices live for this synchronous call.
        let ev = unsafe { &*event };
        // SAFETY: event slices are valid for this synchronous callback.
        if let Some(record) = unsafe { decode_event(ev) }
            && let Some(inner) = weak.upgrade()
        {
            inner.on_os_event_record(record);
        }
    }));
}

/// WNS raw notification decoded by the core (`windows/push_payload.c`).
unsafe extern "C" fn on_raw_win_push(ctx: *mut c_void, message: *const NvNotifCPushMessage) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` is the boxed `Weak` owned by `Handle`, alive until destroy completes.
        let weak = unsafe { &*(ctx as *const Weak<NativeNotificationsInner>) };
        // SAFETY: `message` and its slices are valid for this synchronous callback.
        if let Some(record) = unsafe { message.as_ref().and_then(|m| (*m).to_record()) }
            && let Some(inner) = weak.upgrade()
        {
            inner.on_push_message(record);
        }
    }));
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.is_empty())
}

/// Converts a core event into a validated record; invalid optional fields are dropped.
///
/// # Safety
/// Every slice in `ev` must be readable for the call.
unsafe fn decode_event(ev: &RawEvent) -> Option<NotificationEventRecord> {
    let kind = NotificationEventKind::from_repr(ev.kind)?;
    // SAFETY: forwarded caller guarantee.
    let id = validate_notification_id(unsafe { ev.id.as_str() }?).ok()?;
    // SAFETY: forwarded caller guarantee.
    let (action_id, reply, url) =
        unsafe { (ev.action_id.as_str(), ev.reply.as_str(), ev.url.as_str()) };
    let data = if ev.data.is_null() || ev.data_count == 0 {
        &[][..]
    } else {
        // SAFETY: `data..data+data_count` is valid for the call.
        unsafe { std::slice::from_raw_parts(ev.data, ev.data_count) }
    };
    Some(NotificationEventRecord {
        kind,
        id: id.to_owned(),
        action_id: non_empty(action_id)
            .and_then(|a| validate_notification_action_id(a).ok())
            .map(str::to_owned),
        action_index: (ev.action_index != u32::MAX).then_some(ev.action_index),
        reply_text: (ev.has_reply != 0)
            .then_some(reply)
            .flatten()
            .and_then(|r| validate_notification_reply(r).ok())
            .map(str::to_owned),
        url: non_empty(url)
            .and_then(|u| validate_notification_url(u).ok())
            .map(str::to_owned),
        data: data
            .iter()
            // SAFETY: forwarded caller guarantee.
            .filter_map(|d| unsafe { Some((d.key.as_str()?, d.value.as_str()?)) })
            .map(|(key, value)| NotificationDataEntry {
                key: key.to_owned(),
                value: value.to_owned(),
            })
            .collect(),
        is_remote: false,
        foreground: ev.foreground != 0,
    })
}

unsafe extern "C" fn collect_pending(ctx: *mut c_void, item: *const RawPending) {
    // SAFETY: `ctx` is the `Vec` passed by `list_pending`; `item` is valid for the call.
    let (list, item) = unsafe { (&mut *(ctx as *mut Vec<PendingNotificationInfo>), &*item) };
    // SAFETY: slices are valid for the call.
    let (Some(id), Some(title)) = (unsafe { item.id.as_str() }, unsafe { item.title.as_str() })
    else {
        return;
    };
    if list.len() < MAX_NOTIFICATION_PENDING_LIST && !id.is_empty() {
        list.push(PendingNotificationInfo {
            id: id.to_owned(),
            title: title.to_owned(),
            channel_id: None,
            next_fire_unix_ms: Some(item.next_fire_unix_ms),
            repeats: false,
        });
    }
}

pub(super) unsafe extern "C" fn collect_string(ctx: *mut c_void, bytes: *const u8, len: usize) {
    // SAFETY: `ctx` is the `Vec<String>` passed by the caller; `bytes` is valid for the call.
    let (list, raw) = unsafe { (&mut *(ctx as *mut Vec<String>), RawStr { ptr: bytes, len }) };
    // SAFETY: valid for the call.
    if let Some(s) = unsafe { raw.as_str() }
        && !s.is_empty()
        && list.len() < MAX_NOTIFICATION_PENDING_LIST
    {
        list.push(s.to_owned());
    }
}

impl OsHost {
    pub fn new(weak: Weak<NativeNotificationsInner>) -> Self {
        let ctx = Box::into_raw(Box::new(weak));
        // SAFETY: `ctx` stays alive until `Handle::drop` destroys the host first.
        let raw =
            unsafe { nv_notifications_win_rs_create(on_raw_win_event, on_raw_win_push, ctx.cast()) };
        Self {
            handle: Arc::new(Handle { raw, ctx }),
            push: PushRegistrar::default(),
        }
    }

    pub fn configure_toasts(&self, config: &WindowsToastConfig) -> Result<(), NvModStatus> {
        let raw_config = raw_toast_config(config);
        // SAFETY: `raw_config` borrows `config` for this synchronous call.
        status(unsafe {
            nv_notifications_win_rs_configure_toasts(self.handle.raw()?, &raw_config)
        })?;
        // The previous engine (and its WNS channel) is gone.
        self.push.invalidate();
        Ok(())
    }

    pub fn unregister_toasts(
        &self,
        config: Option<&WindowsToastConfig>,
    ) -> Result<(), NvModStatus> {
        let raw_config = config.map(raw_toast_config);
        let config_ptr = raw_config
            .as_ref()
            .map_or(std::ptr::null(), std::ptr::from_ref);
        // SAFETY: `config_ptr` is null or borrows `config` for this synchronous call.
        status(unsafe {
            nv_notifications_win_rs_unregister_toasts(self.handle.raw()?, config_ptr)
        })?;
        self.push.invalidate();
        Ok(())
    }

    pub fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        let mut perm: u8 = 0;
        // SAFETY: `perm` is valid for the call.
        status(unsafe { nv_notifications_win_rs_check_permission(self.handle.raw()?, &mut perm) })?;
        Ok(NotificationPermission::from_repr(perm).unwrap_or(NotificationPermission::NotDetermined))
    }

    pub fn request_permission(
        &self,
        on_done: Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.check_permission());
        None
    }

    pub fn cancel_request(&self, request_id: u64) {
        self.push.cancel(&self.handle, request_id);
    }

    pub fn show(&self, req: &NotificationRequest) -> Result<(), NvModStatus> {
        let actions: Vec<RawAction> = req
            .actions
            .iter()
            .map(|a| RawAction {
                id: RawStr::of(&a.id),
                label: RawStr::of(&a.label),
                placeholder: RawStr::opt(a.input_placeholder.as_deref()),
                submit_label: RawStr::opt(a.submit_label.as_deref()),
                kind: a.kind as u8,
                foreground: u8::from(a.foreground),
                destructive: u8::from(a.destructive),
            })
            .collect();
        let attachments: Vec<RawAttachment> = req
            .attachments
            .iter()
            .map(|a| RawAttachment {
                uri: RawStr::of(&a.uri),
                kind: a.kind as u8,
            })
            .collect();
        let data: Vec<RawData> = req
            .data
            .iter()
            .map(|d| RawData {
                key: RawStr::of(&d.key),
                value: RawStr::of(&d.value),
            })
            .collect();
        let trigger = req
            .trigger
            .as_ref()
            .map_or_else(RawTrigger::default, |t| RawTrigger {
                kind: t.kind as u8,
                value_i64: t.value_i64,
                hour: t.hour,
                minute: t.minute,
                weekday: t.weekday,
                repeats: t.repeats,
                exact: t.exact,
            });
        let raw_live = req.live.as_ref().map(|live| {
            let (has_progress, progress_value, progress_indeterminate, has_accent, accent_rgba) =
                match live.progress.as_ref() {
                    Some(p) => (
                        1u8,
                        p.value.unwrap_or(0.0),
                        u8::from(p.value.is_none()),
                        u8::from(p.accent_rgba.is_some()),
                        p.accent_rgba.unwrap_or(0),
                    ),
                    None => (0u8, 0.0, 0u8, 0u8, 0u32),
                };
            let (has_timer, timer_target_unix_ms, timer_count_down) = match live.timer.as_ref() {
                Some(t) => (1u8, t.target_unix_ms, u8::from(t.count_down)),
                None => (0u8, 0i64, 0u8),
            };
            crate::c_abi::NvNotifCLive {
                rev: live.rev,
                compact_label: crate::c_abi::NvNotifCStr::borrow_opt(live.compact_label.as_deref()),
                timer_target_unix_ms,
                dismiss_after_epoch_s: live.dismiss_after_epoch_s.unwrap_or(0),
                stale_after_epoch_s: live.stale_after_epoch_s.unwrap_or(0),
                progress_value,
                accent_rgba,
                phase: live.phase as u8,
                has_progress,
                progress_indeterminate,
                has_accent,
                has_timer,
                timer_count_down,
                has_dismiss_after: u8::from(live.dismiss_after_epoch_s.is_some()),
                has_stale_after: u8::from(live.stale_after_epoch_s.is_some()),
            }
        });
        let raw_req = RawShowRequest {
            id: RawStr::of(&req.id),
            title: RawStr::of(&req.title),
            body: RawStr::of(&req.body),
            subtitle: RawStr::opt(req.subtitle.as_deref()),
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
        // SAFETY: all pointers borrow from `req` and the local vectors for this synchronous call.
        status(unsafe { nv_notifications_win_rs_show(self.handle.raw()?, &raw_req) })
    }

    pub fn cancel(&self, id: &str) -> Result<(), NvModStatus> {
        // SAFETY: `id` bytes remain valid for the call.
        status(unsafe { nv_notifications_win_rs_cancel(self.handle.raw()?, id.as_ptr(), id.len()) })
    }

    pub fn cancel_all(&self) -> Result<(), NvModStatus> {
        // SAFETY: valid host handle.
        status(unsafe { nv_notifications_win_rs_cancel_all(self.handle.raw()?) })
    }
}

fn raw_toast_config(config: &WindowsToastConfig) -> RawToastConfig {
    RawToastConfig {
        aumid: RawStr::of(&config.aumid),
        display_name: RawStr::of(&config.display_name),
        icon_path: RawStr::of(&config.icon_path),
        activator_clsid: RawStr::of(&config.activator_clsid),
    }
}

impl PlatformHost for OsHost {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        // `NvHybridNotificationsCapabilities` byte layout (spec `#[offset]` attributes).
        let mut b = [0u8; 20];
        // SAFETY: `b` holds the 20-byte POD written by the core.
        status(unsafe {
            nv_notifications_win_rs_capabilities(self.handle.raw()?, b.as_mut_ptr())
        })?;
        Ok(NotificationsCapabilities {
            supports_scheduling: b[0] != 0,
            supports_repeating_schedule: b[1] != 0,
            supports_action_buttons: b[2] != 0,
            supports_inline_reply: b[3] != 0,
            supports_channels: b[4] != 0,
            supports_attachments: b[5] != 0,
            supports_app_badge: b[6] != 0,
            supports_remote_push: b[7] != 0,
            supports_silent_push: b[8] != 0,
            supports_foreground_policy: b[9] != 0,
            supports_sandboxed_portal: b[10] != 0,
            max_actions: b[11],
            max_attachments: b[12],
            push_transport: PushTransportKind::from_repr(b[13]).unwrap_or(PushTransportKind::None),
            live_surface: crate::spec::LiveSurfaceKind::from_repr(b[14])
                .unwrap_or(crate::spec::LiveSurfaceKind::None),
            supports_live_promoted: b[15] != 0,
            supports_live_progress: b[16] != 0,
            supports_live_timer: b[17] != 0,
            reserved0: 0,
            reserved1: 0,
        })
    }

    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        let mut out: Vec<PendingNotificationInfo> = Vec::new();
        // SAFETY: `collect_pending` only touches `out` during this synchronous call.
        status(unsafe {
            nv_notifications_win_rs_list_pending(
                self.handle.raw()?,
                collect_pending,
                std::ptr::from_mut(&mut out).cast(),
            )
        })?;
        Ok(out)
    }

    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        let mut out: Vec<String> = Vec::new();
        // SAFETY: `collect_string` only touches `out` during this synchronous call.
        status(unsafe {
            nv_notifications_win_rs_list_delivered(
                self.handle.raw()?,
                collect_string,
                std::ptr::from_mut(&mut out).cast(),
            )
        })?;
        Ok(out)
    }

    fn set_badge_count(&self, count: Option<u32>) -> Result<(), NvModStatus> {
        // SAFETY: valid host handle.
        status(unsafe {
            nv_notifications_win_rs_set_badge(
                self.handle.raw()?,
                u8::from(count.is_some()),
                count.unwrap_or(0),
            )
        })
    }

    fn register_push(
        &self,
        _config: &PushRegisterConfig,
        on_done: Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
    ) -> Option<u64> {
        // WNS channel creation blocks for up to 30 s: it runs on a cancellable worker.
        Some(self.push.register(&self.handle, on_done))
    }

    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.push.unregister(&self.handle));
        None
    }

    fn current_push_registration(&self) -> Option<PushRegistration> {
        self.push.current()
    }
}
