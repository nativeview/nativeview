//! Forwards the `SERVICE_WINDOW` state of a paired thin client's rendering host (host
//! environment, safe-area and keyboard insets) to the remote app over `NvWireKind::HostEvents`.
//!
//! The host's reports live in a [`WindowStateLatch`] (the surface runtime's host router for
//! [`super::PairSession`], the client's own for [`super::replica::PairReplicaClient`]). Latest
//! wins: the current state goes upstream when a pairing session starts (connect and every
//! reconnect) and again whenever the host reports a change.

use nativeview_abi::{NvHostEventBatchBuilder, WindowStateLatch};
use nativeview_wire::ReconnectingWireClient;

#[derive(Default)]
pub(crate) struct WindowStateUplink {
    builder: NvHostEventBatchBuilder,
    replay: bool,
}

impl WindowStateUplink {
    /// A pairing session started: the remote app has none of this host's state yet.
    #[inline]
    pub(crate) fn on_session_started(&mut self) {
        self.replay = true;
    }

    /// Sends the latched state the remote app has not seen yet. Returns `true` when a batch was
    /// queued. Nothing is drained while disconnected; a batch lost to a dropped session is
    /// replayed by the next session start.
    pub(crate) fn flush(&mut self, latch: &WindowStateLatch, client: &ReconnectingWireClient) -> bool {
        if !client.is_connected() {
            return false;
        }
        if std::mem::take(&mut self.replay) {
            let _ = latch.rearm();
        }
        self.builder.clear();
        if latch.drain_into(&mut self.builder) == 0 {
            return false;
        }
        if client.send_host_events(self.builder.as_bytes()).is_err() {
            self.replay = true;
            return false;
        }
        true
    }
}
