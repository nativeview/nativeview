//! Bounded FIFO queues for notification interaction events and inbound remote push messages.

use std::collections::VecDeque;

use nativeview_abi::NvModStatus;

use crate::contract::{MAX_NOTIFICATION_ACTIONS, MAX_PENDING_EVENTS};
use crate::spec::{
    NotificationDataEntry, NotificationEventKind, NotificationEventRecord, PushMessageRecord,
};
use crate::validate::{
    sanitize_body, validate_notification_action_id, validate_notification_data,
    validate_notification_id, validate_notification_reply, validate_notification_url,
};

/// Bounded FIFO queue of [`NotificationEventRecord`] entries (capacity [`MAX_PENDING_EVENTS`]).
///
/// Evicts the oldest entry on overflow so unresponsive consumers never cause unbounded memory growth.
#[derive(Debug, Default)]
pub struct PendingNotificationEventQueue {
    entries: VecDeque<NotificationEventRecord>,
}

impl PendingNotificationEventQueue {
    /// Enqueues a rich [`NotificationEventRecord`] after validating its fields.
    pub fn push_record(&mut self, mut record: NotificationEventRecord) -> Result<(), NvModStatus> {
        validate_notification_id(&record.id)?;
        if let Some(action_id) = record.action_id.as_deref() {
            validate_notification_action_id(action_id)?;
        }
        if let Some(url) = record.url.as_deref() {
            validate_notification_url(url)?;
        }
        validate_notification_data(&record.data)?;

        record.action_index = match record.kind {
            NotificationEventKind::Clicked | NotificationEventKind::Replied => record
                .action_index
                .filter(|&idx| (idx as usize) < MAX_NOTIFICATION_ACTIONS),
            NotificationEventKind::Dismissed => None,
        };
        if record.kind == NotificationEventKind::Dismissed {
            record.action_id = None;
            record.reply_text = None;
        }
        if let Some(reply) = record.reply_text.take() {
            validate_notification_reply(&reply)?;
            record.reply_text = Some(sanitize_body(&reply).into_owned());
        }

        if self.entries.len() >= MAX_PENDING_EVENTS {
            let _ = self.entries.pop_front();
        }
        self.entries.push_back(record);
        Ok(())
    }

    /// Convenience helper enqueuing a simple click or dismiss event by `id` and optional `action_index`.
    pub fn push_event(
        &mut self,
        kind: NotificationEventKind,
        id: &str,
        action_index: Option<u32>,
    ) -> Result<(), NvModStatus> {
        self.push_record(NotificationEventRecord {
            kind,
            id: id.to_owned(),
            action_id: None,
            action_index,
            reply_text: None,
            url: None,
            data: Vec::new(),
            is_remote: false,
        })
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
    /// Enqueues a remote push message, evicting the oldest entry on overflow.
    pub fn push_message(&mut self, msg: PushMessageRecord) -> Result<(), NvModStatus> {
        validate_notification_id(&msg.id)?;
        if let Some(url) = msg.url.as_deref() {
            validate_notification_url(url)?;
        }
        validate_notification_data(&msg.data)?;
        if self.entries.len() >= MAX_PENDING_EVENTS {
            let _ = self.entries.pop_front();
        }
        self.entries.push_back(msg);
        Ok(())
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
