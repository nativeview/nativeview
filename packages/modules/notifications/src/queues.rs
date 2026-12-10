//! Bounded FIFO queues for notification interaction events and inbound remote push messages.

use std::borrow::Cow;
use std::collections::VecDeque;

use nativeview_abi::NvModStatus;

use crate::contract::{MAX_NOTIFICATION_ACTIONS, MAX_PENDING_EVENTS};
use crate::spec::{
    NotificationDataEntry, NotificationEventKind, NotificationEventRecord, PushMessageRecord,
};
use crate::validate::{
    sanitize_body, sanitize_single_line, validate_notification_action_id, validate_notification_data,
    validate_notification_id, validate_notification_reply, validate_notification_url,
    validate_push_message,
};

/// Pushes `value` onto `entries`, evicting the oldest entry once [`MAX_PENDING_EVENTS`] is reached.
#[inline]
fn push_bounded<T>(entries: &mut VecDeque<T>, value: T) -> &T {
    if entries.len() >= MAX_PENDING_EVENTS {
        let _ = entries.pop_front();
    }
    entries.push_back(value);
    entries.back().expect("just pushed")
}

/// Bounded FIFO queue of [`NotificationEventRecord`] entries (capacity [`MAX_PENDING_EVENTS`]).
///
/// Evicts the oldest entry on overflow so unresponsive consumers never cause unbounded memory growth.
#[derive(Debug, Default)]
pub struct PendingNotificationEventQueue {
    entries: VecDeque<NotificationEventRecord>,
}

impl PendingNotificationEventQueue {
    /// Validates and normalizes `record`, enqueues it, and returns the stored record.
    ///
    /// Normalization clamps `action_index` to `0..MAX_NOTIFICATION_ACTIONS`, clears action fields and
    /// `foreground` on `Dismissed`, forces `foreground` for body clicks (every OS opens the app),
    /// clears `reply_text` unless `kind == Replied`, and strips control/Bidi characters
    /// from reply text (zero extra allocation when already clean). Callers forwarding the event to a
    /// push sink must emit the returned record so `poll_events` and the sink observe identical data.
    pub fn push_record(
        &mut self,
        mut record: NotificationEventRecord,
    ) -> Result<&NotificationEventRecord, NvModStatus> {
        validate_notification_id(&record.id)?;
        if let Some(action_id) = record.action_id.as_deref() {
            validate_notification_action_id(action_id)?;
        }
        if let Some(url) = record.url.as_deref() {
            validate_notification_url(url)?;
        }
        validate_notification_data(&record.data)?;

        match record.kind {
            NotificationEventKind::Clicked | NotificationEventKind::Replied => {
                record.action_index = record
                    .action_index
                    .filter(|&idx| (idx as usize) < MAX_NOTIFICATION_ACTIONS);
                if record.kind == NotificationEventKind::Clicked
                    && record.action_index.is_none()
                    && record.action_id.is_none()
                {
                    record.foreground = true;
                }
            }
            NotificationEventKind::Dismissed => {
                record.action_index = None;
                record.action_id = None;
                record.foreground = false;
            }
        }
        if record.kind != NotificationEventKind::Replied {
            record.reply_text = None;
        }
        if let Some(reply) = record.reply_text.as_mut() {
            validate_notification_reply(reply)?;
            if let Cow::Owned(clean) = sanitize_body(reply) {
                *reply = clean;
            }
        }
        Ok(push_bounded(&mut self.entries, record))
    }

    /// Atomically drains all queued events in FIFO order.
    pub fn drain_all(&mut self) -> Vec<NotificationEventRecord> {
        self.entries.drain(..).collect()
    }

    /// Returns the number of currently queued events.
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

/// Bounded FIFO queue of inbound [`PushMessageRecord`] entries (capacity [`MAX_PENDING_EVENTS`]).
#[derive(Debug, Default)]
pub struct PendingPushMessageQueue {
    entries: VecDeque<PushMessageRecord>,
}

impl PendingPushMessageQueue {
    /// Validates and enqueues a remote push message, evicting the oldest entry on overflow, and
    /// returns the stored message.
    pub fn push_message(
        &mut self,
        mut msg: PushMessageRecord,
    ) -> Result<&PushMessageRecord, NvModStatus> {
        validate_push_message(&msg)?;
        // Remote payloads are untrusted: strip control/Bidi characters like notification text.
        if let Some(title) = msg.title.as_mut()
            && let Cow::Owned(clean) = sanitize_single_line(title)
        {
            *title = clean;
        }
        if let Some(body) = msg.body.as_mut()
            && let Cow::Owned(clean) = sanitize_body(body)
        {
            *body = clean;
        }
        Ok(push_bounded(&mut self.entries, msg))
    }

    /// Atomically drains all queued push messages in FIFO order.
    pub fn drain_all(&mut self) -> Vec<PushMessageRecord> {
        self.entries.drain(..).collect()
    }

    /// Returns the number of currently queued push messages.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no push messages are queued.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Helper to construct a [`NotificationDataEntry`] cleanly.
#[inline]
pub fn data_entry(key: impl Into<String>, value: impl Into<String>) -> NotificationDataEntry {
    NotificationDataEntry {
        key: key.into(),
        value: value.into(),
    }
}
