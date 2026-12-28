//! Reactive realtime connection status and pause/resume hook ([`use_realtime`] / [`UseRealtime`]).

use nativeview_query::{RealtimeConnectionState, RealtimeError};
use nativeview_reactive::StoredValue;

use crate::bridge::{consume_bridge, QueryBridge};

/// `Copy` reactive handle observing the active [`nativeview_query::RealtimeBridge`] attached to
/// the nearest [`crate::QueryClientProvider`].
#[derive(Clone, Copy)]
pub struct UseRealtime {
    bridge: StoredValue<QueryBridge>,
}

impl UseRealtime {
    /// Returns the current [`RealtimeConnectionState`] (or [`RealtimeConnectionState::Disconnected`]
    /// when no realtime source is attached; zero heap allocations).
    #[inline]
    pub fn state(&self) -> RealtimeConnectionState {
        self.bridge.with(|b| {
            b.clear_trigger().track();
            b.realtime_trigger().track();
            b.realtime()
                .map_or(RealtimeConnectionState::Disconnected, |rt| rt.state())
        })
    }

    /// Returns `true` when the active realtime stream is [`RealtimeConnectionState::Connected`]
    /// (zero heap allocations).
    #[inline]
    pub fn is_connected(&self) -> bool {
        self.state() == RealtimeConnectionState::Connected
    }

    /// Returns `true` when the active realtime stream is currently reconnecting (zero allocs).
    #[inline]
    pub fn is_reconnecting(&self) -> bool {
        matches!(self.state(), RealtimeConnectionState::Reconnecting { .. })
    }

    /// Returns how many `Reconnecting -> Connected` recoveries the current realtime bridge has
    /// completed (zero heap allocations).
    #[inline]
    pub fn reconnect_count(&self) -> u32 {
        self.bridge.with(|b| {
            b.clear_trigger().track();
            b.realtime_trigger().track();
            b.realtime().map_or(0, |rt| rt.reconnect_count())
        })
    }

    /// Returns the most recent [`RealtimeError`] reported by the active realtime bridge, if any.
    pub fn last_error(&self) -> Option<RealtimeError> {
        self.bridge.with(|b| {
            b.clear_trigger().track();
            b.realtime_trigger().track();
            b.realtime().and_then(|rt| rt.last_error())
        })
    }

    /// Returns the most recent non-empty server event ID observed by the active realtime bridge.
    pub fn last_event_id(&self) -> Option<String> {
        self.bridge.with(|b| {
            b.clear_trigger().track();
            b.realtime_trigger().track();
            b.realtime().and_then(|rt| rt.last_event_id())
        })
    }

    /// Pauses the currently attached realtime stream, if any.
    #[inline]
    pub fn pause(&self) {
        self.bridge.with(|b| {
            if let Some(rt) = b.realtime() {
                rt.pause();
            }
        });
    }

    /// Resumes the currently attached realtime stream, if any.
    #[inline]
    pub fn resume(&self) {
        self.bridge.with(|b| {
            if let Some(rt) = b.realtime() {
                rt.resume();
            }
        });
    }
}

/// Returns a `Copy` reactive handle observing the nearest [`crate::QueryClientProvider`]'s
/// realtime connection state.
#[inline]
pub fn use_realtime() -> UseRealtime {
    UseRealtime {
        bridge: StoredValue::new(consume_bridge()),
    }
}
