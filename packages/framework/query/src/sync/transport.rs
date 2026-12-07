//! Sans-I/O multi-tab broadcast transport trait ([`QuerySyncTransport`]), RAII
//! [`SyncSubscription`] handle, and deterministic in-process [`MemoryBroadcastBus`].

use nativeview_rpc::{MaybeSend, MaybeSync};

use crate::engine::CacheLock;
use crate::types::Shared;

/// Callback registered on a [`QuerySyncTransport`] to receive framed `NVQB` binary packets.
#[cfg(not(target_arch = "wasm32"))]
pub type SyncMessageCallback = Box<dyn Fn(&[u8]) + Send + Sync + 'static>;

/// Callback registered on a [`QuerySyncTransport`] to receive framed `NVQB` binary packets.
#[cfg(target_arch = "wasm32")]
pub type SyncMessageCallback = Box<dyn Fn(&[u8]) + 'static>;

#[cfg(not(target_arch = "wasm32"))]
type CleanupFn = Box<dyn FnOnce() + Send + Sync + 'static>;

#[cfg(target_arch = "wasm32")]
type CleanupFn = Box<dyn FnOnce() + 'static>;

/// RAII subscription guard returned by [`QuerySyncTransport::subscribe`].
///
/// Dropping this handle detaches the message listener and releases underlying platform resources
/// (e.g., clearing `onmessage` and calling `BroadcastChannel.close()` in browsers).
pub struct SyncSubscription {
    cleanup: Option<CleanupFn>,
}

impl SyncSubscription {
    /// Creates a subscription guard that invokes `cleanup` exactly once when dropped.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(cleanup: impl FnOnce() + Send + Sync + 'static) -> Self {
        Self {
            cleanup: Some(Box::new(cleanup)),
        }
    }

    /// Creates a subscription guard that invokes `cleanup` exactly once when dropped.
    #[cfg(target_arch = "wasm32")]
    pub fn new(cleanup: impl FnOnce() + 'static) -> Self {
        Self {
            cleanup: Some(Box::new(cleanup)),
        }
    }

    /// Creates a no-op subscription guard.
    #[inline]
    pub const fn empty() -> Self {
        Self { cleanup: None }
    }
}

impl Drop for SyncSubscription {
    fn drop(&mut self) {
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}

/// Sans-I/O binary broadcast transport connecting sibling [`crate::QueryClient`] instances across
/// browser tabs, windows, or in-process replicas.
pub trait QuerySyncTransport: MaybeSend + MaybeSync + 'static {
    /// Broadcasts one framed `NVQB` binary packet to peer subscribers.
    fn post(&self, packet: &[u8]);

    /// Subscribes `on_message` to incoming `NVQB` packets, returning an RAII [`SyncSubscription`]
    /// that unsubscribes cleanly on `Drop`.
    fn subscribe(&self, on_message: SyncMessageCallback) -> SyncSubscription;
}

#[cfg(not(target_arch = "wasm32"))]
type SharedBusCallback = std::sync::Arc<dyn Fn(&[u8]) + Send + Sync + 'static>;

#[cfg(target_arch = "wasm32")]
type SharedBusCallback = std::rc::Rc<dyn Fn(&[u8]) + 'static>;

struct BusInner {
    next_id: u64,
    sent_count: u64,
    subscribers: Vec<(u64, SharedBusCallback)>,
}

/// Deterministic in-process broadcast bus implementing [`QuerySyncTransport`] for native/headless
/// multi-client sync tests.
///
/// Cloning [`MemoryBroadcastBus`] shares the same underlying channel, mirroring multiple browser
/// tabs opening `BroadcastChannel::new("same-name")`. Subscribers are invoked strictly outside
/// the bus lock so re-entrant sends or drops never deadlock or panic.
#[derive(Clone)]
pub struct MemoryBroadcastBus {
    inner: Shared<CacheLock<BusInner>>,
}

impl Default for MemoryBroadcastBus {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryBroadcastBus {
    /// Creates an empty in-process broadcast bus.
    pub fn new() -> Self {
        Self {
            inner: Shared::new(CacheLock::new(BusInner {
                next_id: 1,
                sent_count: 0,
                subscribers: Vec::new(),
            })),
        }
    }

    /// Returns the number of currently attached subscribers on this bus.
    pub fn subscriber_count(&self) -> usize {
        self.inner.with(|b| b.subscribers.len())
    }

    /// Returns the total number of packets posted onto this bus since creation.
    pub fn sent_count(&self) -> u64 {
        self.inner.with(|b| b.sent_count)
    }
}

impl QuerySyncTransport for MemoryBroadcastBus {
    fn post(&self, packet: &[u8]) {
        let targets: Vec<SharedBusCallback> = self.inner.with(|b| {
            b.sent_count = b.sent_count.saturating_add(1);
            b.subscribers
                .iter()
                .map(|(_, cb)| Shared::clone(cb))
                .collect()
        });
        for cb in targets {
            cb(packet);
        }
    }

    fn subscribe(&self, on_message: SyncMessageCallback) -> SyncSubscription {
        let shared_cb: SharedBusCallback = Shared::from(on_message);
        let id = self.inner.with(|b| {
            let id = b.next_id;
            b.next_id = b.next_id.wrapping_add(1).max(1);
            b.subscribers.push((id, shared_cb));
            id
        });
        let inner = Shared::clone(&self.inner);
        SyncSubscription::new(move || {
            inner.with(|b| {
                b.subscribers.retain(|(sub_id, _)| *sub_id != id);
            });
        })
    }
}
