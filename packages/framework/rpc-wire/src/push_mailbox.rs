//! Non-blocking coalesced mailbox bridging inbound `PushOp::Invalidate` & connection lifecycle
//! events from [`crate::client`] to [`crate::invalidation_bridge`].
//!
//! Producers (`run_client_dispatch`) NEVER `.await` on this mailbox so a slow or paused bridge can
//! never cause head-of-line blocking or deadlocks for multiplexed `RpcOp::Reply` traffic. Under
//! burst overflow (> [`PUSH_MAILBOX_CAP`] queued frames), queued frames collapse into a single
//! fail-closed `OverflowInvalidateAll` carrying the latest observed `(server_epoch, seq)` watermark.

use std::collections::VecDeque;
use std::sync::Mutex;

use nativeview_wire_core::NvWireFrame;
use tokio::sync::Notify;

use crate::wire_codec::PushInvalidateView;

pub(crate) const PUSH_MAILBOX_CAP: usize = 1024;

pub(crate) enum PushBridgeEvent {
    Connected { epoch: u64 },
    Frame(NvWireFrame),
    OverflowInvalidateAll { watermark: Option<(u64, u64)> },
    Disconnected { epoch: u64 },
}

struct MailboxState {
    pending_connected: Option<u64>,
    pending_disconnected: Option<u64>,
    frames: VecDeque<NvWireFrame>,
    overflow_invalidate_all: bool,
    overflow_watermark: Option<(u64, u64)>,
    closed: bool,
}

impl MailboxState {
    fn new() -> Self {
        Self {
            pending_connected: None,
            pending_disconnected: None,
            frames: VecDeque::new(),
            overflow_invalidate_all: false,
            overflow_watermark: None,
            closed: false,
        }
    }

    fn merge_watermark(&mut self, payload: &[u8]) {
        let Ok(view) = PushInvalidateView::decode(payload) else {
            return;
        };
        let next = (view.server_epoch, view.seq);
        match self.overflow_watermark {
            None => self.overflow_watermark = Some(next),
            Some((cur_ep, cur_seq)) => {
                if next.0 != cur_ep || next.1 > cur_seq {
                    self.overflow_watermark = Some(next);
                }
            }
        }
    }
}

pub(crate) struct PushMailbox {
    state: Mutex<MailboxState>,
    notify: Notify,
}

impl PushMailbox {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(MailboxState::new()),
            notify: Notify::new(),
        }
    }

    pub(crate) fn push_connected(&self, epoch: u64) {
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            // A fresh connection epoch supersedes any prior disconnect and queued frames from the
            // ended epoch; `PushOp::Sync` catches up from the bridge's last applied watermark.
            if !st.frames.is_empty() {
                st.frames.clear();
            }
            st.overflow_watermark = None;
            st.pending_disconnected = None;
            st.pending_connected = Some(epoch);
        }
        self.notify.notify_one();
    }

    pub(crate) fn push_disconnected(&self, epoch: u64) {
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.pending_connected == Some(epoch) {
                st.pending_connected = None;
            }
            st.pending_disconnected = Some(epoch);
        }
        self.notify.notify_one();
    }

    pub(crate) fn push_frame(&self, frame: NvWireFrame) {
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.overflow_invalidate_all {
                st.merge_watermark(&frame.payload);
            } else if st.frames.len() < PUSH_MAILBOX_CAP {
                st.frames.push_back(frame);
            } else {
                while let Some(dropped) = st.frames.pop_front() {
                    st.merge_watermark(&dropped.payload);
                }
                st.merge_watermark(&frame.payload);
                st.overflow_invalidate_all = true;
            }
        }
        self.notify.notify_one();
    }

    pub(crate) fn close(&self) {
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.closed = true;
        }
        self.notify.notify_waiters();
    }

    pub(crate) async fn next_event(&self) -> Option<PushBridgeEvent> {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(epoch) = st.pending_disconnected.take() {
                    return Some(PushBridgeEvent::Disconnected { epoch });
                }
                if let Some(epoch) = st.pending_connected.take() {
                    return Some(PushBridgeEvent::Connected { epoch });
                }
                if st.overflow_invalidate_all {
                    st.overflow_invalidate_all = false;
                    let watermark = st.overflow_watermark.take();
                    return Some(PushBridgeEvent::OverflowInvalidateAll { watermark });
                }
                if let Some(frame) = st.frames.pop_front() {
                    return Some(PushBridgeEvent::Frame(frame));
                }
                if st.closed {
                    return None;
                }
            }
            notified.await;
        }
    }
}
