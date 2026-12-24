//! Mailbox, coalescing rules, and strict-FIFO output buffers shared between the UI thread
//! and the dedicated `nv-guest-worker` thread.

use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex};

use nativeview_abi::{ColorScheme, HostServiceId, KeyOutcome, NodeId};
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::WakeBridge;

use super::super::hooks::CachedTickDemand;
use super::super::host_core::DeferredInspectorCalls;

pub(super) const MAX_PENDING_EMITTED: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CoalesceKind {
    None,
    PointerMove,
    Scroll(NodeId),
}

pub(super) struct DispatchReply {
    pub(super) dirty: bool,
    pub(super) close_request: bool,
    pub(super) key_outcome: KeyOutcome,
}

/// Where a synchronous dispatch reply goes, and whether its caller stopped waiting.
pub(super) type DispatchReplyTx = (SyncSender<DispatchReply>, Arc<AtomicBool>);

pub(super) enum WorkerCmd {
    PrimeInitialFrame {
        props_bin: Option<Vec<u8>>,
        done: SyncSender<()>,
    },
    RenderInitial,
    Dispatch {
        wire_bytes: Vec<u8>,
        has_user_activation: bool,
        coalesce_kind: CoalesceKind,
        reply: Option<DispatchReplyTx>,
    },
    SetProps {
        encoded: Vec<u8>,
    },
    SetColorScheme {
        scheme: ColorScheme,
    },
    RestoreState {
        state: Vec<u8>,
    },
    DispatchHostEvents {
        batch: Vec<u8>,
    },
    DispatchDirectCompletion {
        local_req_id: u64,
        status: i32,
        payload: Vec<u8>,
    },
    DispatchDirectEvent {
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: Vec<u8>,
    },
    Snapshot {
        reply: SyncSender<Vec<u8>>,
    },
}

pub(super) struct WorkerMailbox {
    pub(super) shutdown: bool,
    pub(super) pending_tick: Option<u64>,
    pub(super) poll_async: bool,
    pub(super) queue: VecDeque<WorkerCmd>,
}

impl WorkerMailbox {
    fn new() -> Self {
        Self {
            shutdown: false,
            pending_tick: None,
            poll_async: false,
            queue: VecDeque::new(),
        }
    }

    fn push_cmd(&mut self, cmd: WorkerCmd) {
        if let WorkerCmd::Dispatch {
            ref wire_bytes,
            coalesce_kind,
            reply: None,
            ..
        } = cmd
            && coalesce_kind != CoalesceKind::None
            && let Some(WorkerCmd::Dispatch {
                wire_bytes: prev_wire,
                coalesce_kind: prev_kind,
                reply: None,
                ..
            }) = self.queue.back_mut()
            && *prev_kind == coalesce_kind
        {
            prev_wire.clear();
            prev_wire.extend_from_slice(wire_bytes);
            return;
        }
        self.queue.push_back(cmd);
    }
}

#[derive(Default)]
pub(super) struct WorkerOutput {
    /// Strict FIFO of sanitized `NV02` wire frames — never drops intermediate frames so
    /// `replica_store` delta continuity is preserved.
    pub(super) ready_frames: VecDeque<Vec<u8>>,
    pub(super) pending_captures: Vec<PointerCaptureRequest>,
    pub(super) pending_close_request: bool,
    pub(super) pending_emitted: VecDeque<Vec<u8>>,
    pub(super) cached_demand: CachedTickDemand,
}

impl WorkerOutput {
    #[inline]
    pub(super) fn has_pending_ui_work(&self) -> bool {
        !self.ready_frames.is_empty()
            || !self.pending_captures.is_empty()
            || self.pending_close_request
            || !self.pending_emitted.is_empty()
    }
}

pub(super) struct WorkerShared {
    pub(super) mailbox: Mutex<WorkerMailbox>,
    pub(super) condvar: Condvar,
    pub(super) output: Mutex<WorkerOutput>,
    pub(super) has_ready_output: AtomicBool,
    pub(super) wake_bridge: Mutex<Option<Arc<WakeBridge>>>,
    pub(super) deferred_inspector_calls: DeferredInspectorCalls,
}

impl WorkerShared {
    pub(super) fn new() -> Self {
        Self {
            mailbox: Mutex::new(WorkerMailbox::new()),
            condvar: Condvar::new(),
            output: Mutex::new(WorkerOutput::default()),
            has_ready_output: AtomicBool::new(false),
            wake_bridge: Mutex::new(None),
            deferred_inspector_calls: Arc::new(Mutex::new(VecDeque::new())),
        }
    }

    pub(super) fn wake_host(&self) {
        let bridge = self
            .wake_bridge
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(b) = bridge {
            b.trigger();
        }
    }

    pub(super) fn signal_poll_async(&self) {
        let mut mb = self.mailbox.lock().unwrap_or_else(|e| e.into_inner());
        mb.poll_async = true;
        drop(mb);
        self.condvar.notify_one();
    }

    pub(super) fn enqueue(&self, cmd: WorkerCmd) {
        let mut mb = self.mailbox.lock().unwrap_or_else(|e| e.into_inner());
        if mb.shutdown {
            return;
        }
        mb.push_cmd(cmd);
        drop(mb);
        self.condvar.notify_one();
    }

    pub(super) fn enqueue_tick(&self, now_ms: u64) {
        let mut mb = self.mailbox.lock().unwrap_or_else(|e| e.into_inner());
        if mb.shutdown {
            return;
        }
        mb.pending_tick = Some(now_ms);
        drop(mb);
        self.condvar.notify_one();
    }
}
