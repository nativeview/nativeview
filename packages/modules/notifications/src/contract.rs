//! Shared notification validation policy, control-character sanitization, and bounded event queue.
//!
//! Every notification ingress passes through [`NotificationsRules`] (`contract = "crate::NotificationsRules"`),
//! ensuring identical bounds and UTF-8 / control-character safety across Rust, Apple, Linux, Windows,
//! Android, and Web leaves.

use std::borrow::Cow;
use std::collections::VecDeque;

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::NvModStatus;

use crate::spec::{
    NotificationEventKind, NotificationEventRecord, NotificationRequest, NotificationsContract,
};

nativeview_abi::nv_policy! {
    /// Shared notification event queue capacity consumed by host leaves (`nativeview_notifications::contract`).
    pub policy NOTIFICATIONS_POLICY = "notifications" in PolicyHome::Module("notifications"), consumers [
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/notifications/web/js/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/notifications/android/src/main/java/io/github/nativeview/notifications/",
        },
    ];
    /// Maximum number of queued click/dismiss events retained per host; oldest evicted on overflow.
    pub const MAX_NOTIFICATION_PENDING_EVENTS: usize = 64;
}

/// Maximum UTF-8 byte length of a notification identifier (`id`).
pub const MAX_NOTIFICATION_ID_BYTES: usize = 128;
/// Maximum UTF-8 byte length of a notification title (`title`).
pub const MAX_NOTIFICATION_TITLE_BYTES: usize = 256;
/// Maximum UTF-8 byte length of a notification body (`body`).
pub const MAX_NOTIFICATION_BODY_BYTES: usize = 2_048;
/// Maximum UTF-8 byte length of an optional notification subtitle (`subtitle`).
pub const MAX_NOTIFICATION_SUBTITLE_BYTES: usize = 256;
/// Maximum UTF-8 byte length of an optional grouping tag (`tag`).
pub const MAX_NOTIFICATION_TAG_BYTES: usize = 128;
/// Maximum number of action button labels per notification.
pub const MAX_NOTIFICATION_ACTION_LABELS: usize = 4;
/// Maximum UTF-8 byte length of a single action button label.
pub const MAX_NOTIFICATION_ACTION_LABEL_BYTES: usize = 64;
/// Maximum number of queued click/dismiss events retained in [`PendingNotificationEventQueue`].
pub const MAX_PENDING_EVENTS: usize = MAX_NOTIFICATION_PENDING_EVENTS;

#[inline]
const fn is_ascii_control(b: u8) -> bool {
    b < 0x20 || b == 0x7F
}

#[inline]
const fn is_body_disallowed_control(b: u8) -> bool {
    (b < 0x20 && b != b'\n' && b != b'\t') || b == 0x7F
}

#[inline]
const fn is_id_byte_disallowed(b: u8) -> bool {
    b <= 0x20 || b == 0x7F
}

/// Strips ASCII control characters from single-line notification text (`title`, `subtitle`, action labels).
///
/// Zero-allocation fast path: returns [`Cow::Borrowed`] whenever `input` contains no control bytes.
#[inline]
pub fn sanitize_single_line(input: &str) -> Cow<'_, str> {
    if !input.bytes().any(is_ascii_control) {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_ascii() && is_ascii_control(ch as u8) {
            continue;
        }
        out.push(ch);
    }
    Cow::Owned(out)
}

/// Strips disallowed ASCII control characters from notification `body` text while preserving `\n` and `\t`.
///
/// Zero-allocation fast path: returns [`Cow::Borrowed`] whenever `input` is already clean.
#[inline]
pub fn sanitize_body(input: &str) -> Cow<'_, str> {
    if !input.bytes().any(is_body_disallowed_control) {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_ascii() && is_body_disallowed_control(ch as u8) {
            continue;
        }
        out.push(ch);
    }
    Cow::Owned(out)
}

/// Validates a notification identifier (`id`) with zero heap allocation on both success and failure.
///
/// Requires `1..=MAX_NOTIFICATION_ID_BYTES` UTF-8 bytes and no ASCII whitespace or control bytes.
#[inline]
pub fn validate_notification_id(id: &str) -> Result<&str, NvModStatus> {
    if id.is_empty() || id.len() > MAX_NOTIFICATION_ID_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    if id.bytes().any(is_id_byte_disallowed) {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(id)
}

/// Validates an optional grouping tag with zero heap allocation on both success and failure.
#[inline]
pub fn validate_notification_tag(tag: &str) -> Result<&str, NvModStatus> {
    if tag.is_empty() || tag.len() > MAX_NOTIFICATION_TAG_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    if tag.bytes().any(is_id_byte_disallowed) {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(tag)
}

/// Validates raw UTF-8 bytes as a valid notification identifier (zero heap allocation).
#[inline]
pub fn validate_notification_id_utf8(bytes: &[u8]) -> Result<&str, NvModStatus> {
    let s = std::str::from_utf8(bytes).map_err(|_| NvModStatus::InvalidArg)?;
    validate_notification_id(s)
}

/// Validates a [`NotificationRequest`] without allocating on either the valid or error path.
///
/// Rejects invalid IDs, empty/oversized titles, oversized bodies/subtitles/tags, embedded NUL bytes,
/// too many action labels, or empty/oversized action labels.
#[inline]
pub fn validate_notification_request(req: &NotificationRequest) -> Result<(), NvModStatus> {
    validate_notification_id(&req.id)?;

    if req.title.len() > MAX_NOTIFICATION_TITLE_BYTES || req.title.as_bytes().contains(&0) {
        return Err(NvModStatus::InvalidArg);
    }
    let has_visible_title = req
        .title
        .bytes()
        .any(|b| !is_ascii_control(b) && b != b' ');
    if !has_visible_title {
        return Err(NvModStatus::InvalidArg);
    }

    if req.body.len() > MAX_NOTIFICATION_BODY_BYTES || req.body.as_bytes().contains(&0) {
        return Err(NvModStatus::InvalidArg);
    }

    if let Some(subtitle) = req.subtitle.as_deref()
        && (subtitle.len() > MAX_NOTIFICATION_SUBTITLE_BYTES || subtitle.as_bytes().contains(&0))
    {
        return Err(NvModStatus::InvalidArg);
    }

    if let Some(tag) = req.tag.as_deref() {
        validate_notification_tag(tag)?;
    }

    if req.action_labels.len() > MAX_NOTIFICATION_ACTION_LABELS {
        return Err(NvModStatus::InvalidArg);
    }
    for label in &req.action_labels {
        if label.len() > MAX_NOTIFICATION_ACTION_LABEL_BYTES || label.as_bytes().contains(&0) {
            return Err(NvModStatus::InvalidArg);
        }
        let has_visible_label = label
            .bytes()
            .any(|b| !is_ascii_control(b) && b != b' ');
        if !has_visible_label {
            return Err(NvModStatus::InvalidArg);
        }
    }

    Ok(())
}

/// Validates `req` and strips disallowed ASCII control characters in place.
///
/// On already-clean requests, performs zero extra heap allocations.
pub fn sanitize_notification_request(
    mut req: NotificationRequest,
) -> Result<NotificationRequest, NvModStatus> {
    validate_notification_request(&req)?;

    if let Cow::Owned(clean) = sanitize_single_line(&req.title) {
        req.title = clean;
    }
    if let Cow::Owned(clean) = sanitize_body(&req.body) {
        req.body = clean;
    }
    if let Some(subtitle) = req.subtitle.as_mut()
        && let Cow::Owned(clean) = sanitize_single_line(subtitle)
    {
        *subtitle = clean;
    }
    for label in &mut req.action_labels {
        if let Cow::Owned(clean) = sanitize_single_line(label) {
            *label = clean;
        }
    }
    Ok(req)
}

/// Spec contract (`contract = "crate::NotificationsRules"`): enforces single-source validation and
/// control-character sanitization before every `schedule_or_show` and `cancel` call across all
/// platform leaves and in-process callers.
#[derive(Debug, Clone, Copy, Default)]
pub struct NotificationsRules;

impl NotificationsContract for NotificationsRules {
    #[inline]
    fn schedule_or_show(
        request: NotificationRequest,
        mut next: impl FnMut(NotificationRequest) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        let clean = sanitize_notification_request(request)?;
        next(clean)
    }

    #[inline]
    fn cancel_notification(
        id: &str,
        mut next: impl FnMut(&str) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        next(validate_notification_id(id)?)
    }
}

/// Bounded FIFO queue of [`NotificationEventRecord`] entries (capacity [`MAX_PENDING_EVENTS`]).
///
/// Evicts the oldest entry on overflow so unresponsive consumers never cause unbounded memory growth.
#[derive(Debug, Default)]
pub struct PendingNotificationEventQueue {
    entries: VecDeque<NotificationEventRecord>,
}

impl PendingNotificationEventQueue {
    /// Enqueues a click or dismiss event if `id` passes [`validate_notification_id`].
    pub fn push_event(
        &mut self,
        kind: NotificationEventKind,
        id: &str,
        action_index: Option<u32>,
    ) -> Result<(), NvModStatus> {
        let valid_id = validate_notification_id(id)?;
        let action_index = match kind {
            NotificationEventKind::Clicked => action_index,
            NotificationEventKind::Dismissed => None,
        };
        if self.entries.len() >= MAX_PENDING_EVENTS {
            self.entries.pop_front();
        }
        self.entries.push_back(NotificationEventRecord {
            kind,
            id: valid_id.to_owned(),
            action_index,
        });
        Ok(())
    }

    /// Drains all pending events in FIFO order. Returns an empty `Vec` with zero allocation when empty.
    #[inline]
    pub fn drain_all(&mut self) -> Vec<NotificationEventRecord> {
        if self.entries.is_empty() {
            return Vec::new();
        }
        self.entries.drain(..).collect()
    }

    /// Returns the number of queued events.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no events are queued.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
