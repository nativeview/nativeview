//! Zero-dependency async TCP fanout relay ([`TcpRoomRelay`]) forwarding 4-byte LE length-prefixed
//! validated `NVSB` v2 frames across peer server nodes over bounded per-peer queues.

use core::fmt;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinHandle};

use super::codec::{MAX_ROOM_BROKER_FRAME_BYTES, ROOM_BROKER_HEADER_LEN};
use super::tcp::{
    DEFAULT_TCP_BROKER_QUEUE_CAP, DEFAULT_TCP_FRAME_READ_TIMEOUT, read_broker_frame,
    write_broker_frame,
};
use crate::SyncServerError;

/// Default maximum simultaneous peer nodes accepted by [`TcpRoomRelay`].
pub const DEFAULT_TCP_RELAY_MAX_PEERS: usize = 256;

/// Backoff delay after transient OS `accept()` errors (e.g. `EMFILE`/`ENFILE`/`ECONNABORTED`).
const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(25);

/// Configuration for [`TcpRoomRelay`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpRoomRelayConfig {
    /// Bounded outbound frame queue depth per connected node. Slow nodes whose queue overflows
    /// are cleanly disconnected so they reconnect and perform CRDT anti-entropy resync.
    pub per_peer_queue_cap: usize,
    /// Maximum accepted `NVSB` v2 frame byte length (clamped to [`MAX_ROOM_BROKER_FRAME_BYTES`]).
    pub max_frame_bytes: usize,
    /// Maximum simultaneous connected peer nodes.
    pub max_peers: usize,
    /// Maximum time allowed to finish reading an in-progress frame after its 4-byte length prefix
    /// arrives (slowloris protection, clamped to `>= 100 ms`).
    pub frame_read_timeout: Duration,
}

impl Default for TcpRoomRelayConfig {
    fn default() -> Self {
        Self {
            per_peer_queue_cap: DEFAULT_TCP_BROKER_QUEUE_CAP,
            max_frame_bytes: MAX_ROOM_BROKER_FRAME_BYTES,
            max_peers: DEFAULT_TCP_RELAY_MAX_PEERS,
            frame_read_timeout: DEFAULT_TCP_FRAME_READ_TIMEOUT,
        }
    }
}

impl TcpRoomRelayConfig {
    /// Sets the bounded per-peer outbound queue depth (clamped to `>= 1`).
    #[inline]
    pub const fn with_per_peer_queue_cap(mut self, cap: usize) -> Self {
        self.per_peer_queue_cap = if cap == 0 { 1 } else { cap };
        self
    }

    /// Sets the maximum frame size in bytes (clamped to `ROOM_BROKER_HEADER_LEN..=MAX_ROOM_BROKER_FRAME_BYTES`).
    #[inline]
    pub const fn with_max_frame_bytes(mut self, max_bytes: usize) -> Self {
        self.max_frame_bytes = if max_bytes < ROOM_BROKER_HEADER_LEN {
            ROOM_BROKER_HEADER_LEN
        } else if max_bytes > MAX_ROOM_BROKER_FRAME_BYTES {
            MAX_ROOM_BROKER_FRAME_BYTES
        } else {
            max_bytes
        };
        self
    }

    /// Sets the maximum number of simultaneously connected peer nodes (clamped to `>= 1`).
    #[inline]
    pub const fn with_max_peers(mut self, max_peers: usize) -> Self {
        self.max_peers = if max_peers == 0 { 1 } else { max_peers };
        self
    }

    /// Sets the timeout for completing an in-progress frame read (clamped to `>= 100 ms`).
    #[inline]
    pub fn with_frame_read_timeout(mut self, timeout: Duration) -> Self {
        self.frame_read_timeout = timeout.max(Duration::from_millis(100));
        self
    }
}

struct RelayPeer {
    tx: mpsc::Sender<Bytes>,
    reader_abort: AbortHandle,
    writer_abort: AbortHandle,
}

impl RelayPeer {
    fn abort(&self) {
        self.reader_abort.abort();
        self.writer_abort.abort();
    }
}

struct RelayState {
    closed: bool,
    peers: HashMap<u64, RelayPeer>,
}

/// Zero-dependency async TCP fanout relay forwarding validated 4-byte LE length-prefixed `NVSB` v2
/// frames to all other connected server nodes over bounded per-peer channels.
///
/// Slow nodes whose outbound queue overflows are disconnected cleanly so their
/// [`super::TcpRoomBroker`] reconnects and triggers CRDT anti-entropy resync. Dropping
/// [`TcpRoomRelay`] immediately aborts its accept loop and every connected peer task.
pub struct TcpRoomRelay {
    local_addr: SocketAddr,
    state: Arc<Mutex<RelayState>>,
    peer_count: Arc<AtomicUsize>,
    accept_handle: Option<JoinHandle<()>>,
}

impl fmt::Debug for TcpRoomRelay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TcpRoomRelay")
            .field("local_addr", &self.local_addr)
            .field("peer_count", &self.peer_count())
            .finish()
    }
}

impl TcpRoomRelay {
    /// Binds a [`TcpRoomRelay`] on `addr` using [`TcpRoomRelayConfig::default`].
    pub async fn bind(addr: SocketAddr) -> Result<Self, SyncServerError> {
        Self::bind_with_config(addr, TcpRoomRelayConfig::default()).await
    }

    /// Binds a [`TcpRoomRelay`] on `addr` with custom `config`.
    pub async fn bind_with_config(
        addr: SocketAddr,
        config: TcpRoomRelayConfig,
    ) -> Result<Self, SyncServerError> {
        let cfg = TcpRoomRelayConfig {
            per_peer_queue_cap: config.per_peer_queue_cap.max(1),
            max_frame_bytes: config
                .max_frame_bytes
                .clamp(ROOM_BROKER_HEADER_LEN, MAX_ROOM_BROKER_FRAME_BYTES),
            max_peers: config.max_peers.max(1),
            frame_read_timeout: config.frame_read_timeout.max(Duration::from_millis(100)),
        };
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| SyncServerError::Broker(format!("TcpRoomRelay bind failed: {e}")))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| SyncServerError::Broker(format!("TcpRoomRelay local_addr failed: {e}")))?;

        let state = Arc::new(Mutex::new(RelayState {
            closed: false,
            peers: HashMap::new(),
        }));
        let peer_count = Arc::new(AtomicUsize::new(0));
        let loop_state = Arc::clone(&state);
        let loop_count = Arc::clone(&peer_count);

        let accept_handle = tokio::spawn(async move {
            run_relay_accept_loop(listener, cfg, loop_state, loop_count).await;
        });

        Ok(Self {
            local_addr,
            state,
            peer_count,
            accept_handle: Some(accept_handle),
        })
    }

    /// Returns the bound local socket address of this relay.
    #[inline]
    pub const fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Returns the current number of connected peer nodes.
    #[inline]
    pub fn peer_count(&self) -> usize {
        self.peer_count.load(Ordering::Acquire)
    }

    /// Aborts the accept loop and disconnects all connected peer tasks immediately.
    pub fn shutdown(&self) {
        if let Some(handle) = &self.accept_handle {
            handle.abort();
        }
        let evicted: Vec<RelayPeer> = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.closed = true;
            guard.peers.drain().map(|(_, peer)| peer).collect()
        };
        self.peer_count.store(0, Ordering::Release);
        for peer in evicted {
            peer.abort();
        }
    }

    /// Shuts down the relay and awaits accept-loop teardown so the bound [`SocketAddr`] is
    /// immediately released for deterministic restarts on the same port.
    pub async fn shutdown_and_wait(mut self) {
        self.shutdown();
        if let Some(handle) = self.accept_handle.take() {
            let _ = handle.await;
        }
    }
}

impl Drop for TcpRoomRelay {
    fn drop(&mut self) {
        self.shutdown();
    }
}

async fn run_relay_accept_loop(
    listener: TcpListener,
    config: TcpRoomRelayConfig,
    state: Arc<Mutex<RelayState>>,
    peer_count: Arc<AtomicUsize>,
) {
    let mut next_peer_id = 1u64;
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _peer_addr)) => stream,
            Err(_) => {
                // Transient OS errors (EMFILE/ENFILE/ECONNABORTED) must not permanently kill
                // the relay listener.
                if state.lock().unwrap_or_else(|e| e.into_inner()).closed {
                    break;
                }
                tokio::time::sleep(ACCEPT_ERROR_BACKOFF).await;
                continue;
            }
        };
        let _ = stream.set_nodelay(true);

        // Hold `state` across admission check, task spawn, and map insertion so neither spawned
        // task can run `evict_relay_peer` before `guard.peers.insert(peer_id, handle)` completes.
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.closed {
            break;
        }
        if guard.peers.len() >= config.max_peers {
            continue;
        }

        let peer_id = next_peer_id;
        next_peer_id = next_peer_id.wrapping_add(1).max(1);

        let (reader, mut writer) = stream.into_split();
        let (tx, mut rx) = mpsc::channel::<Bytes>(config.per_peer_queue_cap);

        let writer_state = Arc::clone(&state);
        let writer_count = Arc::clone(&peer_count);
        let writer_task = tokio::spawn(async move {
            while let Some(frame) = rx.recv().await {
                if write_broker_frame(&mut writer, &frame).await.is_err() {
                    break;
                }
            }
            evict_relay_peer(&writer_state, &writer_count, peer_id);
        });

        let reader_state = Arc::clone(&state);
        let reader_count = Arc::clone(&peer_count);
        let max_frame_bytes = config.max_frame_bytes;
        let frame_read_timeout = config.frame_read_timeout;
        let reader_task = tokio::spawn(async move {
            let mut reader = reader;
            let mut read_buf = Vec::with_capacity(512);
            while read_broker_frame(
                &mut reader,
                max_frame_bytes,
                frame_read_timeout,
                &mut read_buf,
            )
            .await
            .is_ok()
            {
                let frame = Bytes::copy_from_slice(&read_buf);
                fanout_relay_frame(&reader_state, &reader_count, peer_id, frame);
            }
            evict_relay_peer(&reader_state, &reader_count, peer_id);
        });

        guard.peers.insert(
            peer_id,
            RelayPeer {
                tx,
                reader_abort: reader_task.abort_handle(),
                writer_abort: writer_task.abort_handle(),
            },
        );
        peer_count.store(guard.peers.len(), Ordering::Release);
    }
}

fn fanout_relay_frame(
    state: &Arc<Mutex<RelayState>>,
    peer_count: &Arc<AtomicUsize>,
    sender_id: u64,
    frame: Bytes,
) {
    let mut slow_peers: Vec<RelayPeer> = Vec::new();
    {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        let mut evict_ids: Vec<u64> = Vec::new();
        for (&other_id, peer) in &guard.peers {
            if other_id == sender_id {
                continue;
            }
            if peer.tx.try_send(frame.clone()).is_err() {
                evict_ids.push(other_id);
            }
        }
        for id in evict_ids {
            if let Some(peer) = guard.peers.remove(&id) {
                slow_peers.push(peer);
            }
        }
        if !slow_peers.is_empty() {
            peer_count.store(guard.peers.len(), Ordering::Release);
        }
    }
    for peer in slow_peers {
        peer.abort();
    }
}

fn evict_relay_peer(state: &Arc<Mutex<RelayState>>, peer_count: &Arc<AtomicUsize>, peer_id: u64) {
    let removed = {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        let peer = guard.peers.remove(&peer_id);
        if peer.is_some() {
            peer_count.store(guard.peers.len(), Ordering::Release);
        }
        peer
    };
    if let Some(peer) = removed {
        peer.abort();
    }
}
