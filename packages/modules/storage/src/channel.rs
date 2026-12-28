//! Cross-tab / multi-window reactive pub-sub [`BroadcastChannel`] API.
//!
//! - On native hosts, [`BroadcastChannel`] delivers messages across endpoints sharing a
//!   [`LocalBroadcastHub`] (process-wide [`LocalBroadcastHub::global`] or an isolated test hub).
//! - On Web (`wasm32`), `nativeview_storage_web::BrowserBroadcastChannel` uses native
//!   `BroadcastChannel` with an automatic `window.addEventListener("storage", ...)` fallback.
//! - Matches the W3C `BroadcastChannel` contract: posting on an endpoint delivers to all **other**
//!   open endpoints on the same channel name (never echoing back to the sender endpoint), and
//!   dropping a [`BroadcastSubscription`] or [`BroadcastChannel`] unsubscribes immediately with
//!   zero leaked listeners, zero lock-held callback drops, and zero heap allocations on 0- or
//!   1-subscriber `post(payload)` delivery.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::StorageError;

/// Maximum channel name length in bytes.
pub const MAX_CHANNEL_NAME_LEN: usize = 128;
/// Maximum payload size per broadcast message (4 MiB).
pub const MAX_BROADCAST_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

/// Validates a broadcast channel name (non-empty, bounded, ASCII printable without control chars).
pub fn validate_channel_name(name: &str) -> Result<(), StorageError> {
    if name.is_empty() || name.len() > MAX_CHANNEL_NAME_LEN {
        return Err(StorageError::InvalidArg(format!(
            "broadcast channel name length must be 1..={MAX_CHANNEL_NAME_LEN}"
        )));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
    {
        return Err(StorageError::InvalidArg(
            "broadcast channel name must contain only ASCII [A-Za-z0-9._:/-]".into(),
        ));
    }
    Ok(())
}

/// Validates a broadcast payload byte size against [`MAX_BROADCAST_PAYLOAD_BYTES`].
pub fn validate_broadcast_payload_len(len: usize) -> Result<(), StorageError> {
    if len > MAX_BROADCAST_PAYLOAD_BYTES {
        return Err(StorageError::QuotaExceeded(format!(
            "broadcast payload ({len} bytes) exceeds limit {MAX_BROADCAST_PAYLOAD_BYTES}"
        )));
    }
    Ok(())
}

/// Typed payload carried by a [`BroadcastMessage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BroadcastPayload {
    Text(String),
    Bytes(Vec<u8>),
}

impl BroadcastPayload {
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            Self::Bytes(_) => None,
        }
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Text(s) => s.as_bytes(),
            Self::Bytes(b) => b.as_slice(),
        }
    }

    #[must_use]
    pub fn byte_len(&self) -> usize { self.as_bytes().len() }

    #[must_use]
    pub fn is_empty(&self) -> bool { self.as_bytes().is_empty() }
}

/// Typed broadcast channel endpoint / sender identifier (`#[repr(transparent)]` over `u64`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct BroadcastEndpointId(pub u64);

impl BroadcastEndpointId {
    /// Returns the underlying `u64` endpoint identifier.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u64 { self.0 }

    /// Returns the underlying `u64` endpoint identifier.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u64 { self.0 }
}

impl From<u64> for BroadcastEndpointId {
    #[inline(always)]
    fn from(id: u64) -> Self { Self(id) }
}

impl core::fmt::Display for BroadcastEndpointId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct BroadcastSubId(u64);

/// Delivered message received by a [`BroadcastChannel`] subscriber.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroadcastMessage {
    /// Reference-counted channel name (`Arc::clone` avoids per-delivery String allocations).
    pub channel: Arc<str>,
    pub sender_id: BroadcastEndpointId,
    pub payload: BroadcastPayload,
}

type SubscriberCallback = Arc<dyn Fn(BroadcastMessage) + Send + Sync>;

struct SubscriberEntry {
    sub_id: u64,
    endpoint_id: u64,
    callback: SubscriberCallback,
}

enum DispatchTargets {
    None,
    One(SubscriberCallback),
    Many(Vec<SubscriberCallback>),
}

#[derive(Default)]
struct HubState {
    open_endpoints: HashSet<u64>,
    channels: HashMap<Arc<str>, Vec<SubscriberEntry>>,
}

/// Intra-process reactive pub-sub hub backing native [`BroadcastChannel`] endpoints.
pub struct LocalBroadcastHub {
    next_id: AtomicU64,
    state: Mutex<HubState>,
}

impl Default for LocalBroadcastHub {
    fn default() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            state: Mutex::new(HubState::default()),
        }
    }
}

impl LocalBroadcastHub {
    #[must_use]
    pub fn global() -> Arc<Self> {
        static GLOBAL: OnceLock<Arc<LocalBroadcastHub>> = OnceLock::new();
        Arc::clone(GLOBAL.get_or_init(|| Arc::new(Self::default())))
    }

    #[must_use]
    pub fn new() -> Arc<Self> { Arc::new(Self::default()) }

    #[must_use]
    pub fn active_channels(&self) -> usize { self.lock().channels.len() }

    #[must_use]
    pub fn subscriber_count(&self, channel: &str) -> usize {
        self.lock().channels.get(channel).map_or(0, Vec::len)
    }

    fn open_endpoint(&self) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.lock().open_endpoints.insert(id);
        id
    }

    fn is_endpoint_open(&self, endpoint_id: u64) -> bool {
        self.lock().open_endpoints.contains(&endpoint_id)
    }

    fn add_subscriber_if_open(
        &self,
        channel: &Arc<str>,
        endpoint_id: u64,
        callback: SubscriberCallback,
    ) -> Result<u64, StorageError> {
        let sub_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut guard = self.lock();
        if !guard.open_endpoints.contains(&endpoint_id) {
            return Err(StorageError::Unavailable(format!("broadcast channel '{channel}' is closed")));
        }
        guard
            .channels
            .entry(Arc::clone(channel))
            .or_default()
            .push(SubscriberEntry { sub_id, endpoint_id, callback });
        Ok(sub_id)
    }

    fn remove_subscriber(&self, channel: &str, sub_id: u64) {
        let removed = {
            let mut guard = self.lock();
            let mut dropped = None;
            if let Some(list) = guard.channels.get_mut(channel) {
                if let Some(pos) = list.iter().position(|e| e.sub_id == sub_id) {
                    dropped = Some(list.swap_remove(pos));
                }
                if list.is_empty() {
                    guard.channels.remove(channel);
                }
            }
            dropped
        };
        drop(removed);
    }

    fn close_endpoint(&self, channel: &str, endpoint_id: u64) {
        let removed: Vec<SubscriberEntry> = {
            let mut guard = self.lock();
            guard.open_endpoints.remove(&endpoint_id);
            let mut dropped = Vec::new();
            if let Some(list) = guard.channels.get_mut(channel) {
                let mut i = 0;
                while i < list.len() {
                    if list[i].endpoint_id == endpoint_id {
                        dropped.push(list.swap_remove(i));
                    } else {
                        i += 1;
                    }
                }
                if list.is_empty() {
                    guard.channels.remove(channel);
                }
            }
            dropped
        };
        drop(removed);
    }

    fn publish_if_open(
        &self,
        channel: &Arc<str>,
        sender_id: u64,
        build_payload: impl FnOnce() -> BroadcastPayload,
    ) -> Result<usize, StorageError> {
        let targets = {
            let guard = self.lock();
            if !guard.open_endpoints.contains(&sender_id) {
                return Err(StorageError::Unavailable(format!("broadcast channel '{channel}' is closed")));
            }
            let Some(list) = guard.channels.get(channel.as_ref()) else {
                return Ok(0);
            };
            let mut targets = DispatchTargets::None;
            for entry in list {
                if entry.endpoint_id != sender_id {
                    let cb = Arc::clone(&entry.callback);
                    targets = match targets {
                        DispatchTargets::None => DispatchTargets::One(cb),
                        DispatchTargets::One(first) => DispatchTargets::Many(vec![first, cb]),
                        DispatchTargets::Many(mut vec) => {
                            vec.push(cb);
                            DispatchTargets::Many(vec)
                        }
                    };
                }
            }
            targets
        };
        match targets {
            DispatchTargets::None => Ok(0),
            DispatchTargets::One(cb) => {
                cb(BroadcastMessage {
                    channel: Arc::clone(channel),
                    sender_id: BroadcastEndpointId(sender_id),
                    payload: build_payload(),
                });
                Ok(1)
            }
            DispatchTargets::Many(list) => {
                let delivered = list.len();
                let payload = build_payload();
                if let Some((last, rest)) = list.split_last() {
                    for cb in rest {
                        cb(BroadcastMessage {
                            channel: Arc::clone(channel),
                            sender_id: BroadcastEndpointId(sender_id),
                            payload: payload.clone(),
                        });
                    }
                    last(BroadcastMessage {
                        channel: Arc::clone(channel),
                        sender_id: BroadcastEndpointId(sender_id),
                        payload,
                    });
                }
                Ok(delivered)
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, HubState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// RAII subscription guard returned by [`BroadcastChannel::subscribe`].
#[must_use = "dropping BroadcastSubscription immediately unsubscribes"]
pub struct BroadcastSubscription {
    hub: Arc<LocalBroadcastHub>,
    channel: Arc<str>,
    sub_id: BroadcastSubId,
    active: AtomicBool,
}

impl BroadcastSubscription {
    pub fn unsubscribe(self) { self.detach(); }

    #[must_use]
    pub fn is_active(&self) -> bool { self.active.load(Ordering::Acquire) }

    fn detach(&self) {
        if self.active.swap(false, Ordering::AcqRel) {
            self.hub.remove_subscriber(&self.channel, self.sub_id.0);
        }
    }
}

impl Drop for BroadcastSubscription {
    fn drop(&mut self) { self.detach(); }
}

/// Named reactive pub-sub endpoint for intra-process / multi-window messaging.
pub struct BroadcastChannel {
    hub: Arc<LocalBroadcastHub>,
    name: Arc<str>,
    endpoint_id: BroadcastEndpointId,
}

impl BroadcastChannel {
    pub fn open(name: impl Into<String>) -> Result<Self, StorageError> {
        Self::open_in(LocalBroadcastHub::global(), name)
    }

    pub fn open_in(hub: Arc<LocalBroadcastHub>, name: impl Into<String>) -> Result<Self, StorageError> {
        let name_str = name.into();
        validate_channel_name(&name_str)?;
        let endpoint_id = BroadcastEndpointId(hub.open_endpoint());
        Ok(Self { hub, name: Arc::from(name_str), endpoint_id })
    }

    #[must_use]
    pub fn name(&self) -> &str { &self.name }

    #[must_use]
    pub const fn endpoint_id(&self) -> u64 { self.endpoint_id.0 }

    #[must_use]
    pub fn is_closed(&self) -> bool { !self.hub.is_endpoint_open(self.endpoint_id.0) }

    #[must_use]
    pub fn subscriber_count(&self) -> usize { self.hub.subscriber_count(&self.name) }

    pub fn post_text(&self, text: &str) -> Result<(), StorageError> {
        validate_broadcast_payload_len(text.len())?;
        let _ = self.hub.publish_if_open(&self.name, self.endpoint_id.0, || BroadcastPayload::Text(text.to_owned()))?;
        Ok(())
    }

    pub fn post_bytes(&self, bytes: &[u8]) -> Result<(), StorageError> {
        validate_broadcast_payload_len(bytes.len())?;
        let _ = self.hub.publish_if_open(&self.name, self.endpoint_id.0, || BroadcastPayload::Bytes(bytes.to_vec()))?;
        Ok(())
    }

    /// Posts an owned [`BroadcastPayload`] with **0 heap allocations** for 0 or 1 subscriber.
    pub fn post(&self, payload: BroadcastPayload) -> Result<(), StorageError> {
        validate_broadcast_payload_len(payload.byte_len())?;
        let _ = self.hub.publish_if_open(&self.name, self.endpoint_id.0, || payload)?;
        Ok(())
    }

    pub fn subscribe(
        &self,
        on_message: impl Fn(BroadcastMessage) + Send + Sync + 'static,
    ) -> Result<BroadcastSubscription, StorageError> {
        let sub_id = self.hub.add_subscriber_if_open(&self.name, self.endpoint_id.0, Arc::new(on_message))?;
        Ok(BroadcastSubscription {
            hub: Arc::clone(&self.hub),
            channel: Arc::clone(&self.name),
            sub_id: BroadcastSubId(sub_id),
            active: AtomicBool::new(true),
        })
    }

    pub fn close(&self) { self.hub.close_endpoint(&self.name, self.endpoint_id.0); }
}

impl Drop for BroadcastChannel {
    fn drop(&mut self) { self.close(); }
}
