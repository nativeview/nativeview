//! Single-source `#[derive(NvAbi)]` C-ABI descriptors shared by `nativeview-notifications`' Rust
//! native wrapper, the C++ Direct-FFI hosts, and the pure-C11 OS cores (`linux/*.c`).
//!
//! Rendered by `cargo xtask codegen abi` into
//! `packages/modules/notifications/cxx/include/nv/notifications/nv_notifications_core_abi.generated.h`.

use std::ffi::c_void;

use nativeview_abi::schema::{AbiFileDescriptor, AbiRecordDescriptor, NvStructSchema};
use nativeview_abi::{NvAbi, abi_callbacks};

abi_callbacks! {
    pub(crate) const NOTIFICATIONS_CORE_ABI_CALLBACKS;

    /// Interaction event (`click`, `action`, `dismiss`) reported by an OS core. `event` and every
    /// slice it references are only valid for the duration of the call.
    pub type NvNotifCEventCb = unsafe extern "C" fn(ctx: *mut c_void, event: *const NvNotifCEvent);

    /// Inbound remote push message. `message` is only valid for the duration of the call.
    pub type NvNotifCPushMessageCb =
        unsafe extern "C" fn(ctx: *mut c_void, message: *const NvNotifCPushMessage);

    /// Remote push endpoint registration result (`status == 0`) or rotation. `endpoint` is only
    /// valid for the duration of the call.
    pub type NvNotifCPushEndpointCb = unsafe extern "C" fn(
        ctx: *mut c_void,
        status: i32,
        endpoint: *const u8,
        endpoint_len: usize,
    );

    /// Visitor invoked once per pending scheduled notification by `list_pending`.
    pub type NvNotifCPendingCb =
        unsafe extern "C" fn(ctx: *mut c_void, info: *const NvNotifCPendingInfo);

    /// Visitor invoked once per delivered notification identifier by `list_delivered`.
    pub type NvNotifCIdCb = unsafe extern "C" fn(ctx: *mut c_void, id: *const u8, id_len: usize);
}

/// Borrowed UTF-8 byte slice (`ptr == NULL` iff `len == 0` means "absent").
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvNotifCStr {
    /// UTF-8 bytes (not NUL-terminated).
    #[nativeview_abi(offset = 0)]
    pub ptr: *const u8,
    /// Byte length.
    #[nativeview_abi(offset64 = 8)]
    pub len: usize,
}

/// Notification action (`NotificationAction`): a button, or an inline text reply where the OS
/// supports one (cores without inline replies show `TextInput` actions as plain buttons).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 40)]
pub struct NvNotifCAction {
    /// Caller action identifier returned in [`NvNotifCEvent::action_id`].
    #[nativeview_abi(offset = 0)]
    pub id: NvNotifCStr,
    /// Visible button label.
    #[nativeview_abi(offset64 = 16)]
    pub label: NvNotifCStr,
    /// Non-zero when activating the action brings the app to the foreground
    /// (`NotificationAction::foreground`), returned in [`NvNotifCEvent::foreground`].
    #[nativeview_abi(offset64 = 32)]
    pub foreground: u8,
    /// `NotificationActionKind` discriminant (`Button` or `TextInput`).
    #[nativeview_abi(offset64 = 33)]
    pub kind: u8,
    /// Reserved (always `0`).
    #[nativeview_abi(offset64 = 34)]
    pub reserved0: u16,
    /// Reserved (always `0`).
    #[nativeview_abi(offset64 = 36)]
    pub reserved1: u32,
}

/// Bounded key/value metadata entry (`NotificationDataEntry`).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 32)]
pub struct NvNotifCDataEntry {
    /// Non-empty identifier key.
    #[nativeview_abi(offset = 0)]
    pub key: NvNotifCStr,
    /// UTF-8 value.
    #[nativeview_abi(offset64 = 16)]
    pub value: NvNotifCStr,
}

/// Delivery trigger (`NotificationTrigger`, 16 bytes on every data model).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvNotifCTrigger {
    /// Delay seconds (`DelaySeconds`) or Unix epoch milliseconds UTC (`UnixTimestampMs`).
    #[nativeview_abi(offset = 0)]
    pub value_i64: i64,
    /// `NotificationTriggerKind` discriminant.
    #[nativeview_abi(offset = 8)]
    pub kind: u8,
    /// Local hour (`0..=23`) for calendar triggers.
    #[nativeview_abi(offset = 9)]
    pub hour: u8,
    /// Local minute (`0..=59`) for calendar triggers.
    #[nativeview_abi(offset = 10)]
    pub minute: u8,
    /// ISO weekday (`1` = Monday .. `7` = Sunday) for `CalendarWeekly`.
    #[nativeview_abi(offset = 11)]
    pub weekday: u8,
    /// Non-zero when the schedule repeats after firing.
    #[nativeview_abi(offset = 12)]
    pub repeats: u8,
    /// Non-zero when exact timing is preferred.
    #[nativeview_abi(offset = 13)]
    pub exact: u8,
    /// Reserved (always `0`).
    #[nativeview_abi(offset = 14)]
    pub reserved0: u8,
    /// Reserved (always `0`).
    #[nativeview_abi(offset = 15)]
    pub reserved1: u8,
}

/// Borrowed live-session descriptor (`LiveNotification`) attached to [`NvNotifCShowRequest`].
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 64)]
pub struct NvNotifCLive {
    /// Monotonic revision number.
    #[nativeview_abi(offset = 0)]
    pub rev: u64,
    /// Optional compact status-bar / progress-override label (empty = absent).
    #[nativeview_abi(offset64 = 8)]
    pub compact_label: NvNotifCStr,
    /// Timer reference timestamp in Unix epoch milliseconds UTC (valid when `has_timer != 0`).
    #[nativeview_abi(offset64 = 24)]
    pub timer_target_unix_ms: i64,
    /// Auto-dismiss deadline in Unix epoch seconds (valid when `has_dismiss_after != 0`).
    #[nativeview_abi(offset64 = 32)]
    pub dismiss_after_epoch_s: i64,
    /// Stale deadline in Unix epoch seconds (valid when `has_stale_after != 0`).
    #[nativeview_abi(offset64 = 40)]
    pub stale_after_epoch_s: i64,
    /// Normalized progress `0.0..=1.0` (valid when `has_progress != 0 && progress_indeterminate == 0`).
    #[nativeview_abi(offset64 = 48)]
    pub progress_value: f32,
    /// Packed RGBA accent color (`0xRRGGBBAA`, valid when `has_accent != 0`).
    #[nativeview_abi(offset64 = 52)]
    pub accent_rgba: u32,
    /// `LivePhase` discriminant (`0` = Active, `1` = Ended).
    #[nativeview_abi(offset64 = 56)]
    pub phase: u8,
    /// Non-zero when `progress` is present.
    #[nativeview_abi(offset64 = 57)]
    pub has_progress: u8,
    /// Non-zero when progress is indeterminate.
    #[nativeview_abi(offset64 = 58)]
    pub progress_indeterminate: u8,
    /// Non-zero when `accent_rgba` is set.
    #[nativeview_abi(offset64 = 59)]
    pub has_accent: u8,
    /// Non-zero when `timer` is present.
    #[nativeview_abi(offset64 = 60)]
    pub has_timer: u8,
    /// Non-zero when `timer` counts down.
    #[nativeview_abi(offset64 = 61)]
    pub timer_count_down: u8,
    /// Non-zero when `dismiss_after_epoch_s` is set.
    #[nativeview_abi(offset64 = 62)]
    pub has_dismiss_after: u8,
    /// Non-zero when `stale_after_epoch_s` is set.
    #[nativeview_abi(offset64 = 63)]
    pub has_stale_after: u8,
}

/// Borrowed `schedule_or_show` request. Every slice is only valid for the duration of the call.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 176)]
pub struct NvNotifCShowRequest {
    /// Deterministic notification identifier.
    #[nativeview_abi(offset = 0)]
    pub id: NvNotifCStr,
    /// Non-empty title.
    #[nativeview_abi(offset64 = 16)]
    pub title: NvNotifCStr,
    /// Body text (may be empty).
    #[nativeview_abi(offset64 = 32)]
    pub body: NvNotifCStr,
    /// Optional subtitle (empty = absent).
    #[nativeview_abi(offset64 = 48)]
    pub subtitle: NvNotifCStr,
    /// Optional grouping tag (empty = absent).
    #[nativeview_abi(offset64 = 64)]
    pub tag: NvNotifCStr,
    /// Optional deep-link URL returned with click events (empty = absent).
    #[nativeview_abi(offset64 = 80)]
    pub url: NvNotifCStr,
    /// URI of the first image attachment (empty = none).
    #[nativeview_abi(offset64 = 96)]
    pub image_uri: NvNotifCStr,
    /// Button actions (`action_count <= NV_MAX_NOTIFICATION_ACTIONS`).
    #[nativeview_abi(offset64 = 112)]
    pub actions: *const NvNotifCAction,
    /// Number of `actions`.
    #[nativeview_abi(offset64 = 120)]
    pub action_count: usize,
    /// Metadata entries (`data_count <= NV_MAX_NOTIFICATION_DATA_ENTRIES`).
    #[nativeview_abi(offset64 = 128)]
    pub data: *const NvNotifCDataEntry,
    /// Number of `data` entries.
    #[nativeview_abi(offset64 = 136)]
    pub data_count: usize,
    /// Delivery trigger (ignored unless `has_trigger != 0`).
    #[nativeview_abi(offset64 = 144)]
    pub trigger: NvNotifCTrigger,
    /// Application badge count (ignored unless `has_badge != 0`).
    #[nativeview_abi(offset64 = 160)]
    pub badge: u32,
    /// `NotificationUrgency` discriminant.
    #[nativeview_abi(offset64 = 164)]
    pub urgency: u8,
    /// Non-zero suppresses sound.
    #[nativeview_abi(offset64 = 165)]
    pub silent: u8,
    /// Non-zero when `trigger` is set.
    #[nativeview_abi(offset64 = 166)]
    pub has_trigger: u8,
    /// Non-zero when `badge` is set.
    #[nativeview_abi(offset64 = 167)]
    pub has_badge: u8,
    /// Optional live-session descriptor (`NULL` for standard notifications).
    #[nativeview_abi(offset64 = 168)]
    pub live: *const NvNotifCLive,
}

/// Interaction event (`NotificationEventRecord`) reported through [`NvNotifCEventCb`].
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 88)]
pub struct NvNotifCEvent {
    /// Notification identifier.
    #[nativeview_abi(offset = 0)]
    pub id: NvNotifCStr,
    /// Activated action identifier (empty for body clicks and dismissals).
    #[nativeview_abi(offset64 = 16)]
    pub action_id: NvNotifCStr,
    /// Deep-link URL carried by the notification (empty = none).
    #[nativeview_abi(offset64 = 32)]
    pub url: NvNotifCStr,
    /// Inline reply text (empty = none).
    #[nativeview_abi(offset64 = 48)]
    pub reply: NvNotifCStr,
    /// Metadata entries carried by the notification.
    #[nativeview_abi(offset64 = 64)]
    pub data: *const NvNotifCDataEntry,
    /// Number of `data` entries.
    #[nativeview_abi(offset64 = 72)]
    pub data_count: usize,
    /// Zero-based action index, or `0xFFFF_FFFF` for body clicks and dismissals.
    #[nativeview_abi(offset64 = 80)]
    pub action_index: u32,
    /// `NotificationEventKind` discriminant.
    #[nativeview_abi(offset64 = 84)]
    pub kind: u8,
    /// Non-zero when the notification came from a remote push.
    #[nativeview_abi(offset64 = 85)]
    pub is_remote: u8,
    /// Non-zero when the interaction brought the app to the foreground (body clicks and foreground
    /// actions); `0` for dismissals and background actions / inline replies.
    #[nativeview_abi(offset64 = 86)]
    pub foreground: u8,
    /// Reserved (always `0`).
    #[nativeview_abi(offset64 = 87)]
    pub reserved0: u8,
}

/// Pending scheduled notification summary (`PendingNotificationInfo`).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 48)]
pub struct NvNotifCPendingInfo {
    /// Notification identifier.
    #[nativeview_abi(offset = 0)]
    pub id: NvNotifCStr,
    /// Notification title.
    #[nativeview_abi(offset64 = 16)]
    pub title: NvNotifCStr,
    /// Next fire time in Unix epoch milliseconds UTC (valid when `has_next_fire != 0`).
    #[nativeview_abi(offset64 = 32)]
    pub next_fire_unix_ms: i64,
    /// Non-zero when `next_fire_unix_ms` is known.
    #[nativeview_abi(offset64 = 40)]
    pub has_next_fire: u8,
    /// Non-zero when the schedule repeats.
    #[nativeview_abi(offset64 = 41)]
    pub repeats: u8,
    /// Reserved (always `0`).
    #[nativeview_abi(offset64 = 42)]
    pub reserved0: u8,
    /// Reserved (always `0`).
    #[nativeview_abi(offset64 = 43)]
    pub reserved1: u8,
    /// Reserved (always `0`).
    #[nativeview_abi(offset64 = 44)]
    pub reserved2: u32,
}

/// Inbound remote push message (`PushMessageRecord`).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 96)]
pub struct NvNotifCPushMessage {
    /// Message identifier.
    #[nativeview_abi(offset = 0)]
    pub id: NvNotifCStr,
    /// Optional alert title (empty = none).
    #[nativeview_abi(offset64 = 16)]
    pub title: NvNotifCStr,
    /// Optional body (empty = none).
    #[nativeview_abi(offset64 = 32)]
    pub body: NvNotifCStr,
    /// Optional deep-link URL (empty = none).
    #[nativeview_abi(offset64 = 48)]
    pub url: NvNotifCStr,
    /// Payload entries.
    #[nativeview_abi(offset64 = 64)]
    pub data: *const NvNotifCDataEntry,
    /// Number of `data` entries.
    #[nativeview_abi(offset64 = 72)]
    pub data_count: usize,
    /// Reception time in Unix epoch milliseconds UTC.
    #[nativeview_abi(offset64 = 80)]
    pub received_unix_ms: i64,
    /// Non-zero for data-only messages.
    #[nativeview_abi(offset64 = 88)]
    pub silent: u8,
    /// Reserved (always `0`).
    #[nativeview_abi(offset64 = 89)]
    pub reserved0: u8,
    /// Reserved (always `0`).
    #[nativeview_abi(offset64 = 90)]
    pub reserved1: u16,
    /// Reserved (always `0`).
    #[nativeview_abi(offset64 = 92)]
    pub reserved2: u32,
}

/// Callback table handed to an OS core at creation. `ctx` must outlive the core.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 32)]
pub struct NvNotifCHostCallbacks {
    /// Opaque context forwarded to every callback.
    #[nativeview_abi(offset = 0)]
    pub ctx: *mut c_void,
    /// Interaction events.
    #[nativeview_abi(offset64 = 8)]
    pub on_event: Option<NvNotifCEventCb>,
    /// Inbound remote push messages.
    #[nativeview_abi(offset64 = 16)]
    pub on_push_message: Option<NvNotifCPushMessageCb>,
    /// Remote push endpoint rotations.
    #[nativeview_abi(offset64 = 24)]
    pub on_push_endpoint: Option<NvNotifCPushEndpointCb>,
}

/// Single-source descriptor rendered by `cargo xtask codegen abi`.
pub const NOTIFICATIONS_CORE_ABI_DESC: AbiFileDescriptor = AbiFileDescriptor {
    namespace: Some("NvNotificationsCoreAbi"),
    consts: &[],
    aliases: &[],
    callbacks: NOTIFICATIONS_CORE_ABI_CALLBACKS,
    enums: &[],
    records: &[
        AbiRecordDescriptor::Struct(<NvNotifCStr as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvNotifCAction as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvNotifCDataEntry as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvNotifCTrigger as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvNotifCLive as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvNotifCShowRequest as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvNotifCEvent as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvNotifCPendingInfo as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvNotifCPushMessage as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvNotifCHostCallbacks as NvStructSchema>::SCHEMA),
    ],
    vtables: &[],
};

impl NvNotifCStr {
    /// Absent / empty slice.
    pub const EMPTY: Self = Self {
        ptr: std::ptr::null(),
        len: 0,
    };

    /// Borrows `s` (empty strings map to [`Self::EMPTY`]).
    #[inline]
    pub fn borrow(s: &str) -> Self {
        if s.is_empty() {
            Self::EMPTY
        } else {
            Self {
                ptr: s.as_ptr(),
                len: s.len(),
            }
        }
    }

    /// Borrows an optional string (`None` maps to [`Self::EMPTY`]).
    #[inline]
    pub fn borrow_opt(s: Option<&str>) -> Self {
        s.map_or(Self::EMPTY, Self::borrow)
    }

    /// Reads the slice as UTF-8 (`None` when absent or invalid).
    ///
    /// # Safety
    /// `ptr` must be valid for `len` bytes for `'a`.
    #[inline]
    pub unsafe fn as_str<'a>(self) -> Option<&'a str> {
        if self.ptr.is_null() || self.len == 0 {
            return None;
        }
        // SAFETY: caller guarantees `ptr..ptr+len` is readable for `'a`.
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(self.ptr, self.len) }).ok()
    }
}

/// Record conversions for the C cores speaking this ABI: Linux (every record) and Windows (push
/// messages).
#[cfg(all(feature = "native", any(target_os = "linux", target_os = "windows")))]
mod convert {
    use super::{NvNotifCDataEntry, NvNotifCPushMessage};
    use crate::spec::{NotificationDataEntry, PushMessageRecord};
    #[cfg(target_os = "linux")]
    use {
        super::{
            NvNotifCAction, NvNotifCEvent, NvNotifCLive, NvNotifCShowRequest, NvNotifCStr,
            NvNotifCTrigger,
        },
        crate::contract::{MAX_NOTIFICATION_ACTIONS, MAX_NOTIFICATION_DATA_ENTRIES},
        crate::spec::{
            NotificationAttachmentKind, NotificationEventKind, NotificationEventRecord,
            NotificationRequest,
        },
    };

    /// Runs `f` with a borrowed C view of an already-sanitized `req`. The first image attachment
    /// becomes `image_uri`.
    #[cfg(target_os = "linux")]
    pub(crate) fn with_show_request<R>(
        req: &NotificationRequest,
        f: impl FnOnce(&NvNotifCShowRequest) -> R,
    ) -> R {
        const EMPTY_ACTION: NvNotifCAction = NvNotifCAction {
            id: NvNotifCStr::EMPTY,
            label: NvNotifCStr::EMPTY,
            foreground: 0,
            kind: 0,
            reserved0: 0,
            reserved1: 0,
        };
        const EMPTY_DATA: NvNotifCDataEntry = NvNotifCDataEntry {
            key: NvNotifCStr::EMPTY,
            value: NvNotifCStr::EMPTY,
        };
        let mut actions = [EMPTY_ACTION; MAX_NOTIFICATION_ACTIONS];
        let mut data = [EMPTY_DATA; MAX_NOTIFICATION_DATA_ENTRIES];
        let action_count = req.actions.len().min(MAX_NOTIFICATION_ACTIONS);
        for (slot, a) in actions.iter_mut().zip(&req.actions) {
            *slot = NvNotifCAction {
                id: NvNotifCStr::borrow(&a.id),
                label: NvNotifCStr::borrow(&a.label),
                foreground: u8::from(a.foreground),
                kind: a.kind as u8,
                ..EMPTY_ACTION
            };
        }
        let data_count = req.data.len().min(MAX_NOTIFICATION_DATA_ENTRIES);
        for (slot, e) in data.iter_mut().zip(&req.data) {
            *slot = NvNotifCDataEntry {
                key: NvNotifCStr::borrow(&e.key),
                value: NvNotifCStr::borrow(&e.value),
            };
        }
        let image = req
            .attachments
            .iter()
            .find(|a| a.kind == NotificationAttachmentKind::Image)
            .map(|a| a.uri.as_str());
        let trigger = req.trigger.as_ref();
        let c_live = req.live.as_ref().map(|l| {
            let prog = l.progress.as_ref();
            let timer = l.timer.as_ref();
            NvNotifCLive {
                rev: l.rev,
                compact_label: NvNotifCStr::borrow_opt(l.compact_label.as_deref()),
                timer_target_unix_ms: timer.map_or(0, |t| t.target_unix_ms),
                dismiss_after_epoch_s: l.dismiss_after_epoch_s.unwrap_or(0),
                stale_after_epoch_s: l.stale_after_epoch_s.unwrap_or(0),
                progress_value: prog.and_then(|p| p.value).unwrap_or(0.0),
                accent_rgba: prog.and_then(|p| p.accent_rgba).unwrap_or(0),
                phase: l.phase as u8,
                has_progress: u8::from(prog.is_some()),
                progress_indeterminate: u8::from(prog.is_some_and(|p| p.value.is_none())),
                has_accent: u8::from(prog.and_then(|p| p.accent_rgba).is_some()),
                has_timer: u8::from(timer.is_some()),
                timer_count_down: u8::from(timer.is_some_and(|t| t.count_down)),
                has_dismiss_after: u8::from(l.dismiss_after_epoch_s.is_some()),
                has_stale_after: u8::from(l.stale_after_epoch_s.is_some()),
            }
        });
        let c_req = NvNotifCShowRequest {
            id: NvNotifCStr::borrow(&req.id),
            title: NvNotifCStr::borrow(&req.title),
            body: NvNotifCStr::borrow(&req.body),
            subtitle: NvNotifCStr::borrow_opt(req.subtitle.as_deref()),
            tag: NvNotifCStr::borrow_opt(req.tag.as_deref()),
            url: NvNotifCStr::borrow_opt(req.url.as_deref()),
            image_uri: NvNotifCStr::borrow_opt(image),
            actions: if action_count > 0 {
                actions.as_ptr()
            } else {
                std::ptr::null()
            },
            action_count,
            data: if data_count > 0 {
                data.as_ptr()
            } else {
                std::ptr::null()
            },
            data_count,
            trigger: trigger.map_or_else(NvNotifCTrigger::default, |t| NvNotifCTrigger {
                value_i64: t.value_i64,
                kind: t.kind as u8,
                hour: t.hour,
                minute: t.minute,
                weekday: t.weekday,
                repeats: u8::from(t.repeats),
                exact: u8::from(t.exact),
                reserved0: 0,
                reserved1: 0,
            }),
            badge: req.badge.unwrap_or(0),
            urgency: req.urgency as u8,
            silent: u8::from(req.silent),
            has_trigger: u8::from(trigger.is_some()),
            has_badge: u8::from(req.badge.is_some()),
            live: c_live.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
        };
        f(&c_req)
    }

    /// # Safety
    /// `ptr` must be valid for `count` entries whose slices are readable.
    unsafe fn data_entries(
        ptr: *const NvNotifCDataEntry,
        count: usize,
    ) -> Option<Vec<NotificationDataEntry>> {
        if ptr.is_null() || count == 0 {
            return Some(Vec::new());
        }
        // SAFETY: guaranteed by the caller.
        let entries = unsafe { std::slice::from_raw_parts(ptr, count) };
        entries
            .iter()
            .map(|e| {
                // SAFETY: entry slices are valid per the caller contract.
                let key = unsafe { e.key.as_str() }?;
                // SAFETY: as above.
                let value = unsafe { e.value.as_str() }.unwrap_or("");
                Some(NotificationDataEntry {
                    key: key.to_owned(),
                    value: value.to_owned(),
                })
            })
            .collect()
    }

    fn owned(s: Option<&str>) -> Option<String> {
        s.map(str::to_owned)
    }

    #[cfg(target_os = "linux")]
    impl NvNotifCEvent {
        /// Owned record copy (`None` when the id, kind, or any slice is invalid).
        ///
        /// # Safety
        /// Every slice must be valid for the duration of the call.
        pub(crate) unsafe fn to_record(self) -> Option<NotificationEventRecord> {
            // SAFETY: every slice is valid for the duration of the call (caller contract).
            unsafe {
                Some(NotificationEventRecord {
                    kind: NotificationEventKind::from_repr(self.kind)?,
                    id: self.id.as_str()?.to_owned(),
                    action_id: owned(self.action_id.as_str()),
                    action_index: (self.action_index != u32::MAX).then_some(self.action_index),
                    reply_text: owned(self.reply.as_str()),
                    url: owned(self.url.as_str()),
                    data: data_entries(self.data, self.data_count)?,
                    is_remote: self.is_remote != 0,
                    foreground: self.foreground != 0,
                })
            }
        }
    }

    impl NvNotifCPushMessage {
        /// Owned record copy (`None` when the id or any slice is invalid).
        ///
        /// # Safety
        /// Every slice must be valid for the duration of the call.
        pub(crate) unsafe fn to_record(self) -> Option<PushMessageRecord> {
            // SAFETY: every slice is valid for the duration of the call (caller contract).
            unsafe {
                Some(PushMessageRecord {
                    id: self.id.as_str()?.to_owned(),
                    title: owned(self.title.as_str()),
                    body: owned(self.body.as_str()),
                    url: owned(self.url.as_str()),
                    silent: self.silent != 0,
                    data: data_entries(self.data, self.data_count)?,
                    received_unix_ms: self.received_unix_ms,
                })
            }
        }
    }
}

#[cfg(all(feature = "native", target_os = "linux"))]
pub(crate) use convert::with_show_request;
