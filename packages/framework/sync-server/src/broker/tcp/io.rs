//! Reconnecting TCP supervisor loop and 4-byte LE length-prefixed `NVSB` v2 frame I/O helpers.

use std::io::IoSlice;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Notify, mpsc, watch};

use super::TcpRoomBrokerConfig;
use crate::broker::SubscriberList;
use crate::broker::codec::{ROOM_BROKER_HEADER_LEN, RoomBrokerHeader};

/// Cap above which reusable TCP read buffers are shrunk back after handling an oversized snapshot.
const READ_BUF_SHRINK_THRESHOLD: usize = 64 * 1024;

/// Minimum connection uptime (when no frame was exchanged) required before resetting reconnect backoff.
const MIN_HEALTHY_CONNECTION_DURATION: Duration = Duration::from_secs(1);

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_tcp_broker_supervisor(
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
pub(in crate::broker) async fn read_broker_frame<R: AsyncReadExt + Unpin>(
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

pub(in crate::broker) async fn write_broker_frame<W: AsyncWriteExt + Unpin>(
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
