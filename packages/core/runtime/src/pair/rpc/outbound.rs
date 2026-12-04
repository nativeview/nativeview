//! Single-consumer bounded FIFO outbound pump for paired-device host RPC replies and event pushes.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_abi::{NvModStatus, NV_DIRECT_EVENT_FLAG_RETAINED};
use nativeview_wire::{
    encode_host_rpc_frame, HostRpcMsg, RpcLaneSender, MAX_HOST_RPC_PAYLOAD_BYTES,
};
use tokio::sync::Notify;

/// Bounded FIFO cap for queued outbound `EventPush` frames so event bursts never starve `CallResp`.
const MAX_OUTBOUND_EVENTS: usize = 256;
/// Hard ceiling on total queued outbound frames in the single-consumer FIFO pump.
const MAX_OUTBOUND_FRAMES: usize = 1024;

struct OutboundFrame {
    epoch: u64,
    is_event: bool,
    retained_key: Option<(u32, u32)>,
    bytes: Bytes,
}

struct OutboundFifoState {
    closed: bool,
    event_count: usize,
    queue: VecDeque<OutboundFrame>,
}

/// Single-consumer bounded FIFO outbound queue preserving exact frame order across `CallResp` and
/// `EventPush` without spawning detached out-of-order backpressure tasks.
pub(crate) struct OutboundFifo {
    state: Mutex<OutboundFifoState>,
    notify: Notify,
}

impl OutboundFifo {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(OutboundFifoState {
                closed: false,
                event_count: 0,
                queue: VecDeque::with_capacity(32),
            }),
            notify: Notify::new(),
        })
    }

    pub(crate) fn enqueue_call_resp(&self, epoch: u64, call_id: u64, status: i32, payload: Vec<u8>) {
        let msg = HostRpcMsg::CallResp {
            call_id,
            status,
            payload,
        };
        let encoded = match encode_host_rpc_frame(&msg, 0) {
            Ok(bytes) => bytes,
            Err(_) => {
                // Guarantee the caller always receives an error reply instead of hanging forever.
                let fallback = HostRpcMsg::CallResp {
                    call_id,
                    status: NvModStatus::Codec.as_i32(),
                    payload: Vec::new(),
                };
                let Ok(bytes) = encode_host_rpc_frame(&fallback, 0) else {
                    return;
                };
                bytes
            }
        };
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.closed {
            return;
        }
        if st.queue.len() >= MAX_OUTBOUND_FRAMES {
            // Evict an oldest queued non-retained event if present to make room for `CallResp`.
            if let Some(pos) = st
                .queue
                .iter()
                .position(|f| f.is_event && f.retained_key.is_none())
            {
                let _ = st.queue.remove(pos);
                st.event_count = st.event_count.saturating_sub(1);
            } else if let Some(pos) = st.queue.iter().position(|f| f.is_event) {
                let _ = st.queue.remove(pos);
                st.event_count = st.event_count.saturating_sub(1);
            } else {
                return;
            }
        }
        st.queue.push_back(OutboundFrame {
            epoch,
            is_event: false,
            retained_key: None,
            bytes: Bytes::from(encoded),
        });
        drop(st);
        self.notify.notify_one();
    }

    pub(crate) fn enqueue_event_push(
        &self,
        epoch: u64,
        service_id: u32,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) {
        if payload.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
            return;
        }
        let msg = HostRpcMsg::EventPush {
            service_id,
            event_id,
            flags,
            payload: payload.to_vec(),
        };
        let Ok(encoded) = encode_host_rpc_frame(&msg, 0) else {
            return;
        };
        let retained_key =
            ((flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0).then_some((service_id, event_id));
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.closed {
            return;
        }
        if let Some(key) = retained_key
            && let Some(existing) = st
                .queue
                .iter_mut()
                .rev()
                .find(|f| f.epoch == epoch && f.retained_key == Some(key))
        {
            existing.bytes = Bytes::from(encoded);
            drop(st);
            self.notify.notify_one();
            return;
        }
        if st.event_count >= MAX_OUTBOUND_EVENTS || st.queue.len() >= MAX_OUTBOUND_FRAMES {
            if let Some(pos) = st
                .queue
                .iter()
                .position(|f| f.is_event && f.retained_key.is_none())
            {
                let _ = st.queue.remove(pos);
                st.event_count = st.event_count.saturating_sub(1);
            } else if let Some(pos) = st.queue.iter().position(|f| f.is_event) {
                let _ = st.queue.remove(pos);
                st.event_count = st.event_count.saturating_sub(1);
            } else {
                return;
            }
        }
        st.event_count += 1;
        st.queue.push_back(OutboundFrame {
            epoch,
            is_event: true,
            retained_key,
            bytes: Bytes::from(encoded),
        });
        drop(st);
        self.notify.notify_one();
    }

    pub(crate) fn drop_epoch(&self, epoch: u64) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.queue.retain(|f| f.epoch != epoch);
        st.event_count = st.queue.iter().filter(|f| f.is_event).count();
    }

    pub(crate) fn close(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.closed = true;
        st.queue.clear();
        st.event_count = 0;
        drop(st);
        self.notify.notify_waiters();
    }

    pub(crate) async fn pump(self: Arc<Self>, sender: RpcLaneSender) {
        loop {
            let next = {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(item) = st.queue.pop_front() {
                    if item.is_event {
                        st.event_count = st.event_count.saturating_sub(1);
                    }
                    Some(item)
                } else if st.closed {
                    return;
                } else {
                    None
                }
            };
            match next {
                Some(item) => {
                    let _ = sender.send(item.epoch, item.bytes).await;
                }
                None => self.notify.notified().await,
            }
        }
    }
}
