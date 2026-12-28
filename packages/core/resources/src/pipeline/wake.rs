//! Coalesced frame-wake sink shared by every async resource pipeline (native worker pools and the
//! `wasm32` synchronous fallbacks): many completions between two frames fire one wake.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::external_frame::FrameWakeFn;

/// Coalesced frame-wake sink that collapses bursts of async completions into one wake callback.
#[derive(Default)]
pub struct CoalescedWake {
    sink: Mutex<Option<FrameWakeFn>>,
    has_sink: AtomicBool,
    pending: AtomicBool,
}

impl std::fmt::Debug for CoalescedWake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoalescedWake")
            .field("has_sink", &self.has_sink())
            .field("pending", &self.pending.load(Ordering::Relaxed))
            .finish()
    }
}

impl CoalescedWake {
    /// Installs or clears the sink and resets coalescing.
    pub fn set(&self, sink: Option<FrameWakeFn>) {
        let mut guard = self.sink.lock().unwrap_or_else(|e| e.into_inner());
        self.has_sink.store(sink.is_some(), Ordering::Release);
        self.pending.store(false, Ordering::Release);
        *guard = sink;
    }

    /// Returns `true` if a wake callback sink is currently installed.
    #[inline]
    pub fn has_sink(&self) -> bool {
        self.has_sink.load(Ordering::Acquire)
    }

    /// Re-arms the wake once the host has consumed the previous one (start of its frame).
    #[inline]
    pub fn clear_pending(&self) {
        self.pending.store(false, Ordering::Release);
    }

    /// Fires the sink unless a wake is already pending; the sink runs with no lock held.
    pub fn notify(&self) {
        if !self.has_sink() || self.pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let sink = self.sink.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match sink {
            Some(wake) => wake(),
            None => self.pending.store(false, Ordering::Release),
        }
    }
}

/// Shared per-node timed animation state container (Lottie, Particles) with zero-contention
/// empty fast-paths, coalesced frame-wake sink, and deterministic test clock offset.
#[cfg(not(target_arch = "wasm32"))]
pub struct TimedNodeStates<T> {
    nodes: Mutex<std::collections::HashMap<nativeview_abi::NodeId, T>>,
    has_nodes: AtomicBool,
    wake: CoalescedWake,
    test_offset_ns: std::sync::atomic::AtomicU64,
}

#[cfg(not(target_arch = "wasm32"))]
impl<T> Default for TimedNodeStates<T> {
    fn default() -> Self {
        Self {
            nodes: Mutex::new(std::collections::HashMap::new()),
            has_nodes: AtomicBool::new(false),
            wake: CoalescedWake::default(),
            test_offset_ns: std::sync::atomic::AtomicU64::new(0),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<T> TimedNodeStates<T> {
    /// Current monotonic instant plus any test-clock offset.
    #[inline]
    pub fn now(&self) -> std::time::Instant {
        let extra = self.test_offset_ns.load(Ordering::Relaxed);
        if extra == 0 {
            std::time::Instant::now()
        } else {
            std::time::Instant::now() + std::time::Duration::from_nanos(extra)
        }
    }

    /// Advances the deterministic test clock offset by `delta`.
    #[inline]
    pub fn advance_test_clock(&self, delta: std::time::Duration) {
        self.test_offset_ns
            .fetch_add(delta.as_nanos() as u64, Ordering::Relaxed);
    }

    /// Returns `true` when at least one node entry is tracked.
    #[inline]
    pub fn has_nodes(&self) -> bool {
        self.has_nodes.load(Ordering::Acquire)
    }

    /// Marks the container as having active tracked nodes.
    #[inline]
    pub fn mark_has_nodes(&self) {
        self.has_nodes.store(true, Ordering::Release);
    }

    /// Locks the per-node state map (recovering from poison).
    #[inline]
    pub fn lock_nodes(
        &self,
    ) -> std::sync::MutexGuard<'_, std::collections::HashMap<nativeview_abi::NodeId, T>> {
        nativeview_abi::lock_unpoison(&self.nodes)
    }

    /// Borrows the coalesced frame-wake sink.
    #[inline]
    pub fn wake(&self) -> &CoalescedWake {
        &self.wake
    }

    /// Removes `node` from the map, resetting the atomic fast-path when empty.
    pub fn remove_node(&self, node: nativeview_abi::NodeId) {
        if !self.has_nodes.load(Ordering::Acquire) {
            return;
        }
        let mut guard = self.lock_nodes();
        guard.remove(&node);
        if guard.is_empty() {
            self.has_nodes.store(false, Ordering::Release);
        }
    }

    /// Clears every tracked node and re-arms the coalesced wake sink.
    pub fn clear(&self) {
        if self.has_nodes.swap(false, Ordering::AcqRel) {
            self.lock_nodes().clear();
        }
        self.wake.clear_pending();
    }
}
