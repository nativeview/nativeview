//! Detached Remote DevTools WebSocket transport, connection status model, and header bar.

pub mod connection_bar;
#[cfg(not(target_arch = "wasm32"))]
pub mod ws_codec;
#[cfg(not(target_arch = "wasm32"))]
pub mod ws_transport;
#[cfg(not(target_arch = "wasm32"))]
pub mod ws_url;

use std::collections::BTreeSet;
use std::rc::Rc;

use nativeview_reactive::untrack;

use crate::reactivity::ReactiveValueMap;
use crate::state::DevToolsState;

/// Callback invoked when the user clicks Connect / Reconnect in the detached remote header bar.
pub type ReconnectFn = Rc<dyn Fn(&str) -> Result<RemoteConnectionInfo, String>>;

/// Connection lifecycle state for a detached remote DevTools target.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ConnectionStatus {
    /// Transport is connected and serving live snapshots.
    #[default]
    Connected,
    /// Reconnection handshake is in progress.
    Connecting,
    /// Transport is disconnected with a diagnostic reason.
    Disconnected(String),
}

impl ConnectionStatus {
    /// Short badge label for the connection header bar.
    #[inline]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Connected => "Connected",
            Self::Connecting => "Connecting",
            Self::Disconnected(_) => "Disconnected",
        }
    }
}

/// Live metadata describing the remote `nv debug` connection shown in Detached mode.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemoteConnectionInfo {
    /// Endpoint URL (`ws://127.0.0.1:4123` or `stdio://nv-debug-proxy`).
    pub url: String,
    /// Current connection state.
    pub status: ConnectionStatus,
    /// Most recent round-trip latency in microseconds, when available.
    pub last_rtt_us: Option<u64>,
    /// Short transport label (`"ws"`, `"proxy"`, `"in-process"`).
    pub target_label: String,
}

impl DevToolsState {
    /// Configures the remote connection metadata displayed in the detached connection bar.
    pub fn set_remote_info(&self, info: RemoteConnectionInfo) {
        self.remote_url_draft.set(info.url.clone());
        let next_gen = untrack(|| self.remote_url_gen.get()).wrapping_add(1);
        self.remote_url_gen.set(next_gen);
        self.remote_info.set(info);
    }

    /// Marks the active remote endpoint disconnected and clears stale RTT telemetry.
    pub(crate) fn mark_remote_disconnected(&self, reason: String) {
        let mut info = untrack(|| self.remote_info.get());
        info.status = ConnectionStatus::Disconnected(reason);
        info.last_rtt_us = None;
        self.remote_info.set(info);
    }

    /// Clears target-specific selection, collapse, draft, and diagnostic state before switching
    /// to a new remote target.
    pub(crate) fn reset_target_state(&self) {
        self.selected_id.set(None);
        self.hovered_id.set(None);
        self.detail.set(None);
        self.collapsed.set(BTreeSet::new());
        self.editing.set(None);
        self.selected_reactive.set(None);
        self.selected_frame.set(None);
        self.reactive_values.set(ReactiveValueMap::default());
        self.node_plugin_frames.set(Vec::new());
        self.plugin_frame.set(None);
    }

    /// Updates the editable `ws://` target URL draft in the connection bar.
    pub fn update_remote_url_draft(&self, url: String) {
        self.remote_url_draft.set(url);
    }

    /// Attempts to connect or reconnect to the endpoint in `remote_url_draft` (or `url_override`),
    /// resetting per-target state and refreshing all DevTools panels on success.
    pub fn reconnect_remote(&self, url_override: Option<&str>) -> bool {
        let target = url_override
            .map(str::trim)
            .map(str::to_owned)
            .unwrap_or_else(|| untrack(|| self.remote_url_draft.get().trim().to_owned()));
        if target.is_empty() {
            self.status_error
                .set(Some("Enter a ws://host:port target URL".to_owned()));
            return false;
        }
        let Some(cb) = self.reconnect_fn() else {
            self.refresh();
            return true;
        };

        let mut cur = untrack(|| self.remote_info.get());
        cur.url = target.clone();
        cur.status = ConnectionStatus::Connecting;
        cur.last_rtt_us = None;
        self.remote_info.set(cur);

        match cb(&target) {
            Ok(info) => {
                self.reset_target_state();
                self.set_remote_info(info);
                self.status_error.set(None);
                self.status_note.set(Some(format!("Connected to {target}")));
                self.refresh();
                true
            }
            Err(err) => {
                self.remote_info.set(RemoteConnectionInfo {
                    url: target,
                    status: ConnectionStatus::Disconnected(err.clone()),
                    last_rtt_us: None,
                    target_label: "ws".to_owned(),
                });
                self.status_error.set(Some(err));
                false
            }
        }
    }
}
