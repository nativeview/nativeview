//! Shared hub state, frame encoding, passive backpressure flusher, and epoch generation.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use nativeview_hash::xxh64;
use nativeview_rpc::Tag64;
use nativeview_wire::{NvWireRpcHandle, NvWireTransportError};
use tokio::sync::Notify;

use super::index::HubState;
use crate::broker::InvalidationBroker;
use crate::codec::{encode_push_invalidate_into, frame_push_payload_into};

const BACKPRESSURE_FLUSH_INITIAL: Duration = Duration::from_millis(5);
const BACKPRESSURE_FLUSH_MAX: Duration = Duration::from_millis(50);

pub(crate) struct HubShared {
    pub(crate) server_epoch: u64,
    pub(super) inner: Mutex<HubState>,
    pub(super) wire: OnceLock<NvWireRpcHandle>,
    pub(super) next_wire_seq: AtomicU32,
    pub(super) has_backpressured: AtomicBool,
    pub(super) backpressure_notify: Arc<Notify>,
    pub(crate) has_broker: AtomicBool,
    pub(crate) next_broker_token: AtomicU64,
    pub(crate) broker: Mutex<Option<(u64, Arc<dyn InvalidationBroker>)>>,
}

impl HubShared {
    pub(super) fn encode_invalidate_frame_with(
        &self,
        seq: u64,
        invalidate_all: bool,
        tags: &[Tag64],
        payload_buf: &mut Vec<u8>,
        frame_buf: &mut Vec<u8>,
    ) -> Option<Bytes> {
        encode_push_invalidate_into(self.server_epoch, seq, invalidate_all, tags, payload_buf)
            .ok()?;
        let wire_seq = self.next_wire_seq.fetch_add(1, Ordering::Relaxed);
        frame_push_payload_into(wire_seq, payload_buf, frame_buf).ok()?;
        Some(Bytes::copy_from_slice(frame_buf))
    }

    pub(super) fn flush_all_backpressured(&self) -> (bool, bool) {
        let Some(wire) = self.wire.get() else {
            return (false, self.has_backpressured.load(Ordering::Acquire));
        };
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.backpressured_peers.is_empty() {
            self.has_backpressured.store(false, Ordering::Release);
            return (false, false);
        }
        let mut delivered_any = false;
        let mut idx = 0usize;
        while idx < st.backpressured_peers.len() {
            let sid = st.backpressured_peers[idx];
            let Some(seq) = st
                .peers
                .get(&sid)
                .filter(|p| p.pending_invalidate_all)
                .map(|p| p.pending_invalidate_all_seq.max(st.current_seq))
            else {
                st.backpressured_peers.swap_remove(idx);
                continue;
            };
            let HubState {
                ref mut scratch_payload,
                ref mut scratch_frame,
                ..
            } = *st;
            let Some(frame) =
                self.encode_invalidate_frame_with(seq, true, &[], scratch_payload, scratch_frame)
            else {
                idx += 1;
                continue;
            };
            match wire.try_send_to_peer(sid, frame) {
                Ok(()) => {
                    delivered_any = true;
                    st.clear_backpressured(sid, seq);
                }
                Err(NvWireTransportError::Backpressure(_)) => {
                    idx += 1;
                }
                Err(_) => {
                    st.backpressured_peers.swap_remove(idx);
                }
            }
        }
        let still_pending = !st.backpressured_peers.is_empty();
        self.has_backpressured.store(still_pending, Ordering::Release);
        (delivered_any, still_pending)
    }
}

pub(super) async fn run_backpressure_flusher(weak: Weak<HubShared>, notify: Arc<Notify>) {
    let mut backoff = BACKPRESSURE_FLUSH_INITIAL;
    loop {
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();

        let Some(shared) = weak.upgrade() else {
            break;
        };

        if !shared.has_backpressured.load(Ordering::Acquire) {
            backoff = BACKPRESSURE_FLUSH_INITIAL;
            drop(shared);
            notified.await;
            continue;
        }

        let (delivered_any, still_pending) = shared.flush_all_backpressured();
        drop(shared);
        if !still_pending {
            backoff = BACKPRESSURE_FLUSH_INITIAL;
            notified.await;
            continue;
        }

        let wait = if delivered_any {
            backoff = BACKPRESSURE_FLUSH_INITIAL;
            backoff
        } else {
            let cur = backoff;
            backoff = backoff.saturating_mul(2).min(BACKPRESSURE_FLUSH_MAX);
            cur
        };
        tokio::select! {
            biased;
            _ = notified => {
                backoff = BACKPRESSURE_FLUSH_INITIAL;
            }
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

const EPOCH_SEED: u64 = 0x4E56_455F_5055_5348; // "NV_PUSH"
static NEXT_EPOCH_SALT: AtomicU64 = AtomicU64::new(1);

pub(super) fn generate_epoch() -> u64 {
    let salt = NEXT_EPOCH_SALT.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut seed_bytes = [0u8; 16];
    seed_bytes[..8].copy_from_slice(&salt.to_le_bytes());
    seed_bytes[8..].copy_from_slice(&nanos.to_le_bytes());
    xxh64(&seed_bytes, EPOCH_SEED).max(1)
}
