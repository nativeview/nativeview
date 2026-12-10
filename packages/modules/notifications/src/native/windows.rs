use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};

use nativeview_abi::NvModStatus;

use super::{NativeNotificationsInner, PlatformHost, map_permission, map_status};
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

#[repr(C)]
struct NvNotificationsWinHost {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawStr {
    ptr: *const u8,
    len: usize,
}

impl RawStr {
    const EMPTY: Self = Self {
        ptr: std::ptr::null(),
        len: 0,
    };

    fn of(s: &str) -> Self {
        Self {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    fn opt(s: Option<&str>) -> Self {
        s.map_or(Self::EMPTY, Self::of)
    }

    /// # Safety
    /// `ptr..ptr+len` must be readable for the returned lifetime.
    unsafe fn as_str<'a>(self) -> Option<&'a str> {
        if self.len == 0 || self.ptr.is_null() {
            return Some("");
        }
        // SAFETY: guaranteed by the caller.
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(self.ptr, self.len) }).ok()
    }
}

#[repr(C)]
struct RawAction {
    id: RawStr,
    label: RawStr,
    placeholder: RawStr,
    submit_label: RawStr,
    kind: u8,
    foreground: u8,
    destructive: u8,
}

#[repr(C)]
struct RawAttachment {
    uri: RawStr,
    kind: u8,
}

#[repr(C)]
struct RawData {
    key: RawStr,
    value: RawStr,
}

/// Mirror of the generated `NvHybridNotificationTrigger`.
#[repr(C)]
#[derive(Default)]
struct RawTrigger {
    kind: u8,
    value_i64: i64,
    hour: u8,
    minute: u8,
    weekday: u8,
    repeats: bool,
    exact: bool,
}

const _: () = assert!(std::mem::size_of::<RawTrigger>() == 24);

#[repr(C)]
struct RawShowRequest {
    id: RawStr,
    title: RawStr,
    body: RawStr,
    subtitle: RawStr,
    url: RawStr,
    actions: *const RawAction,
    action_count: usize,
    attachments: *const RawAttachment,
    attachment_count: usize,
    data: *const RawData,
    data_count: usize,
    trigger: RawTrigger,
    badge: u32,
    has_badge: u8,
    urgency: u8,
    silent: u8,
}

#[repr(C)]
struct RawToastConfig {
    aumid: RawStr,
    display_name: RawStr,
    icon_path: RawStr,
    activator_clsid: RawStr,
}

#[repr(C)]
struct RawEvent {
    id: RawStr,
    action_id: RawStr,
    reply: RawStr,
    url: RawStr,
    data: *const RawData,
    data_count: usize,
    action_index: u32,
    kind: u8,
    has_reply: u8,
}

#[repr(C)]
struct RawPending {
    id: RawStr,
    title: RawStr,
    next_fire_unix_ms: i64,
}

type RawEventCb = unsafe extern "C" fn(ctx: *mut c_void, event: *const RawEvent);
type RawPendingCb = unsafe extern "C" fn(ctx: *mut c_void, item: *const RawPending);
type RawIdCb = unsafe extern "C" fn(ctx: *mut c_void, id: *const u8, id_len: usize);

unsafe extern "C" {
    fn nv_notifications_win_rs_create(
        on_event: RawEventCb,
        ctx: *mut c_void,
    ) -> *mut NvNotificationsWinHost;
    fn nv_notifications_win_rs_destroy(host: *mut NvNotificationsWinHost);
    fn nv_notifications_win_rs_configure_toasts(
        host: *mut NvNotificationsWinHost,
        config: *const RawToastConfig,
    ) -> i32;
    fn nv_notifications_win_rs_unregister_toasts(host: *mut NvNotificationsWinHost) -> i32;
    fn nv_notifications_win_rs_capabilities(host: *mut NvNotificationsWinHost, out: *mut u8)
    -> i32;
    fn nv_notifications_win_rs_check_permission(
        host: *mut NvNotificationsWinHost,
        out_perm: *mut u8,
    ) -> i32;
    fn nv_notifications_win_rs_show(
        host: *mut NvNotificationsWinHost,
        req: *const RawShowRequest,
    ) -> i32;
    fn nv_notifications_win_rs_cancel(
        host: *mut NvNotificationsWinHost,
        id: *const u8,
        id_len: usize,
    ) -> i32;
    fn nv_notifications_win_rs_cancel_all(host: *mut NvNotificationsWinHost) -> i32;
    fn nv_notifications_win_rs_list_pending(
        host: *mut NvNotificationsWinHost,
        cb: RawPendingCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_win_rs_list_delivered(
        host: *mut NvNotificationsWinHost,
        cb: RawIdCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_win_rs_set_badge(
        host: *mut NvNotificationsWinHost,
        has_count: u8,
        count: u32,
    ) -> i32;
    fn nv_notifications_win_rs_register_push(
        host: *mut NvNotificationsWinHost,
        cb: RawIdCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_win_rs_unregister_push(host: *mut NvNotificationsWinHost) -> i32;
}

fn status(rc: i32) -> Result<(), NvModStatus> {
    if rc == 0 { Ok(()) } else { Err(map_status(rc)) }
}

/// Owns the C host; shared with WNS worker threads so a slow channel request never outlives it.
struct Handle {
    raw: *mut NvNotificationsWinHost,
    ctx: *mut Weak<NativeNotificationsInner>,
}

// SAFETY: every `nv_notifications_win_*` entry point is thread-safe (SRW lock + critical sections).
unsafe impl Send for Handle {}
// SAFETY: `raw`/`ctx` are only mutated in `Drop`.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: destroy revokes the COM activator and joins the message thread before `ctx` is freed.
        unsafe {
            if !self.raw.is_null() {
                nv_notifications_win_rs_destroy(self.raw);
            }
            if !self.ctx.is_null() {
                drop(Box::from_raw(self.ctx));
            }
        }
    }
}

impl Handle {
    fn raw(&self) -> Result<*mut NvNotificationsWinHost, NvModStatus> {
        if self.raw.is_null() {
            Err(NvModStatus::Unsupported)
        } else {
            Ok(self.raw)
        }
    }
}

pub struct OsHost {
    handle: Arc<Handle>,
    push: Arc<Mutex<Option<PushRegistration>>>,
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

unsafe extern "C" fn collect_string(ctx: *mut c_void, bytes: *const u8, len: usize) {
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
        let raw = unsafe { nv_notifications_win_rs_create(on_raw_win_event, ctx.cast()) };
        Self {
            handle: Arc::new(Handle { raw, ctx }),
            push: Arc::new(Mutex::new(None)),
        }
    }

    pub fn configure_toasts(&self, config: &WindowsToastConfig) -> Result<(), NvModStatus> {
        let raw_config = RawToastConfig {
            aumid: RawStr::of(&config.aumid),
            display_name: RawStr::of(&config.display_name),
            icon_path: RawStr::of(&config.icon_path),
            activator_clsid: RawStr::of(&config.activator_clsid),
        };
        // SAFETY: `raw_config` borrows `config` for this synchronous call.
        status(unsafe { nv_notifications_win_rs_configure_toasts(self.handle.raw()?, &raw_config) })
    }

    pub fn unregister_toasts(&self) -> Result<(), NvModStatus> {
        // SAFETY: valid host handle.
        status(unsafe { nv_notifications_win_rs_unregister_toasts(self.handle.raw()?) })
    }

    pub fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        let mut perm: u8 = 0;
        // SAFETY: `perm` is valid for the call.
        status(unsafe { nv_notifications_win_rs_check_permission(self.handle.raw()?, &mut perm) })?;
        Ok(map_permission(perm))
    }

    pub fn request_permission(
        &self,
        on_done: Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.check_permission());
        None
    }

    pub fn cancel_request(&self, _request_id: u64) {}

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

fn register_push_blocking(handle: &Handle) -> Result<PushRegistration, NvModStatus> {
    let mut uris: Vec<String> = Vec::new();
    // SAFETY: `handle` keeps the host alive; `collect_string` fills `uris` synchronously.
    status(unsafe {
        nv_notifications_win_rs_register_push(
            handle.raw()?,
            collect_string,
            std::ptr::from_mut(&mut uris).cast(),
        )
    })?;
    Ok(PushRegistration {
        transport: PushTransportKind::Wns,
        token: uris.pop().ok_or(NvModStatus::IoError)?,
        web_push_p256dh: None,
        web_push_auth: None,
        sandbox: false,
    })
}

impl PlatformHost for OsHost {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        // `NvHybridNotificationsCapabilities` byte layout (spec `#[offset]` attributes).
        let mut b = [0u8; 16];
        // SAFETY: `b` holds the 16-byte POD written by the core.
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
        let handle = Arc::clone(&self.handle);
        let push = Arc::clone(&self.push);
        let done = Arc::new(Mutex::new(Some(on_done)));
        let worker_done = Arc::clone(&done);
        // WNS channel creation blocks for up to 30 s; never run it on the caller's thread.
        let spawned = std::thread::Builder::new()
            .name("nv-notifications-wns".into())
            .spawn(move || {
                let result = register_push_blocking(&handle);
                if let Ok(reg) = &result {
                    *push.lock().unwrap_or_else(|e| e.into_inner()) = Some(reg.clone());
                }
                let callback = worker_done.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(callback) = callback {
                    callback(result);
                }
            });
        if spawned.is_err() {
            let callback = done.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(callback) = callback {
                callback(Err(NvModStatus::InternalError));
            }
        }
        None
    }

    fn unregister_push(&self, on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>) {
        let result = self.handle.raw().and_then(|raw| {
            // SAFETY: valid host handle.
            status(unsafe { nv_notifications_win_rs_unregister_push(raw) })
        });
        if result.is_ok() {
            *self.push.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        on_done(result);
    }

    fn current_push_registration(&self) -> Option<PushRegistration> {
        self.push.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
