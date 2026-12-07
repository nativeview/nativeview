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
