//! Pluggable, sans-I/O horizontal multi-node pub/sub room broker (`RoomBroker`), deterministic
//! in-process [`MemoryRoomBroker`], zero-dependency TCP fanout relay ([`TcpRoomRelay`]), and
//! auto-reconnecting [`TcpRoomBroker`].

pub mod codec;
mod relay;
pub mod tcp;

use core::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub use self::codec::{
    encode_room_packet, encode_room_packet_into, with_encoded_room_packet, RoomBrokerCodecError,
    RoomBrokerHeader, RoomBrokerKind, RoomBrokerPacketView, MAX_ROOM_BROKER_FRAME_BYTES,
    MAX_ROOM_BROKER_PAYLOAD_BYTES, ROOM_BROKER_HEADER_LEN, ROOM_BROKER_MAGIC,
    ROOM_BROKER_STACK_BUF_LEN, ROOM_BROKER_VERSION,
};
pub use self::tcp::{
    TcpRoomBroker, TcpRoomBrokerConfig, TcpRoomRelay, TcpRoomRelayConfig,
    DEFAULT_TCP_FRAME_READ_TIMEOUT, DEFAULT_TCP_RESYNC_COOLDOWN,
};

/// Inline subscriber snapshot capacity ensuring 0 heap allocations during steady-state fanout for
/// up to 8 subscribers per broker instance.
const INLINE_SUBSCRIBER_CAP: usize = 8;

static NEXT_BROKER_NODE_ID: AtomicU64 = AtomicU64::new(1);

/// Allocates a process-unique non-zero broker node identifier for self-echo suppression.
#[inline]
pub fn next_broker_node_id() -> u64 {
    loop {
        let id = NEXT_BROKER_NODE_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

/// Notification delivered from a [`RoomBroker`] to a subscribed server node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomBrokerNotification<'a> {
    /// Validated borrowed `NVSB` v1 packet received from the broker bus.
    Packet(RoomBrokerPacketView<'a>),
    /// Broker link reconnected after a disconnect, partition, or bounded queue overflow.
    ///
    /// Subscribers should trigger CRDT anti-entropy state exchange (`StateSnapshot` +
    /// `ResyncRequest`) so all nodes converge cleanly after the split.
    ResyncRequired,
}

/// Thread-safe callback invoked by a [`RoomBroker`] on incoming packets or resync notifications.
pub type RoomBrokerCallback = Arc<dyn Fn(RoomBrokerNotification<'_>) + Send + Sync>;

/// RAII subscription handle returned by [`RoomBroker::subscribe`].
///
/// Dropping this handle cleanly unsubscribes its callback from the broker without holding locks
/// across user callbacks.
pub struct RoomBrokerSubscription {
    unsubscribe: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl RoomBrokerSubscription {
    /// Creates a subscription guard that runs `unsubscribe` exactly once when dropped.
    pub fn new(unsubscribe: impl FnOnce() + Send + Sync + 'static) -> Self {
        Self {
            unsubscribe: Some(Box::new(unsubscribe)),
        }
    }
}

impl Drop for RoomBrokerSubscription {
    fn drop(&mut self) {
        if let Some(unsub) = self.unsubscribe.take() {
            unsub();
        }
    }
}

impl fmt::Debug for RoomBrokerSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RoomBrokerSubscription")
            .field("active", &self.unsubscribe.is_some())
            .finish()
    }
}

/// RAII bridge guard returned when attaching a [`RoomBroker`] to a [`crate::RoomRegistry`] or
/// [`crate::SyncWireServer`].
///
/// Holds only a weak back-reference to the registry (zero reference cycles) and detaches both the
/// inbound broker subscription and outbound publish hook cleanly on [`Drop`].
pub struct RoomBrokerBridgeGuard {
    node_id: u64,
    subscription: Option<RoomBrokerSubscription>,
    detach_registry: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl RoomBrokerBridgeGuard {
    pub(crate) fn new(
        node_id: u64,
        subscription: RoomBrokerSubscription,
        detach_registry: impl FnOnce() + Send + Sync + 'static,
    ) -> Self {
        Self {
            node_id,
            subscription: Some(subscription),
            detach_registry: Some(Box::new(detach_registry)),
        }
    }

    /// Returns the non-zero `origin_node_id` stamped onto all packets emitted by this attachment.
    #[inline]
    pub const fn node_id(&self) -> u64 {
        self.node_id
    }

    /// Explicitly detaches the broker bridge immediately (equivalent to `drop(self)`).
    #[inline]
    pub fn detach(self) {
        drop(self);
    }
}

impl Drop for RoomBrokerBridgeGuard {
    fn drop(&mut self) {
        // Drop the inbound subscription first so no broker callback runs concurrently while
        // clearing the registry's outbound hook.
        drop(self.subscription.take());
        if let Some(detach) = self.detach_registry.take() {
            detach();
        }
    }
}

impl fmt::Debug for RoomBrokerBridgeGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RoomBrokerBridgeGuard")
            .field("node_id", &self.node_id)
            .field("active", &self.subscription.is_some())
            .finish()
    }
}

/// Pluggable, sans-I/O horizontal multi-node pub/sub room broker trait.
///
/// Implementations may back this trait with in-process memory ([`MemoryRoomBroker`]), the
/// built-in zero-dependency TCP relay ([`TcpRoomBroker`]), or external pub/sub buses (Redis,
/// NATS, Kafka, etc.).
pub trait RoomBroker: Send + Sync + 'static {
    /// Publishes one encoded `NVSB` v1 room broker packet to sibling server nodes.
    fn publish_packet(&self, packet: &[u8]);

    /// Attempts to publish one encoded `NVSB` v1 room broker packet, returning `true` if accepted
    /// or `false` if shed due to transport backpressure or disconnection.
    #[inline]
    fn try_publish_packet(&self, packet: &[u8]) -> bool {
        self.publish_packet(packet);
        true
    }

    /// Subscribes `cb` to incoming broker notifications. Dropping the returned
    /// [`RoomBrokerSubscription`] detaches `cb` cleanly.
    fn subscribe(&self, cb: RoomBrokerCallback) -> RoomBrokerSubscription;
}

/// Shared lock-safe subscriber registry with 0-alloc stack-inline fanout for `<= 8` subscribers.
pub(crate) struct SubscriberList {
    inner: Arc<SubscriberListInner>,
}

struct SubscriberListInner {
    next_id: AtomicU64,
    subs: Mutex<Vec<(u64, RoomBrokerCallback)>>,
}

impl Clone for SubscriberList {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl Default for SubscriberList {
    fn default() -> Self {
        Self::new()
    }
}

impl SubscriberList {
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new(SubscriberListInner {
                next_id: AtomicU64::new(1),
                subs: Mutex::new(Vec::new()),
            }),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.inner
            .subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    pub(crate) fn subscribe(&self, cb: RoomBrokerCallback) -> RoomBrokerSubscription {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        self.inner
            .subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((id, cb));
        let weak = Arc::downgrade(&self.inner);
        RoomBrokerSubscription::new(move || {
            if let Some(inner) = weak.upgrade() {
                inner
                    .subs
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .retain(|(sub_id, _)| *sub_id != id);
            }
        })
    }

    /// Snapshots subscribers onto the stack (0 allocs for `<= 8` subscribers), DROPS the mutex,
    /// and invokes `f` for each subscriber.
    fn for_each(&self, mut f: impl FnMut(&RoomBrokerCallback)) {
        let mut inline: [Option<RoomBrokerCallback>; INLINE_SUBSCRIBER_CAP] =
            [const { None }; INLINE_SUBSCRIBER_CAP];
        let mut inline_len = 0usize;
        let mut overflow: Vec<RoomBrokerCallback> = Vec::new();
        {
            let guard = self.inner.subs.lock().unwrap_or_else(|e| e.into_inner());
            if guard.len() <= INLINE_SUBSCRIBER_CAP {
                for (_, cb) in guard.iter() {
                    inline[inline_len] = Some(Arc::clone(cb));
                    inline_len += 1;
                }
            } else {
                overflow.reserve(guard.len());
                for (_, cb) in guard.iter() {
                    overflow.push(Arc::clone(cb));
                }
            }
        }
        if overflow.is_empty() {
            for cb in inline[..inline_len].iter().flatten() {
                f(cb);
            }
        } else {
            for cb in &overflow {
                f(cb);
            }
        }
    }

    #[inline]
    pub(crate) fn notify_packet(&self, view: RoomBrokerPacketView<'_>) {
        self.for_each(|cb| cb(RoomBrokerNotification::Packet(view)));
    }

    #[inline]
    pub(crate) fn notify_resync(&self) {
        self.for_each(|cb| cb(RoomBrokerNotification::ResyncRequired));
    }
}

/// Deterministic in-process multi-node pub/sub [`RoomBroker`] for unit tests, benchmarks, and
/// single-process multi-node topologies.
///
/// Features 0-allocation fanout for up to 8 subscribers, drops its internal mutex before invoking
/// any callback (preventing lock-order inversions), and provides [`Self::trigger_resync_all`] and
/// [`Self::set_partitioned`] for deterministic network-partition recovery tests.
#[derive(Clone)]
pub struct MemoryRoomBroker {
    subs: SubscriberList,
    partitioned: Arc<AtomicBool>,
}

impl Default for MemoryRoomBroker {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for MemoryRoomBroker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryRoomBroker")
            .field("subscribers", &self.subscriber_count())
            .field("partitioned", &self.is_partitioned())
            .finish()
    }
}

impl MemoryRoomBroker {
    /// Creates an empty [`MemoryRoomBroker`].
    pub fn new() -> Self {
        Self {
            subs: SubscriberList::new(),
            partitioned: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Returns the number of currently active subscribers attached to this broker.
    #[inline]
    pub fn subscriber_count(&self) -> usize {
        self.subs.len()
    }

    /// Toggles simulated network partition mode (while `true`, [`RoomBroker::publish_packet`]
    /// drops all packets silently without notifying subscribers).
    #[inline]
    pub fn set_partitioned(&self, partitioned: bool) {
        self.partitioned.store(partitioned, Ordering::Release);
    }

    /// Returns `true` when simulated network partition mode is active.
    #[inline]
    pub fn is_partitioned(&self) -> bool {
        self.partitioned.load(Ordering::Acquire)
    }

    /// Delivers [`RoomBrokerNotification::ResyncRequired`] to every currently attached subscriber
    /// (with the internal subscriber mutex dropped before invoking callbacks).
    pub fn trigger_resync_all(&self) {
        self.subs.notify_resync();
    }
}

impl RoomBroker for MemoryRoomBroker {
    fn publish_packet(&self, packet: &[u8]) {
        if self.partitioned.load(Ordering::Acquire) {
            return;
        }
        let Ok(view) = RoomBrokerPacketView::decode(packet) else {
            return;
        };
        self.subs.notify_packet(view);
    }

    fn subscribe(&self, cb: RoomBrokerCallback) -> RoomBrokerSubscription {
        self.subs.subscribe(cb)
    }
}
