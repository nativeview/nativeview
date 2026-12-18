use std::collections::BTreeMap;
use std::sync::Arc;

use nativeview_abi::SurfaceId;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::error::InteropError;

/// C-friendly numeric channel identifier avoiding repeated string hashing across FFI boundaries.
pub type ChannelId = u32;

/// Unique identifier for an active subscription on [`NvChannelBus`].
pub use crate::error::SubscriptionId;

/// Well-known built-in topic name for theme updates (`"theme"`).
pub const TOPIC_THEME: &str = "theme";
/// Well-known built-in topic name for locale updates (`"locale"`).
pub const TOPIC_LOCALE: &str = "locale";
/// Well-known built-in topic name for authentication state (`"auth"`).
pub const TOPIC_AUTH: &str = "auth";
/// Well-known built-in topic name for navigation events (`"navigation"`).
pub const TOPIC_NAVIGATION: &str = "navigation";

/// Stable numeric [`ChannelId`] reserved for [`TOPIC_THEME`] (`1`).
pub const CHANNEL_ID_THEME: ChannelId = 1;
/// Stable numeric [`ChannelId`] reserved for [`TOPIC_LOCALE`] (`2`).
pub const CHANNEL_ID_LOCALE: ChannelId = 2;
/// Stable numeric [`ChannelId`] reserved for [`TOPIC_AUTH`] (`3`).
pub const CHANNEL_ID_AUTH: ChannelId = 3;
/// Stable numeric [`ChannelId`] reserved for [`TOPIC_NAVIGATION`] (`4`).
pub const CHANNEL_ID_NAVIGATION: ChannelId = 4;
const FIRST_CUSTOM_CHANNEL_ID: ChannelId = 100;

/// Wire encoding of a [`ChannelMessage`] payload.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PayloadEncoding {
    /// Opaque binary payload bytes.
    Binary = 0,
}

/// Zero-copy shared payload bytes delivered to every subscriber on a topic without per-subscriber clones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelPayload(Arc<[u8]>);

impl ChannelPayload {
    /// Wraps an `Arc<[u8]>` (or value convertible into one) as a shared payload.
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self(bytes.into())
    }

    /// Converts an owned `Vec<u8>` into a shared [`ChannelPayload`] in a single allocation.
    pub fn from_vec(bytes: Vec<u8>) -> Self {
        Self(Arc::from(bytes.as_slice()))
    }

    /// Copies a byte slice once into a shared [`ChannelPayload`].
    pub fn from_slice(bytes: &[u8]) -> Self {
        Self(Arc::from(bytes))
    }

    /// Borrows the underlying payload bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Returns the payload length in bytes.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` when the payload contains zero bytes.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Raw pointer equality check useful for asserting zero-copy fan-out across subscribers.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Message published on [`NvChannelBus`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelMessage {
    /// Stable numeric channel identifier.
    pub channel_id: ChannelId,
    /// Human-readable topic name.
    pub topic: String,
    /// Monotonically increasing per-channel sequence number.
    pub seq: u64,
    /// Optional surface that published this message.
    pub sender_surface: Option<SurfaceId>,
    /// Wire encoding of `payload`.
    pub encoding: PayloadEncoding,
    /// Zero-copy shared binary payload.
    pub payload: ChannelPayload,
}

impl ChannelMessage {
    /// Borrows the raw payload bytes carried by this message.
    pub fn as_bytes(&self) -> &[u8] {
        self.payload.as_bytes()
    }
}

type SubscriberCallback = Arc<dyn Fn(&ChannelMessage) + Send + Sync + 'static>;

struct SubscriptionEntry {
    id: SubscriptionId,
    owner_surface: Option<SurfaceId>,
    callback: SubscriberCallback,
}

struct ChannelState {
    id: ChannelId,
    topic: String,
    seq: u64,
    retained: Option<ChannelMessage>,
    subscribers: Vec<SubscriptionEntry>,
}

/// Binary pub/sub and shared-state channel registry.
///
/// Replaces O(N^2) ad-hoc framework bridges with a single O(N) bus shared across
/// Rust, React Native, Flutter, SwiftUI, Jetpack Compose, and Web WASM.
pub struct NvChannelBus {
    next_custom_id: ChannelId,
    next_sub_id: SubscriptionId,
    topic_to_id: BTreeMap<String, ChannelId>,
    channels: BTreeMap<ChannelId, ChannelState>,
    sub_to_channel: BTreeMap<SubscriptionId, ChannelId>,
}

impl Default for NvChannelBus {
    fn default() -> Self {
        Self::new()
    }
}

impl NvChannelBus {
    /// Creates a new [`NvChannelBus`] pre-populated with the built-in well-known topics.
    pub fn new() -> Self {
        let mut bus = Self {
            next_custom_id: FIRST_CUSTOM_CHANNEL_ID,
            next_sub_id: 1,
            topic_to_id: BTreeMap::new(),
            channels: BTreeMap::new(),
            sub_to_channel: BTreeMap::new(),
        };
        for (id, topic) in [
            (CHANNEL_ID_THEME, TOPIC_THEME),
            (CHANNEL_ID_LOCALE, TOPIC_LOCALE),
            (CHANNEL_ID_AUTH, TOPIC_AUTH),
            (CHANNEL_ID_NAVIGATION, TOPIC_NAVIGATION),
        ] {
            bus.register_builtin_channel(id, topic);
        }
        bus
    }

    fn register_builtin_channel(&mut self, id: ChannelId, topic: &str) {
        self.topic_to_id.insert(topic.to_owned(), id);
        self.channels.insert(
            id,
            ChannelState {
                id,
                topic: topic.to_owned(),
                seq: 0,
                retained: None,
                subscribers: Vec::new(),
            },
        );
    }

    /// Resolves an existing topic to its numeric [`ChannelId`], or registers a new custom channel.
    pub fn ensure_channel(&mut self, topic: &str) -> Result<ChannelId, InteropError> {
        let trimmed = topic.trim();
        if trimmed.is_empty() {
            return Err(InteropError::InvalidTopic("topic must not be empty".into()));
        }
        if let Some(&existing) = self.topic_to_id.get(trimmed) {
            return Ok(existing);
        }
        let id = self.next_custom_id;
        self.next_custom_id = self.next_custom_id.saturating_add(1);
        self.topic_to_id.insert(trimmed.to_owned(), id);
        self.channels.insert(
            id,
            ChannelState {
                id,
                topic: trimmed.to_owned(),
                seq: 0,
                retained: None,
                subscribers: Vec::new(),
            },
        );
        Ok(id)
    }

    /// Looks up the numeric [`ChannelId`] registered for `topic`, if any.
    pub fn channel_id(&self, topic: &str) -> Option<ChannelId> {
        self.topic_to_id.get(topic).copied()
    }

    /// Looks up the topic string registered under `channel_id`, if any.
    pub fn topic_for(&self, channel_id: ChannelId) -> Option<&str> {
        self.channels.get(&channel_id).map(|c| c.topic.as_str())
    }

    /// Returns all currently registered topic names in sorted order.
    pub fn topics(&self) -> Vec<&str> {
        self.topic_to_id.keys().map(String::as_str).collect()
    }

    /// Returns the number of active subscribers on `topic` (`0` if unregistered).
    pub fn subscriber_count(&self, topic: &str) -> usize {
        self.channel_id(topic)
            .and_then(|id| self.channels.get(&id))
            .map(|c| c.subscribers.len())
            .unwrap_or(0)
    }

    /// Subscribes to `topic` (creating it if needed). When `replay_retained` is `true` and the
    /// channel has retained shared state, `handler` is invoked immediately with that snapshot.
    pub fn subscribe<F>(
        &mut self,
        topic: &str,
        owner_surface: Option<SurfaceId>,
        replay_retained: bool,
        handler: F,
    ) -> Result<SubscriptionId, InteropError>
    where
        F: Fn(&ChannelMessage) + Send + Sync + 'static,
    {
        let channel_id = self.ensure_channel(topic)?;
        self.subscribe_by_id(channel_id, owner_surface, replay_retained, handler)
    }

    /// Subscribes directly using a C-friendly [`ChannelId`].
    pub fn subscribe_by_id<F>(
        &mut self,
        channel_id: ChannelId,
        owner_surface: Option<SurfaceId>,
        replay_retained: bool,
        handler: F,
    ) -> Result<SubscriptionId, InteropError>
    where
        F: Fn(&ChannelMessage) + Send + Sync + 'static,
    {
        let cb: SubscriberCallback = Arc::new(handler);
        let retained_snapshot = {
            let channel = self
                .channels
                .get_mut(&channel_id)
                .ok_or(InteropError::ChannelNotFound(channel_id))?;
            let sub_id = self.next_sub_id;
            self.next_sub_id = self.next_sub_id.saturating_add(1);
            channel.subscribers.push(SubscriptionEntry {
                id: sub_id,
                owner_surface,
                callback: Arc::clone(&cb),
            });
            self.sub_to_channel.insert(sub_id, channel_id);
            (sub_id, if replay_retained { channel.retained.clone() } else { None })
        };

        if let Some(msg) = retained_snapshot.1 {
            cb(&msg);
        }

        Ok(retained_snapshot.0)
    }

    /// Unsubscribes a single subscription by ID.
    pub fn unsubscribe(&mut self, subscription_id: SubscriptionId) -> Result<(), InteropError> {
        let channel_id = self
            .sub_to_channel
            .remove(&subscription_id)
            .ok_or(InteropError::SubscriptionNotFound(subscription_id))?;
        if let Some(channel) = self.channels.get_mut(&channel_id) {
            channel.subscribers.retain(|s| s.id != subscription_id);
        }
        Ok(())
    }

    /// Removes every subscription owned by `surface_id` across all channels (leak-free teardown).
    pub fn unsubscribe_surface(&mut self, surface_id: SurfaceId) -> usize {
        let mut removed = 0usize;
        for channel in self.channels.values_mut() {
            let before = channel.subscribers.len();
            channel.subscribers.retain(|s| {
                let keep = s.owner_surface != Some(surface_id);
                if !keep {
                    self.sub_to_channel.remove(&s.id);
                }
                keep
            });
            removed += before - channel.subscribers.len();
        }
        removed
    }

    /// Publishes zero-copy binary bytes to `topic`. Returns the number of notified subscribers.
    pub fn publish_bytes(
        &mut self,
        topic: &str,
        sender_surface: Option<SurfaceId>,
        payload: ChannelPayload,
        retain: bool,
    ) -> Result<usize, InteropError> {
        let channel_id = self.ensure_channel(topic)?;
        self.publish_by_id(
            channel_id,
            sender_surface,
            PayloadEncoding::Binary,
            payload,
            retain,
        )
    }

    /// Publishes directly by C-friendly [`ChannelId`].
    pub fn publish_by_id(
        &mut self,
        channel_id: ChannelId,
        sender_surface: Option<SurfaceId>,
        encoding: PayloadEncoding,
        payload: ChannelPayload,
        retain: bool,
    ) -> Result<usize, InteropError> {
        self.publish_by_id_with(channel_id, sender_surface, encoding, retain, || payload)
    }

    /// Publishes a borrowed byte slice directly by C-friendly [`ChannelId`].
    ///
    /// Performs zero heap allocations when `retain` is `false` and the channel has no active
    /// subscribers; otherwise copies `payload` once into a shared [`ChannelPayload`].
    pub fn publish_slice_by_id(
        &mut self,
        channel_id: ChannelId,
        sender_surface: Option<SurfaceId>,
        encoding: PayloadEncoding,
        payload: &[u8],
        retain: bool,
    ) -> Result<usize, InteropError> {
        self.publish_by_id_with(channel_id, sender_surface, encoding, retain, || {
            ChannelPayload::from_slice(payload)
        })
    }

    fn publish_by_id_with(
        &mut self,
        channel_id: ChannelId,
        sender_surface: Option<SurfaceId>,
        encoding: PayloadEncoding,
        retain: bool,
        make_payload: impl FnOnce() -> ChannelPayload,
    ) -> Result<usize, InteropError> {
        const INLINE_SUBS: usize = 8;
        let mut inline_cbs: [Option<SubscriberCallback>; INLINE_SUBS] = [const { None }; INLINE_SUBS];
        let mut inline_len = 0usize;
        let mut overflow_cbs: Vec<SubscriberCallback> = Vec::new();

        let msg = {
            let channel = self
                .channels
                .get_mut(&channel_id)
                .ok_or(InteropError::ChannelNotFound(channel_id))?;
            channel.seq = channel.seq.saturating_add(1);
            if !retain && channel.subscribers.is_empty() {
                return Ok(0);
            }
            let msg = ChannelMessage {
                channel_id: channel.id,
                topic: channel.topic.clone(),
                seq: channel.seq,
                sender_surface,
                encoding,
                payload: make_payload(),
            };
            if retain {
                channel.retained = Some(msg.clone());
            }
            for sub in &channel.subscribers {
                if inline_len < INLINE_SUBS {
                    inline_cbs[inline_len] = Some(Arc::clone(&sub.callback));
                    inline_len += 1;
                } else {
                    overflow_cbs.push(Arc::clone(&sub.callback));
                }
            }
            msg
        };

        for cb in inline_cbs.iter().take(inline_len).flatten() {
            cb(&msg);
        }
        for cb in &overflow_cbs {
            cb(&msg);
        }
        Ok(inline_len + overflow_cbs.len())
    }

    /// Returns the latest retained shared-state message for `topic`, if any.
    pub fn retained(&self, topic: &str) -> Option<&ChannelMessage> {
        let id = self.channel_id(topic)?;
        self.channels.get(&id)?.retained.as_ref()
    }
}
