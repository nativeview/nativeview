//! Background full-duplex WebSocket client subscribing to `nv dev` (`HotPatchMsg` binary v2
//! frames) with configurable `client_kind` (`"skia"`, `"tui"`, etc.) via
//! [`nativeview_wire::BinaryWsClient`].

use std::path::PathBuf;
use std::sync::Arc;

use crossbeam_channel::Receiver;
use nativeview_engine::HotPatchMsg;
use nativeview_wire::BinaryWsClient;

/// Resolves a relative or absolute hot-reload `cdylib` path against the current working directory.
pub fn resolve_dylib_path(raw_path: &str) -> PathBuf {
    let p = PathBuf::from(raw_path);
    if p.is_absolute() || p.exists() {
        return p;
    }
    if let Ok(cwd) = std::env::current_dir() {
        let candidate = cwd.join(&p);
        if candidate.exists() {
            return candidate;
        }
    }
    p
}

/// Full-duplex background WebSocket client for `nv dev` binary `HotPatchMsg` frames.
pub struct HotReloadClient {
    inner: BinaryWsClient<HotPatchMsg>,
}

impl HotReloadClient {
    /// Spawns a background WebSocket client connecting to `ws_url` with `client_kind` (e.g.
    /// `"skia"`, `"tui"`), invoking `on_wake` on incoming patches.
    pub fn spawn<F>(ws_url: String, client_kind: impl Into<String>, on_wake: F) -> Self
    where
        F: Fn() + Send + 'static,
    {
        let on_connect = Arc::new({
            let client_kind = client_kind.into();
            move || {
                HotPatchMsg::ClientHello {
                    client_kind: client_kind.clone(),
                    bundle_hash: String::new(),
                    reloaded_generation: 0,
                }
                .to_bytes()
                .into_iter()
                .collect()
            }
        });
        Self {
            inner: BinaryWsClient::spawn_decoded(
                ws_url,
                |raw| HotPatchMsg::from_bytes(raw).ok(),
                on_wake,
                Some(on_connect),
            ),
        }
    }

    /// Drains all buffered incoming [`HotPatchMsg`] frames without blocking.
    #[inline]
    pub fn try_drain(&self) -> Vec<HotPatchMsg> {
        self.inner.try_drain()
    }

    /// Non-blocking send of a `HotPatchMsg::ReloadAck` frame back to `nv dev`.
    #[inline]
    pub fn send_ack(&self, msg: &HotPatchMsg) -> bool {
        msg.to_bytes().is_ok_and(|b| self.inner.send_binary(b))
    }

    /// Returns the underlying `crossbeam_channel::Receiver` of decoded hot-patch messages.
    pub fn receiver(&self) -> &Receiver<HotPatchMsg> {
        self.inner.receiver()
    }
}
