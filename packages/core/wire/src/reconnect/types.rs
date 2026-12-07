//! Public event and backoff configuration types for [`crate::ReconnectingWireClient`].

use std::sync::Arc;
use std::time::Duration;

use nativeview_wire_core::NvWireFrame;

/// Callback fired on inbound frames and connection state transitions.
pub type WireWakeCallback = Arc<dyn Fn() + Send + Sync>;

/// Inbound event emitted by [`crate::ReconnectingWireClient`] in delivery order.
#[derive(Debug, Clone)]
pub enum WireInboundItem {
    /// A transport connection was established under monotonic local `session_id` (`1, 2, ...`).
    SessionStarted {
        /// Monotonic client-local connection epoch (`1, 2, ...`).
        session_id: u64,
        /// `true` if this connection replaced a prior dropped session, `false` on initial connect.
        reconnected: bool,
    },
    /// An `NvWireFrame` received on `session_id`.
    Frame {
        /// Client-local connection epoch on which the frame arrived.
        session_id: u64,
        /// Decoded inbound wire frame.
        frame: NvWireFrame,
    },
    /// The bounded inbound queue overflowed on `session_id`; stale deltas were dropped and
    /// consumers must reset / wait for a fresh `SceneKeyframe` (or `frame == 1`).
    Overflowed {
        /// Client-local connection epoch whose inbound queue overflowed.
        session_id: u64,
    },
}

/// Exponential backoff configuration for [`crate::ReconnectingWireClient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconnectConfig {
    /// Initial delay before the first reconnect attempt after a drop (default `100ms`).
    pub initial_backoff: Duration,
    /// Upper cap for exponential reconnect backoff (default `5s`).
    pub max_backoff: Duration,
}

impl Default for ReconnectConfig {
    fn default() -> Self {
        Self {
            initial_backoff: Duration::from_millis(100),
            max_backoff: Duration::from_secs(5),
        }
    }
}
