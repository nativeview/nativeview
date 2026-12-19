//! Zero-copy sync dispatcher trait, reusable flat-arena drain scratch, and owned compatibility
//! records for [`super::direct::WebDirectState`].

use std::collections::VecDeque;
use std::sync::Arc;

use nativeview_abi::HostServiceId;

/// Maximum dead bytes kept in `WebDirectQueues::payloads` before overflow compaction runs.
pub(super) const MAX_OVERFLOW_PAYLOAD_BYTES: usize = 64 * 1024;

/// Optional synchronous zero-copy dispatcher installed by a host runtime to deliver borrowed
/// Direct-FFI completions and push events directly without copying into the deferred queue.
///
/// Return `true` when the item was handled synchronously from the borrowed slice; return `false`
/// when the receiver is re-entrantly busy so [`super::direct::WebDirectState`] falls back to
/// queuing into its reusable flat payload slab and firing `on_ready`.
pub trait WebDirectDispatcher: Send + Sync {
    /// Attempts synchronous zero-copy dispatch of an async completion; returns `true` if handled.
    fn try_dispatch_completion(&self, local_req_id: u64, status: i32, payload: &[u8]) -> bool;

    /// Attempts synchronous zero-copy dispatch of a push event; returns `true` if handled.
    fn try_dispatch_event(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool;
}

/// Borrowed view of one drained Direct-FFI async completion inside [`WebDirectDrainScratch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebDirectCompletionRef<'a> {
    /// App-local async request identifier allocated by the caller.
    pub local_req_id: u64,
    /// Raw `NvModStatus` / domain error integer status code.
    pub status: i32,
    /// Wire-encoded completion payload bytes borrowed from [`WebDirectDrainScratch`].
    pub payload: &'a [u8],
}

/// Borrowed view of one drained Direct-FFI push event inside [`WebDirectDrainScratch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebDirectEventRef<'a> {
    /// Emitting Direct-FFI host service identifier.
    pub service_id: HostServiceId,
    /// Module-defined event opcode.
    pub event_id: u32,
    /// Event flags bitmask (e.g. `NV_DIRECT_EVENT_FLAG_RETAINED`).
    pub flags: u32,
    /// Wire-encoded event payload bytes borrowed from [`WebDirectDrainScratch`].
    pub payload: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub(super) struct QueuedCompletion {
    pub(super) local_req_id: u64,
    pub(super) status: i32,
    pub(super) off: usize,
    pub(super) len: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct QueuedEvent {
    pub(super) service_id: HostServiceId,
    pub(super) event_id: u32,
    pub(super) flags: u32,
    pub(super) off: usize,
    pub(super) len: usize,
}

/// Reusable zero-allocation drain scratch for [`super::direct::WebDirectState::drain_into_scratch`].
///
/// Holds drained completion/event descriptors and a single swapped payload byte slab so steady-state
/// deferred drains perform zero per-item `Vec<u8>` allocations.
#[derive(Debug, Default)]
pub struct WebDirectDrainScratch {
    pub(super) completions: Vec<QueuedCompletion>,
    pub(super) events: Vec<QueuedEvent>,
    pub(super) payloads: Vec<u8>,
}

impl WebDirectDrainScratch {
    /// Creates a pre-sized drain scratch buffer.
    #[must_use]
    pub fn with_capacity(items: usize, payload_bytes: usize) -> Self {
        Self {
            completions: Vec::with_capacity(items),
            events: Vec::with_capacity(items),
            payloads: Vec::with_capacity(payload_bytes),
        }
    }

    /// Clears drained items while retaining backing capacity.
    pub fn clear(&mut self) {
        self.completions.clear();
        self.events.clear();
        self.payloads.clear();
    }

    /// Total number of drained completions and events currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.completions.len() + self.events.len()
    }

    /// Returns `true` when no drained completions or events are stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.completions.is_empty() && self.events.is_empty()
    }

    /// Iterates drained completions with zero-copy borrowed payload slices.
    pub fn completions(&self) -> impl ExactSizeIterator<Item = WebDirectCompletionRef<'_>> {
        self.completions.iter().map(|c| WebDirectCompletionRef {
            local_req_id: c.local_req_id,
            status: c.status,
            payload: &self.payloads[c.off..c.off + c.len],
        })
    }

    /// Iterates drained push events with zero-copy borrowed payload slices.
    pub fn events(&self) -> impl ExactSizeIterator<Item = WebDirectEventRef<'_>> {
        self.events.iter().map(|e| WebDirectEventRef {
            service_id: e.service_id,
            event_id: e.event_id,
            flags: e.flags,
            payload: &self.payloads[e.off..e.off + e.len],
        })
    }
}

/// One queued direct async completion ready to dispatch to the bound app's `LocalAsyncTable`.
#[derive(Debug, Clone)]
pub struct WebDirectCompletion {
    /// App-local async request identifier allocated by the caller.
    pub local_req_id: u64,
    /// Raw `NvModStatus` / domain error integer status code.
    pub status: i32,
    /// Wire-encoded completion payload bytes.
    pub payload: Vec<u8>,
}

/// One queued direct push event ready to dispatch via `NvApp::dispatch_direct_event`.
#[derive(Debug, Clone)]
pub struct WebDirectEvent {
    /// Emitting Direct-FFI host service identifier.
    pub service_id: HostServiceId,
    /// Module-defined event opcode.
    pub event_id: u32,
    /// Event flags bitmask (e.g. `NV_DIRECT_EVENT_FLAG_RETAINED`).
    pub flags: u32,
    /// Wire-encoded event payload bytes.
    pub payload: Vec<u8>,
}

pub(super) struct WebDirectQueues {
    pub(super) completions: VecDeque<QueuedCompletion>,
    pub(super) events: VecDeque<QueuedEvent>,
    pub(super) payloads: Vec<u8>,
    pub(super) on_ready: Option<Arc<dyn Fn() + Send + Sync>>,
    pub(super) dispatcher: Option<Arc<dyn WebDirectDispatcher>>,
}

impl WebDirectQueues {
    pub(super) fn append_payload(&mut self, bytes: &[u8]) -> (usize, usize) {
        let off = self.payloads.len();
        self.payloads.extend_from_slice(bytes);
        (off, bytes.len())
    }

    pub(super) fn compact_payloads_if_needed(&mut self) {
        if self.completions.is_empty() && self.events.is_empty() {
            self.payloads.clear();
            return;
        }
        if self.payloads.len() <= MAX_OVERFLOW_PAYLOAD_BYTES {
            return;
        }
        let mut compacted = Vec::with_capacity(self.payloads.len().min(MAX_OVERFLOW_PAYLOAD_BYTES));
        for c in &mut self.completions {
            let off = compacted.len();
            compacted.extend_from_slice(&self.payloads[c.off..c.off + c.len]);
            c.off = off;
        }
        for e in &mut self.events {
            let off = compacted.len();
            compacted.extend_from_slice(&self.payloads[e.off..e.off + e.len]);
            e.off = off;
        }
        self.payloads = compacted;
    }
}
