//! Horizontal multi-node pub/sub invalidation broker abstraction (`InvalidationBroker`),
//! zero-alloc binary `NVIB` v1 codec (`codec`), deterministic in-process [`MemoryInvalidationBroker`],
//! and zero-dependency TCP pub/sub relay (`tcp::TcpInvalidationRelay` + `tcp::TcpInvalidationBroker`).

pub mod codec;
#[cfg(feature = "server")]
pub mod tcp;

pub use codec::{
    encode_broker_event_into, with_encoded_broker_event, BrokerEventView, MAX_BROKER_FRAME_BYTES,
    NVIB_FLAG_INVALIDATE_ALL, NVIB_HEADER_SIZE, NVIB_MAGIC, NVIB_VERSION,
};

#[cfg(feature = "server")]
mod server_broker {
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex, PoisonError, Weak};

    use nativeview_rpc::Tag64;

    use crate::broker::codec::{with_encoded_broker_event, BrokerEventView};
    use crate::hub::{HubShared, TagInvalidationHub};

    /// Notification delivered by an [`InvalidationBroker`] to subscribed [`crate::TagInvalidationHub`]s.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum BrokerNotification<'a> {
        /// Validated `NVIB` v1 tag or wildcard invalidation emitted by a cluster node.
        Invalidate(BrokerEventView<'a>),
        /// Broker link recovered after an outage or slow-consumer drop: subscribed hubs MUST
        /// fail closed and emit a local wildcard `INVALIDATE_ALL` so no peer serves stale data.
        ResyncRequired,
    }

    /// Callback invoked by an [`InvalidationBroker`] when a cluster invalidation or resync arrives.
    pub type BrokerCallback = Arc<dyn Fn(BrokerNotification<'_>) + Send + Sync + 'static>;

    /// RAII subscription token returned by [`InvalidationBroker::subscribe`].
    ///
    /// Dropping this token detaches the callback from the broker immediately.
    pub struct BrokerSubscription {
        unsubscribe: Option<Box<dyn FnOnce() + Send + 'static>>,
    }

    impl BrokerSubscription {
        /// Creates a [`BrokerSubscription`] running `unsubscribe` once on [`Drop`].
        #[inline]
        pub fn new(unsubscribe: impl FnOnce() + Send + 'static) -> Self {
            Self {
                unsubscribe: Some(Box::new(unsubscribe)),
            }
        }
    }

    impl Drop for BrokerSubscription {
        fn drop(&mut self) {
            if let Some(f) = self.unsubscribe.take() {
                f();
            }
        }
    }

    /// Pluggable horizontal pub/sub invalidation broker fanout contract for multi-node
    /// [`crate::TagInvalidationHub`] deployments.
    ///
    /// Implementations MUST NOT hold internal locks while invoking [`BrokerCallback`]s, and
    /// SHOULD invoke [`BrokerNotification::ResyncRequired`] on reconnect after any partition or
    /// queue overflow so subscribed hubs fail closed.
    pub trait InvalidationBroker: Send + Sync + 'static {
        /// Publishes a pre-encoded `NVIB` v1 packet to all peer nodes attached to this broker.
        fn publish_packet(&self, packet: &[u8]);

        /// Subscribes `on_notify` to cluster invalidation packets and resync notifications.
        fn subscribe(&self, on_notify: BrokerCallback) -> BrokerSubscription;
    }

    type SubscriberTable = (u64, Vec<(u64, BrokerCallback)>);

    /// Shared lock-safe subscriber fanout list with 0-alloc stack-inline dispatch for `<= 8`
    /// subscribers, used by both [`MemoryInvalidationBroker`] and [`crate::TcpInvalidationBroker`].
    #[derive(Clone)]
    pub(crate) struct BrokerSubscribers {
        state: Arc<Mutex<SubscriberTable>>,
    }

    impl BrokerSubscribers {
        pub(crate) fn new() -> Self {
            Self {
                state: Arc::new(Mutex::new((1, Vec::new()))),
            }
        }

        pub(crate) fn len(&self) -> usize {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .1
                .len()
        }

        pub(crate) fn subscribe(&self, on_notify: BrokerCallback) -> BrokerSubscription {
            let id = {
                let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                let id = guard.0;
                guard.0 = id.wrapping_add(1).max(1);
                guard.1.push((id, on_notify));
                id
            };
            let weak = Arc::downgrade(&self.state);
            BrokerSubscription::new(move || {
                if let Some(state) = weak.upgrade() {
                    state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .1
                        .retain(|(sub_id, _)| *sub_id != id);
                }
            })
        }

        pub(crate) fn dispatch(&self, notification: BrokerNotification<'_>) {
            const INLINE_SUBS: usize = 8;
            let mut inline: [Option<BrokerCallback>; INLINE_SUBS] = [const { None }; INLINE_SUBS];
            let mut inline_len = 0usize;
            let mut overflow: Option<Vec<BrokerCallback>> = None;

            {
                let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                let subs = &guard.1;
                if subs.len() <= INLINE_SUBS {
                    for (_, cb) in subs.iter() {
                        inline[inline_len] = Some(Arc::clone(cb));
                        inline_len += 1;
                    }
                } else {
                    overflow = Some(subs.iter().map(|(_, cb)| Arc::clone(cb)).collect());
                }
            }

            if let Some(vec) = overflow {
                for cb in vec {
                    cb(notification);
                }
            } else {
                for slot in &inline[..inline_len] {
                    if let Some(cb) = slot.as_ref() {
                        cb(notification);
                    }
                }
            }
        }
    }

    /// Deterministic in-process multi-hub pub/sub broker for multi-node tests and embedded clusters.
    ///
    /// Releases its subscriber mutex before invoking callbacks (preventing lock-inversion deadlocks)
    /// and uses a small stack-inline array for up to 8 subscribers to keep steady-state fanout
    /// allocation-free.
    #[derive(Clone)]
    pub struct MemoryInvalidationBroker {
        subscribers: BrokerSubscribers,
    }

    impl Default for MemoryInvalidationBroker {
        fn default() -> Self {
            Self::new()
        }
    }

    impl MemoryInvalidationBroker {
        /// Creates an empty [`MemoryInvalidationBroker`].
        pub fn new() -> Self {
            Self {
                subscribers: BrokerSubscribers::new(),
            }
        }

        /// Returns the number of active subscribers attached to this broker.
        pub fn subscriber_count(&self) -> usize {
            self.subscribers.len()
        }

        /// Broadcasts [`BrokerNotification::ResyncRequired`] to every attached subscriber
        /// (simulating a broker partition recovery).
        pub fn trigger_resync_all(&self) {
            self.subscribers.dispatch(BrokerNotification::ResyncRequired);
        }
    }

    impl InvalidationBroker for MemoryInvalidationBroker {
        fn publish_packet(&self, packet: &[u8]) {
            let Ok(view) = BrokerEventView::decode(packet) else {
                return;
            };
            self.subscribers
                .dispatch(BrokerNotification::Invalidate(view));
        }

        fn subscribe(&self, on_notify: BrokerCallback) -> BrokerSubscription {
            self.subscribers.subscribe(on_notify)
        }
    }

    /// RAII guard returned by [`crate::TagInvalidationHub::attach_broker`].
    ///
    /// Dropping this guard detaches both the outbound broker publish hook (only if still the
    /// active bridge token) and the inbound [`BrokerSubscription`] without leaking strong references
    /// to the hub.
    pub struct BrokerBridgeGuard {
        pub(crate) hub: Weak<HubShared>,
        pub(crate) token: u64,
        pub(crate) _subscription: BrokerSubscription,
    }

    impl Drop for BrokerBridgeGuard {
        fn drop(&mut self) {
            if let Some(shared) = self.hub.upgrade() {
                let mut slot = shared.broker.lock().unwrap_or_else(|e| e.into_inner());
                if slot.as_ref().is_some_and(|(tok, _)| *tok == self.token) {
                    *slot = None;
                    shared.has_broker.store(false, Ordering::Release);
                }
            }
        }
    }

    pub(crate) fn broadcast_local_publish(
        shared: &HubShared,
        origin_seq: u64,
        invalidate_all: bool,
        tags: &[Tag64],
    ) {
        if !shared.has_broker.load(Ordering::Acquire) {
            return;
        }
        let broker = shared
            .broker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, b)| Arc::clone(b));
        let Some(broker) = broker else {
            return;
        };
        let _ = with_encoded_broker_event(
            shared.server_epoch,
            origin_seq,
            invalidate_all,
            tags,
            |pkt| broker.publish_packet(pkt),
        );
    }

    fn apply_broker_notification(
        shared: &HubShared,
        token: u64,
        notification: BrokerNotification<'_>,
    ) {
        if !shared.has_broker.load(Ordering::Acquire) {
            return;
        }
        let active = shared
            .broker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|(tok, _)| *tok == token);
        if !active {
            return;
        }
        match notification {
            BrokerNotification::ResyncRequired => {
                let _ = shared.publish_local(&[], true, None);
            }
            BrokerNotification::Invalidate(view) => {
                if view.origin_node_id == shared.server_epoch {
                    return;
                }
                if view.invalidate_all {
                    let _ = shared.publish_local(&[], true, None);
                    return;
                }
                const INLINE_TAGS: usize = 16;
                let count = view.tag_count();
                if count <= INLINE_TAGS {
                    let mut buf = [Tag64(0); INLINE_TAGS];
                    for (dst, tag) in buf.iter_mut().zip(view.tags()) {
                        *dst = tag;
                    }
                    let _ = shared.publish_local(&buf[..count], false, None);
                } else {
                    let mut vec = Vec::with_capacity(count);
                    view.copy_tags_into(&mut vec);
                    let _ = shared.publish_local(&vec, false, None);
                }
            }
        }
    }

    impl TagInvalidationHub {
        /// Attaches a horizontal [`InvalidationBroker`] to this hub so local invalidations fan out
        /// to sibling nodes (`NVIB` v1) and remote invalidations apply locally without echo loops.
        ///
        /// Dropping the returned [`BrokerBridgeGuard`] detaches both directions cleanly.
        pub fn attach_broker(&self, broker: Arc<dyn InvalidationBroker>) -> BrokerBridgeGuard {
            let token = self.shared.next_broker_token.fetch_add(1, Ordering::Relaxed);
            {
                let mut slot = self.shared.broker.lock().unwrap_or_else(|e| e.into_inner());
                *slot = Some((token, Arc::clone(&broker)));
                self.shared.has_broker.store(true, Ordering::Release);
            }
            let weak = Arc::downgrade(&self.shared);
            let subscription = broker.subscribe(Arc::new(move |notif| {
                if let Some(shared) = weak.upgrade() {
                    apply_broker_notification(&shared, token, notif);
                }
            }));
            BrokerBridgeGuard {
                hub: Arc::downgrade(&self.shared),
                token,
                _subscription: subscription,
            }
        }
    }
}

#[cfg(feature = "server")]
pub(crate) use server_broker::{broadcast_local_publish, BrokerSubscribers};
#[cfg(feature = "server")]
pub use server_broker::{
    BrokerBridgeGuard, BrokerCallback, BrokerNotification, BrokerSubscription, InvalidationBroker,
    MemoryInvalidationBroker,
};
#[cfg(feature = "server")]
pub use tcp::{
    TcpBrokerConfig, TcpInvalidationBroker, TcpInvalidationRelay, TcpRelayConfig,
    DEFAULT_BROKER_OUTBOUND_CAPACITY,
};
