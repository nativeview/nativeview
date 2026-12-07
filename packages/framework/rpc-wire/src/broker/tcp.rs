//! Zero-dependency TCP horizontal pub/sub invalidation relay ([`TcpInvalidationRelay`]) and
//! auto-reconnecting client broker ([`TcpInvalidationBroker`]) over 4-byte LE length-prefixed
//! `NVIB` v1 frames.

use core::time::Duration;
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::broker::codec::{BrokerEventView, MAX_BROKER_FRAME_BYTES};
use crate::broker::{BrokerCallback, BrokerNotification, BrokerSubscription, InvalidationBroker};

/// Default bounded per-peer outbound frame queue depth for both relay and client broker.
pub const DEFAULT_BROKER_OUTBOUND_CAPACITY: usize = 256;

const LEN_PREFIX_BYTES: usize = 4;

/// Configuration for [`TcpInvalidationRelay`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpRelayConfig {
    /// Per-connected-node bounded outbound frame queue capacity (default `256`).
    /// If a slow node's queue overflows, the relay drops that connection so the node reconnects
    /// and triggers a fail-closed `ResyncRequired` wildcard invalidation.
    pub per_peer_capacity: usize,
    /// Maximum accepted `NVIB` frame payload bytes (clamped to `<= MAX_BROKER_FRAME_BYTES`).
    pub max_frame_bytes: usize,
}

impl Default for TcpRelayConfig {
    fn default() -> Self {
        Self {
            per_peer_capacity: DEFAULT_BROKER_OUTBOUND_CAPACITY,
            max_frame_bytes: MAX_BROKER_FRAME_BYTES,
        }
    }
}

struct RelayPeer {
    tx: mpsc::Sender<Bytes>,
    abort_read: AbortHandle,
    abort_write: AbortHandle,
}

struct RelayState {
    next_id: AtomicU64,
    peers: Mutex<HashMap<u64, RelayPeer>>,
}

impl RelayState {
    fn remove_peer(&self, peer_id: u64) {
        let removed = self
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&peer_id);
        if let Some(peer) = removed {
            peer.abort_read.abort();
            peer.abort_write.abort();
        }
    }

    fn fanout(&self, sender_id: u64, frame: Bytes) {
        let mut overflowed = Vec::new();
        {
            let peers = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            for (&pid, peer) in peers.iter() {
                if pid == sender_id {
                    continue;
                }
                if peer.tx.try_send(frame.clone()).is_err() {
                    overflowed.push(pid);
                }
            }
        }
        for pid in overflowed {
            self.remove_peer(pid);
        }
    }

    fn abort_all(&self) {
        let drained: Vec<RelayPeer> = self
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .map(|(_, p)| p)
            .collect();
        for peer in drained {
            peer.abort_read.abort();
            peer.abort_write.abort();
        }
    }
}

/// Lightweight async TCP pub/sub fanout relay forwarding validated `NVIB` v1 invalidation packets
/// across horizontally scaled [`crate::TagInvalidationHub`] nodes.
pub struct TcpInvalidationRelay {
    local_addr: SocketAddr,
    state: Arc<RelayState>,
    accept_abort: AbortHandle,
}

impl TcpInvalidationRelay {
    /// Binds a relay listener on `addr` (e.g. `127.0.0.1:0` for an ephemeral loopback port) with
    /// [`TcpRelayConfig::default`].
    pub async fn bind(addr: SocketAddr) -> io::Result<Self> {
        Self::bind_with_config(addr, TcpRelayConfig::default()).await
    }

    /// Binds a relay listener on `addr` with explicit [`TcpRelayConfig`].
    pub async fn bind_with_config(addr: SocketAddr, config: TcpRelayConfig) -> io::Result<Self> {
        let listener = TcpListener::bind(addr).await?;
        let local_addr = listener.local_addr()?;
        let max_frame = config.max_frame_bytes.clamp(24, MAX_BROKER_FRAME_BYTES);
        let peer_cap = config.per_peer_capacity.max(1);
        let state = Arc::new(RelayState {
            next_id: AtomicU64::new(1),
            peers: Mutex::new(HashMap::new()),
        });
        let accept_state = Arc::clone(&state);
        let accept_abort = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let _ = stream.set_nodelay(true);
                let peer_id = accept_state.next_id.fetch_add(1, Ordering::Relaxed);
                let (mut rd, mut wr) = stream.into_split();
                let (tx, mut rx) = mpsc::channel::<Bytes>(peer_cap);

                let write_state = Arc::clone(&accept_state);
                let write_handle = tokio::spawn(async move {
                    while let Some(frame) = rx.recv().await {
                        if write_framed(&mut wr, &frame).await.is_err() {
                            break;
                        }
                    }
                    write_state.remove_peer(peer_id);
                });

                let read_state = Arc::clone(&accept_state);
                let read_handle = tokio::spawn(async move {
                    let mut buf = Vec::with_capacity(256);
                    while let Ok(true) = read_framed_into(&mut rd, max_frame, &mut buf).await {
                        if BrokerEventView::decode(&buf).is_ok() {
                            read_state.fanout(peer_id, Bytes::copy_from_slice(&buf));
                        }
                    }
                    read_state.remove_peer(peer_id);
                });

                accept_state
                    .peers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(
                        peer_id,
                        RelayPeer {
                            tx,
                            abort_read: read_handle.abort_handle(),
                            abort_write: write_handle.abort_handle(),
                        },
                    );
            }
        })
        .abort_handle();

        Ok(Self {
            local_addr,
            state,
            accept_abort,
        })
    }

    /// Returns the bound local socket address of this relay.
    #[inline]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Returns the number of currently connected broker nodes.
    pub fn peer_count(&self) -> usize {
        self.state
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Shuts down the relay listener and disconnects all connected nodes immediately.
    pub fn shutdown(&self) {
        self.accept_abort.abort();
        self.state.abort_all();
    }
}

impl Drop for TcpInvalidationRelay {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Configuration for [`TcpInvalidationBroker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpBrokerConfig {
    /// Bounded outbound channel capacity (default `256`).
    pub outbound_capacity: usize,
    /// Initial reconnect backoff after relay disconnect (default `25ms`).
    pub initial_backoff: Duration,
    /// Maximum reconnect backoff ceiling (default `1s`).
    pub max_backoff: Duration,
    /// Maximum accepted incoming `NVIB` frame bytes (clamped to `<= MAX_BROKER_FRAME_BYTES`).
    pub max_frame_bytes: usize,
}

impl Default for TcpBrokerConfig {
    fn default() -> Self {
        Self {
            outbound_capacity: DEFAULT_BROKER_OUTBOUND_CAPACITY,
            initial_backoff: Duration::from_millis(25),
            max_backoff: Duration::from_secs(1),
            max_frame_bytes: MAX_BROKER_FRAME_BYTES,
        }
    }
}

struct TcpBrokerInner {
    next_sub_id: AtomicU64,
    subscribers: Mutex<Vec<(u64, BrokerCallback)>>,
    outbound_tx: mpsc::Sender<Bytes>,
    connected: AtomicBool,
    reconnect_count: AtomicUsize,
    supervisor_abort: AbortHandle,
}

impl TcpBrokerInner {
    fn notify_all(&self, notification: BrokerNotification<'_>) {
        let callbacks: Vec<BrokerCallback> = self
            .subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(_, cb)| Arc::clone(cb))
            .collect();
        for cb in callbacks {
            cb(notification);
        }
    }
}

impl Drop for TcpBrokerInner {
    fn drop(&mut self) {
        self.supervisor_abort.abort();
    }
}

/// Auto-reconnecting TCP [`InvalidationBroker`] client connecting a [`crate::TagInvalidationHub`]
/// to a [`TcpInvalidationRelay`].
///
/// Automatically emits [`BrokerNotification::ResyncRequired`] to all subscribed hubs whenever the
/// relay connection re-establishes after a drop so no cluster node serves stale data across an
/// outage.
#[derive(Clone)]
pub struct TcpInvalidationBroker {
    inner: Arc<TcpBrokerInner>,
}

impl TcpInvalidationBroker {
    /// Connects a new [`TcpInvalidationBroker`] to `relay_addr` with [`TcpBrokerConfig::default`].
    pub fn connect(relay_addr: SocketAddr) -> Self {
        Self::connect_with_config(relay_addr, TcpBrokerConfig::default())
    }

    /// Connects a new [`TcpInvalidationBroker`] to `relay_addr` with explicit [`TcpBrokerConfig`].
    pub fn connect_with_config(relay_addr: SocketAddr, config: TcpBrokerConfig) -> Self {
        let (outbound_tx, mut outbound_rx) = mpsc::channel::<Bytes>(config.outbound_capacity.max(1));
        let max_frame = config.max_frame_bytes.clamp(24, MAX_BROKER_FRAME_BYTES);
        let initial_backoff = config.initial_backoff.max(Duration::from_millis(5));
        let max_backoff = config.max_backoff.max(initial_backoff);

        let inner = Arc::new_cyclic(|weak: &std::sync::Weak<TcpBrokerInner>| {
            let weak_sup = weak.clone();
            let supervisor_abort = tokio::spawn(async move {
                let mut backoff = initial_backoff;
                let mut had_prior_connection = false;
                let mut read_buf = Vec::with_capacity(256);

                loop {
                    let Some(shared) = weak_sup.upgrade() else {
                        break;
                    };
                    match TcpStream::connect(relay_addr).await {
                        Ok(stream) => {
                            let _ = stream.set_nodelay(true);
                            backoff = initial_backoff;
                            shared.connected.store(true, Ordering::Release);
                            if had_prior_connection {
                                shared.reconnect_count.fetch_add(1, Ordering::AcqRel);
                                shared.notify_all(BrokerNotification::ResyncRequired);
                            }
                            had_prior_connection = true;

                            let (mut rd, mut wr) = stream.into_split();
                            loop {
                                tokio::select! {
                                    biased;
                                    maybe_out = outbound_rx.recv() => {
                                        let Some(frame) = maybe_out else {
                                            shared.connected.store(false, Ordering::Release);
                                            return;
                                        };
                                        if write_framed(&mut wr, &frame).await.is_err() {
                                            break;
                                        }
                                    }
                                    read_res = read_framed_into(&mut rd, max_frame, &mut read_buf) => {
                                        match read_res {
                                            Ok(true) => {
                                                if let Ok(view) = BrokerEventView::decode(&read_buf) {
                                                    shared.notify_all(BrokerNotification::Invalidate(view));
                                                }
                                            }
                                            Ok(false) | Err(_) => break,
                                        }
                                    }
                                }
                            }
                            shared.connected.store(false, Ordering::Release);
                            // Drain stale outbound packets queued during outage; reconnect triggers ResyncRequired.
                            while outbound_rx.try_recv().is_ok() {}
                        }
                        Err(_) => {
                            drop(shared);
                            tokio::time::sleep(backoff).await;
                            backoff = (backoff * 2).min(max_backoff);
                        }
                    }
                }
            })
            .abort_handle();

            TcpBrokerInner {
                next_sub_id: AtomicU64::new(1),
                subscribers: Mutex::new(Vec::new()),
                outbound_tx,
                connected: AtomicBool::new(false),
                reconnect_count: AtomicUsize::new(0),
                supervisor_abort,
            }
        });

        Self { inner }
    }

    /// Returns `true` while the TCP link to the relay is currently established.
    #[inline]
    pub fn is_connected(&self) -> bool {
        self.inner.connected.load(Ordering::Acquire)
    }

    /// Returns how many times this broker has reconnected after an earlier disconnect.
    #[inline]
    pub fn reconnect_count(&self) -> usize {
        self.inner.reconnect_count.load(Ordering::Acquire)
    }
}

impl InvalidationBroker for TcpInvalidationBroker {
    fn publish_packet(&self, packet: &[u8]) {
        if !self.is_connected() || packet.len() > MAX_BROKER_FRAME_BYTES {
            return;
        }
        let _ = self
            .inner
            .outbound_tx
            .try_send(Bytes::copy_from_slice(packet));
    }

    fn subscribe(&self, on_notify: BrokerCallback) -> BrokerSubscription {
        let id = self.inner.next_sub_id.fetch_add(1, Ordering::Relaxed);
        self.inner
            .subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((id, on_notify));
        let weak = Arc::downgrade(&self.inner);
        BrokerSubscription::new(move || {
            if let Some(inner) = weak.upgrade() {
                inner
                    .subscribers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .retain(|(sub_id, _)| *sub_id != id);
            }
        })
    }
}

async fn write_framed<W: AsyncWriteExt + Unpin>(wr: &mut W, payload: &[u8]) -> io::Result<()> {
    let len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame too large"))?;
    wr.write_all(&len.to_le_bytes()).await?;
    wr.write_all(payload).await?;
    Ok(())
}

async fn read_framed_into<R: AsyncReadExt + Unpin>(
    rd: &mut R,
    max_frame: usize,
    buf: &mut Vec<u8>,
) -> io::Result<bool> {
    let mut len_buf = [0u8; LEN_PREFIX_BYTES];
    match rd.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > max_frame {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid broker frame length",
        ));
    }
    buf.resize(len, 0);
    rd.read_exact(buf).await?;
    Ok(true)
}
