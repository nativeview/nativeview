//! Auto-reconnecting TCP client broker ([`TcpRoomBroker`]) and shared 4-byte LE length-prefixed
//! `NVSB` v2 TCP stream framing helpers.

use core::fmt;
use std::io::IoSlice;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::AbortHandle;

use super::codec::{
    MAX_ROOM_BROKER_FRAME_BYTES, ROOM_BROKER_HEADER_LEN, RoomBrokerHeader, RoomBrokerPacketView,
};
pub use super::relay::{DEFAULT_TCP_RELAY_MAX_PEERS, TcpRoomRelay, TcpRoomRelayConfig};
use super::{RoomBroker, RoomBrokerCallback, RoomBrokerSubscription, SubscriberList};

/// Default bounded per-peer outbound frame queue capacity on [`TcpRoomRelay`] and [`TcpRoomBroker`].
pub const DEFAULT_TCP_BROKER_QUEUE_CAP: usize = 256;

/// Default initial reconnect backoff for [`TcpRoomBroker`] (`50 ms`).
pub const DEFAULT_TCP_BROKER_INITIAL_BACKOFF: Duration = Duration::from_millis(50);

/// Default maximum reconnect backoff cap for [`TcpRoomBroker`] (`2 s`).
pub const DEFAULT_TCP_BROKER_MAX_BACKOFF: Duration = Duration::from_secs(2);

/// Default timeout for completing an in-progress frame read after its 4-byte length prefix arrives.
pub const DEFAULT_TCP_FRAME_READ_TIMEOUT: Duration = Duration::from_secs(10);

/// Default minimum cooldown between overflow-triggered `ResyncRequired` emissions (`250 ms`).
pub const DEFAULT_TCP_RESYNC_COOLDOWN: Duration = Duration::from_millis(250);

/// Cap above which reusable TCP read buffers are shrunk back after handling an oversized snapshot.
const READ_BUF_SHRINK_THRESHOLD: usize = 64 * 1024;

/// Minimum connection uptime (when no frame was exchanged) required before resetting reconnect backoff.
const MIN_HEALTHY_CONNECTION_DURATION: Duration = Duration::from_secs(1);

/// Configuration for [`TcpRoomBroker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpRoomBrokerConfig {
    /// Bounded outbound publish queue capacity (`>= 1`).
    pub outbound_queue_cap: usize,
    /// Initial reconnect backoff delay (`>= 5 ms`).
    pub initial_backoff: Duration,
    /// Maximum exponential reconnect backoff delay (`>= initial_backoff`).
    pub max_backoff: Duration,
    /// Maximum permitted `NVSB` v2 frame byte length (`<= MAX_ROOM_BROKER_FRAME_BYTES`).
    pub max_frame_bytes: usize,
    /// Maximum time allowed to finish reading an in-progress frame (`>= 100 ms`).
    pub frame_read_timeout: Duration,
    /// Minimum cooldown between overflow-triggered `ResyncRequired` notifications.
    pub resync_cooldown: Duration,
}

impl Default for TcpRoomBrokerConfig {
    fn default() -> Self {
        Self {
            outbound_queue_cap: DEFAULT_TCP_BROKER_QUEUE_CAP,
            initial_backoff: DEFAULT_TCP_BROKER_INITIAL_BACKOFF,
            max_backoff: DEFAULT_TCP_BROKER_MAX_BACKOFF,
            max_frame_bytes: MAX_ROOM_BROKER_FRAME_BYTES,
            frame_read_timeout: DEFAULT_TCP_FRAME_READ_TIMEOUT,
            resync_cooldown: DEFAULT_TCP_RESYNC_COOLDOWN,
        }
    }
}

impl TcpRoomBrokerConfig {
    /// Sets the bounded outbound publish queue depth (clamped to `>= 1`).
    #[inline]
    pub const fn with_outbound_queue_cap(mut self, cap: usize) -> Self {
        self.outbound_queue_cap = if cap == 0 { 1 } else { cap };
        self
    }

    /// Sets the initial and maximum exponential reconnect backoff delays.
    #[inline]
    pub fn with_backoff(mut self, initial: Duration, max: Duration) -> Self {
        let init = initial.max(Duration::from_millis(5));
        self.initial_backoff = init;
        self.max_backoff = max.max(init);
        self
    }

    /// Sets the maximum accepted `NVSB` v2 frame length in bytes.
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

    /// Sets the timeout for completing an in-progress frame read (clamped to `>= 100 ms`).
    #[inline]
    pub fn with_frame_read_timeout(mut self, timeout: Duration) -> Self {
        self.frame_read_timeout = timeout.max(Duration::from_millis(100));
        self
    }

    /// Sets the minimum cooldown between overflow-triggered `ResyncRequired` emissions.
    #[inline]
    pub const fn with_resync_cooldown(mut self, cooldown: Duration) -> Self {
        self.resync_cooldown = cooldown;
        self
    }
}

/// Auto-reconnecting TCP [`RoomBroker`] client connecting to a [`TcpRoomRelay`] with exponential
/// backoff, a bounded outbound queue, and automatic [`super::RoomBrokerNotification::ResyncRequired`]
/// emission after any disconnect or drained queue overflow.
///
/// Dropping [`TcpRoomBroker`] immediately aborts its background supervisor task.
pub struct TcpRoomBroker {
    addr: SocketAddr,
    max_frame_bytes: usize,
    subs: SubscriberList,
    outbound_tx: mpsc::Sender<Bytes>,
    connected: Arc<AtomicBool>,
    reconnect_count: Arc<AtomicU64>,
    dropped_outbound: Arc<AtomicU64>,
    overflow_resync_needed: Arc<AtomicBool>,
    overflow_notify: Arc<Notify>,
    shutdown_tx: watch::Sender<bool>,
    supervisor_abort: AbortHandle,
}

impl fmt::Debug for TcpRoomBroker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TcpRoomBroker")
            .field("addr", &self.addr)
            .field("connected", &self.is_connected())
            .field("reconnect_count", &self.reconnect_count())
            .field("dropped_outbound", &self.dropped_outbound_count())
            .finish()
    }
}

impl TcpRoomBroker {
    /// Spawns an auto-reconnecting [`TcpRoomBroker`] targeting `addr` on `handle` with default settings.
    pub fn connect(addr: SocketAddr, handle: tokio::runtime::Handle) -> Self {
        Self::connect_with_config(addr, handle, TcpRoomBrokerConfig::default())
    }

    /// Spawns an auto-reconnecting [`TcpRoomBroker`] targeting `addr` on `handle` with custom `config`.
    pub fn connect_with_config(
        addr: SocketAddr,
        handle: tokio::runtime::Handle,
        config: TcpRoomBrokerConfig,
    ) -> Self {
        let initial_backoff = config.initial_backoff.max(Duration::from_millis(5));
        let cfg = TcpRoomBrokerConfig {
            outbound_queue_cap: config.outbound_queue_cap.max(1),
            initial_backoff,
            max_backoff: config.max_backoff.max(initial_backoff),
            max_frame_bytes: config
                .max_frame_bytes
                .clamp(ROOM_BROKER_HEADER_LEN, MAX_ROOM_BROKER_FRAME_BYTES),
            frame_read_timeout: config.frame_read_timeout.max(Duration::from_millis(100)),
            resync_cooldown: config.resync_cooldown,
        };
        let subs = SubscriberList::new();
        let (outbound_tx, outbound_rx) = mpsc::channel::<Bytes>(cfg.outbound_queue_cap);
        let connected = Arc::new(AtomicBool::new(false));
        let reconnect_count = Arc::new(AtomicU64::new(0));
        let dropped_outbound = Arc::new(AtomicU64::new(0));
        let overflow_resync_needed = Arc::new(AtomicBool::new(false));
        let overflow_notify = Arc::new(Notify::new());
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let sup_subs = subs.clone();
        let sup_connected = Arc::clone(&connected);
        let sup_reconnects = Arc::clone(&reconnect_count);
        let sup_overflow = Arc::clone(&overflow_resync_needed);
        let sup_notify = Arc::clone(&overflow_notify);
        let join = handle.spawn(async move {
            run_tcp_broker_supervisor(
                addr,
                cfg,
                sup_subs,
                outbound_rx,
                sup_connected,
                sup_reconnects,
                sup_overflow,
                sup_notify,
                shutdown_rx,
            )
            .await;
        });

        Self {
            addr,
            max_frame_bytes: cfg.max_frame_bytes,
            subs,
            outbound_tx,
            connected,
            reconnect_count,
            dropped_outbound,
            overflow_resync_needed,
            overflow_notify,
            shutdown_tx,
            supervisor_abort: join.abort_handle(),
        }
    }

    /// Returns the target relay address.
    #[inline]
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Returns `true` while the TCP link to the relay is currently established.
    #[inline]
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    /// Returns the cumulative number of completed reconnects after an earlier connection dropped.
    #[inline]
    pub fn reconnect_count(&self) -> u64 {
        self.reconnect_count.load(Ordering::Acquire)
    }

    /// Returns the cumulative number of outbound packets shed because the bounded queue was full.
    #[inline]
    pub fn dropped_outbound_count(&self) -> u64 {
        self.dropped_outbound.load(Ordering::Acquire)
    }

    /// Stops the background supervisor task and closes the active TCP connection cleanly.
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
        self.supervisor_abort.abort();
        self.connected.store(false, Ordering::Release);
    }
}

impl Drop for TcpRoomBroker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl RoomBroker for TcpRoomBroker {
    fn publish_packet(&self, packet: &[u8]) {
        let _ = self.try_publish_packet(packet);
    }

    fn try_publish_packet(&self, packet: &[u8]) -> bool {
        if packet.len() > self.max_frame_bytes || RoomBrokerPacketView::decode(packet).is_err() {
            return true;
        }
        if !self.connected.load(Ordering::Acquire) {
            self.dropped_outbound.fetch_add(1, Ordering::Relaxed);
            self.overflow_resync_needed.store(true, Ordering::Release);
            return false;
        }
        if self
            .outbound_tx
            .try_send(Bytes::copy_from_slice(packet))
            .is_err()
        {
            self.dropped_outbound.fetch_add(1, Ordering::Relaxed);
            self.overflow_resync_needed.store(true, Ordering::Release);
            self.overflow_notify.notify_one();
            return false;
        }
        true
    }

    fn subscribe(&self, cb: RoomBrokerCallback) -> RoomBrokerSubscription {
        self.subs.subscribe(cb)
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_tcp_broker_supervisor(
    addr: SocketAddr,
    config: TcpRoomBrokerConfig,
    subs: SubscriberList,
    mut outbound_rx: mpsc::Receiver<Bytes>,
    connected: Arc<AtomicBool>,
    reconnect_count: Arc<AtomicU64>,
    overflow_resync_needed: Arc<AtomicBool>,
    overflow_notify: Arc<Notify>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut backoff = config.initial_backoff;
    let mut ever_connected = false;
    let mut had_disconnect = false;

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        let stream = tokio::select! {
            biased;
            _ = shutdown_rx.changed() => break,
            res = TcpStream::connect(addr) => match res {
                Ok(s) => s,
                Err(_) => {
                    had_disconnect = true;
                    if !sleep_or_shutdown(backoff, &mut shutdown_rx).await {
                        break;
                    }
                    backoff = backoff.saturating_mul(2).min(config.max_backoff);
                    continue;
                }
            }
        };

        let _ = stream.set_nodelay(true);
        let connected_at = Instant::now();
        let exchanged_frame = Arc::new(AtomicBool::new(false));
        connected.store(true, Ordering::Release);

        let overflowed = overflow_resync_needed.swap(false, Ordering::AcqRel);
        let needs_resync = ever_connected || had_disconnect || overflowed;
        if ever_connected {
            reconnect_count.fetch_add(1, Ordering::Release);
        }
        ever_connected = true;

        let mut last_resync_emit = None;
        if needs_resync {
            // Discard stale pre-partition packets before emitting authoritative snapshots/resync.
            while outbound_rx.try_recv().is_ok() {}
            subs.notify_resync();
            last_resync_emit = Some(Instant::now());
        }

        let (mut reader, mut writer) = stream.into_split();
        let max_frame_bytes = config.max_frame_bytes;
        let frame_read_timeout = config.frame_read_timeout;
        let read_subs = subs.clone();
        let read_exchanged = Arc::clone(&exchanged_frame);

        let read_loop = async {
            let mut read_buf = Vec::with_capacity(512);
            while let Ok(hdr) = read_broker_frame(
                &mut reader,
                max_frame_bytes,
                frame_read_timeout,
                &mut read_buf,
            )
            .await
            {
                read_exchanged.store(true, Ordering::Release);
                if let Ok(view) = hdr.into_view(&read_buf[ROOM_BROKER_HEADER_LEN..]) {
                    read_subs.notify_packet(view);
                }
            }
        };

        let write_subs = subs.clone();
        let write_overflow = Arc::clone(&overflow_resync_needed);
        let write_notify = Arc::clone(&overflow_notify);
        let write_exchanged = Arc::clone(&exchanged_frame);
        let resync_cooldown = config.resync_cooldown;

        let write_loop = async {
            run_tcp_write_loop(
                &mut writer,
                &mut outbound_rx,
                &write_subs,
                &write_overflow,
                &write_notify,
                &write_exchanged,
                resync_cooldown,
                last_resync_emit,
            )
            .await;
        };

        tokio::select! {
            biased;
            _ = shutdown_rx.changed() => {
                connected.store(false, Ordering::Release);
                break;
            }
            _ = read_loop => {}
            _ = write_loop => {}
        }

        connected.store(false, Ordering::Release);
        had_disconnect = true;

        // Only reset exponential backoff if the session proved healthy (stayed alive >= 1s or
        // exchanged at least one valid frame), preventing tight reconnect loops on flapping relays.
        if connected_at.elapsed() >= MIN_HEALTHY_CONNECTION_DURATION
            || exchanged_frame.load(Ordering::Acquire)
        {
            backoff = config.initial_backoff;
        }

        if !sleep_or_shutdown(backoff, &mut shutdown_rx).await {
            break;
        }
        backoff = backoff.saturating_mul(2).min(config.max_backoff);
    }

    connected.store(false, Ordering::Release);
}

#[allow(clippy::too_many_arguments)]
async fn run_tcp_write_loop<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    outbound_rx: &mut mpsc::Receiver<Bytes>,
    subs: &SubscriberList,
    overflow_resync_needed: &AtomicBool,
    overflow_notify: &Notify,
    exchanged_frame: &AtomicBool,
    resync_cooldown: Duration,
    mut last_resync_emit: Option<Instant>,
) {
    loop {
        // First drain any immediately available frames before considering an overflow resync so
        // emitting `ResyncRequired` into a still-saturated queue never livelocks.
        while let Ok(frame) = outbound_rx.try_recv() {
            if write_broker_frame(writer, &frame).await.is_err() {
                return;
            }
            exchanged_frame.store(true, Ordering::Release);
        }

        if overflow_resync_needed.load(Ordering::Acquire) {
            let remaining = last_resync_emit
                .and_then(|t| resync_cooldown.checked_sub(t.elapsed()))
                .unwrap_or(Duration::ZERO);
            if remaining.is_zero() {
                overflow_resync_needed.store(false, Ordering::Release);
                last_resync_emit = Some(Instant::now());
                subs.notify_resync();
                continue;
            }
            tokio::select! {
                biased;
                maybe_frame = outbound_rx.recv() => {
                    let Some(frame) = maybe_frame else { return };
                    if write_broker_frame(writer, &frame).await.is_err() {
                        return;
                    }
                    exchanged_frame.store(true, Ordering::Release);
                }
                _ = tokio::time::sleep(remaining) => {}
            }
            continue;
        }

        tokio::select! {
            biased;
            maybe_frame = outbound_rx.recv() => {
                let Some(frame) = maybe_frame else { return };
                if write_broker_frame(writer, &frame).await.is_err() {
                    return;
                }
                exchanged_frame.store(true, Ordering::Release);
            }
            _ = overflow_notify.notified() => {}
        }
    }
}

async fn sleep_or_shutdown(delay: Duration, shutdown_rx: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        biased;
        _ = shutdown_rx.changed() => false,
        _ = tokio::time::sleep(delay) => !*shutdown_rx.borrow(),
    }
}

/// Reads one 4-byte LE length-prefixed `NVSB` v2 frame, validating the 27-byte header on the
/// stack BEFORE allocating payload bytes, bounding in-progress reads with `frame_read_timeout`,
/// and shrinking oversized reusable buffers back to `<= 64 KiB` on smaller subsequent frames.
pub(super) async fn read_broker_frame<R: AsyncReadExt + Unpin>(
    reader: &mut R,
    max_frame_bytes: usize,
    frame_read_timeout: Duration,
    buf: &mut Vec<u8>,
) -> std::io::Result<RoomBrokerHeader> {
    let mut len_bytes = [0u8; 4];
    reader.read_exact(&mut len_bytes).await?;
    let len = u32::from_le_bytes(len_bytes) as usize;
    if len < ROOM_BROKER_HEADER_LEN || len > max_frame_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "NVSB frame length out of bounds",
        ));
    }

    tokio::time::timeout(frame_read_timeout, async {
        let mut hdr_buf = [0u8; ROOM_BROKER_HEADER_LEN];
        reader.read_exact(&mut hdr_buf).await?;
        let hdr = RoomBrokerHeader::decode(&hdr_buf).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid NVSB broker header",
            )
        })?;
        let expected_len = ROOM_BROKER_HEADER_LEN + hdr.payload_len as usize;
        if expected_len != len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "NVSB frame length prefix mismatch",
            ));
        }

        if buf.capacity() > READ_BUF_SHRINK_THRESHOLD && len <= READ_BUF_SHRINK_THRESHOLD {
            buf.clear();
            buf.shrink_to(READ_BUF_SHRINK_THRESHOLD);
        }
        buf.resize(len, 0);
        buf[..ROOM_BROKER_HEADER_LEN].copy_from_slice(&hdr_buf);
        if hdr.payload_len > 0 {
            reader
                .read_exact(&mut buf[ROOM_BROKER_HEADER_LEN..len])
                .await?;
        }
        Ok(hdr)
    })
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "NVSB frame read timed out"))?
}

pub(super) async fn write_broker_frame<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    frame: &[u8],
) -> std::io::Result<()> {
    let len = u32::try_from(frame.len()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "NVSB frame exceeds u32 length prefix",
        )
    })?;
    let len_bytes = len.to_le_bytes();
    let mut header_off = 0usize;
    let mut body_off = 0usize;
    while header_off < 4 || body_off < frame.len() {
        let written = if header_off < 4 {
            let bufs = [
                IoSlice::new(&len_bytes[header_off..]),
                IoSlice::new(&frame[body_off..]),
            ];
            writer.write_vectored(&bufs).await?
        } else {
            writer.write(&frame[body_off..]).await?
        };
        if written == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "failed to write NVSB broker frame",
            ));
        }
        let header_rem = 4 - header_off;
        if written <= header_rem {
            header_off += written;
        } else {
            header_off = 4;
            body_off += written - header_rem;
        }
    }
    Ok(())
}
