//! Record conversions for the C cores speaking the notifications C ABI: Linux (every record)
//! and Windows (push messages).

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
