//! Deterministic, zero-I/O [`MemoryRealtimeSource`] for headless tests and simulated push
//! streams across native and `wasm32`.

use crate::engine::CacheLock;
use crate::types::Shared;

use super::{
    RealtimeConnectionState, RealtimeError, RealtimeErrorCallback, RealtimeEventCallback,
    RealtimeRawEvent, RealtimeSource, RealtimeStateCallback,
};

#[derive(Default)]
struct MemorySourceState {
    on_event: Option<RealtimeEventCallback>,
    on_state: Option<RealtimeStateCallback>,
    on_error: Option<RealtimeErrorCallback>,
    started: bool,
    paused: bool,
    closed: bool,
    start_count: u32,
    pause_count: u32,
    resume_count: u32,
}

/// Controllable in-memory [`RealtimeSource`] for deterministic unit, adversarial, and integration
/// tests.
#[derive(Clone)]
pub struct MemoryRealtimeSource {
    state: Shared<CacheLock<MemorySourceState>>,
}

impl Default for MemoryRealtimeSource {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for MemoryRealtimeSource {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.state.with(|s| {
            f.debug_struct("MemoryRealtimeSource")
                .field("started", &s.started)
                .field("paused", &s.paused)
                .field("closed", &s.closed)
                .finish()
        })
    }
}

impl MemoryRealtimeSource {
    /// Creates an idle [`MemoryRealtimeSource`].
    pub fn new() -> Self {
        Self {
            state: Shared::new(CacheLock::new(MemorySourceState::default())),
        }
    }

    /// Delivers `event` to the attached bridge (no-op if paused, closed, or not started).
    pub fn emit_event(&self, event: RealtimeRawEvent) {
        let cb = self.state.with(|s| {
            if s.closed || s.paused {
                None
            } else {
                s.on_event.clone()
            }
        });
        if let Some(cb) = cb {
            cb(event);
        }
    }

    /// Transitions the simulated connection state and notifies the attached bridge.
    pub fn set_state(&self, next: RealtimeConnectionState) {
        let cb = self.state.with(|s| {
            if s.closed && next != RealtimeConnectionState::Closed {
                None
            } else {
                s.on_state.clone()
            }
        });
        if let Some(cb) = cb {
            cb(next);
        }
    }

    /// Reports a simulated [`RealtimeError`] to the attached bridge (no-op if closed).
    pub fn emit_error(&self, err: RealtimeError) {
        let cb = self.state.with(|s| {
            if s.closed {
                None
            } else {
                s.on_error.clone()
            }
        });
        if let Some(cb) = cb {
            cb(err);
        }
    }

    /// Returns `true` after [`RealtimeSource::start`] has been called.
    #[inline]
    pub fn is_started(&self) -> bool {
        self.state.with(|s| s.started)
    }

    /// Returns `true` while paused.
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.state.with(|s| s.paused)
    }

    /// Returns `true` after [`RealtimeSource::close`] has been called.
    #[inline]
    pub fn is_closed(&self) -> bool {
        self.state.with(|s| s.closed)
    }

    /// Returns how many times [`RealtimeSource::start`] was invoked.
    #[inline]
    pub fn start_count(&self) -> u32 {
        self.state.with(|s| s.start_count)
    }

    /// Returns how many times [`RealtimeSource::pause`] was invoked.
    #[inline]
    pub fn pause_count(&self) -> u32 {
        self.state.with(|s| s.pause_count)
    }

    /// Returns how many times [`RealtimeSource::resume`] was invoked.
    #[inline]
    pub fn resume_count(&self) -> u32 {
        self.state.with(|s| s.resume_count)
    }
}

impl RealtimeSource for MemoryRealtimeSource {
    fn start(
        &self,
        on_event: RealtimeEventCallback,
        on_state: RealtimeStateCallback,
        on_error: RealtimeErrorCallback,
    ) {
        let state_cb = self.state.with(|s| {
            if s.closed {
                return None;
            }
            s.started = true;
            s.paused = false;
            s.start_count = s.start_count.saturating_add(1);
            s.on_event = Some(on_event);
            s.on_state = Some(Shared::clone(&on_state));
            s.on_error = Some(on_error);
            Some(on_state)
        });
        if let Some(cb) = state_cb {
            cb(RealtimeConnectionState::Connecting);
        }
    }

    fn pause(&self) {
        let state_cb = self.state.with(|s| {
            if s.closed || s.paused {
                return None;
            }
            s.paused = true;
            s.pause_count = s.pause_count.saturating_add(1);
            s.on_state.clone()
        });
        if let Some(cb) = state_cb {
            cb(RealtimeConnectionState::Paused);
        }
    }

    fn resume(&self) {
        let state_cb = self.state.with(|s| {
            if s.closed || !s.paused {
                return None;
            }
            s.paused = false;
            s.resume_count = s.resume_count.saturating_add(1);
            s.on_state.clone()
        });
        if let Some(cb) = state_cb {
            cb(RealtimeConnectionState::Connecting);
        }
    }

    fn close(&self) {
        let state_cb = self.state.with(|s| {
            if s.closed {
                return None;
            }
            s.closed = true;
            s.paused = false;
            s.on_event = None;
            s.on_error = None;
            s.on_state.take()
        });
        if let Some(cb) = state_cb {
            cb(RealtimeConnectionState::Closed);
        }
    }
}
