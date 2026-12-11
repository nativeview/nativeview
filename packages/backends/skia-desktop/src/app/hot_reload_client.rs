//! Background full-duplex WebSocket client subscribing to `nv dev` (`HotPatchMsg` binary v2
//! frames), waking the `winit` event loop on incoming patches, and sending `ClientHello` /
//! `ReloadAck` frames back with `<1 ms` latency via [`nativeview_wire::BinaryWsClient`].

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::Receiver;
use nativeview_engine::HotPatchMsg;
use nativeview_wire::BinaryWsClient;

pub(crate) fn resolve_dylib_path(raw_path: &str) -> PathBuf {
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
            move || HotPatchMsg::ClientHello { client_kind: client_kind.clone(), bundle_hash: String::new(), reloaded_generation: 0 }.to_bytes().into_iter().collect()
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

impl<A: crate::DesktopApp> crate::session::DesktopSession<A> {
    /// Processes a 2-tier hot-reload message from `nv dev` and returns `true` when the app
    /// state / frame changed (for `TemplatePatch`: whether any template actually matched).
    pub fn handle_hot_patch(&mut self, msg: HotPatchMsg) -> Result<bool, crate::DesktopHostError> {
        self.handle_hot_patch_ref(&msg, None)
    }

    pub(crate) fn handle_hot_patch_ref(
        &mut self,
        msg: &HotPatchMsg,
        encoded: Option<&[u8]>,
    ) -> Result<bool, crate::DesktopHostError> {
        match msg {
            HotPatchMsg::TemplatePatch { generation, .. } => {
                let owned;
                let bytes = match encoded {
                    Some(b) => b,
                    None => {
                        owned = msg
                            .to_bytes()
                            .map_err(|e| crate::DesktopHostError::Reload(e.to_string()))?;
                        &owned
                    }
                };
                let changed = self.app.apply_hot_patch(bytes);
                self.status_banner = Some(format!("Tier-1 patch gen #{generation}"));
                if changed {
                    self.render_and_rasterize()?;
                } else {
                    self.rasterize_current();
                }
                Ok(changed)
            }
            HotPatchMsg::DylibReload {
                generation,
                dylib_path,
                build_ms,
            } => {
                let t0 = Instant::now();
                let resolved = resolve_dylib_path(dylib_path);
                let layout = match self
                    .layout_choice
                    .build_layout_engine_with(self.host_bridge.as_deref())
                {
                    Ok(layout) => layout,
                    Err(err) => {
                        self.status_banner =
                            Some(format!("Reload gen #{generation} failed: {err}"));
                        self.rasterize_current();
                        return Err(err);
                    }
                };
                match self.app.reload(&resolved, self.surface_id) {
                    Ok(new_gen) => {
                        self.reset_replica_after_reload(layout);
                        let swap_ms = t0.elapsed().as_millis();
                        self.status_banner = Some(format!(
                            "Hot reload gen #{new_gen} (build {build_ms}ms, swap {swap_ms}ms)"
                        ));
                        self.render_and_rasterize()?;
                        Ok(true)
                    }
                    Err(err) => {
                        self.status_banner =
                            Some(format!("Reload gen #{generation} failed: {err}"));
                        self.rasterize_current();
                        Err(err)
                    }
                }
            }
            HotPatchMsg::DevStatus {
                message,
                latency_ms,
            } => {
                self.status_banner = Some(if *latency_ms > 0 {
                    format!("{message} ({latency_ms}ms)")
                } else {
                    message.clone()
                });
                self.rasterize_current();
                Ok(true)
            }
            HotPatchMsg::ReloadAck { .. } | HotPatchMsg::ClientHello { .. } => Ok(false),
        }
    }

    /// Transactionally reloads this session onto a pre-loaded shared [`nativeview_engine::NvAppModule`]
    /// so multi-surface apps share one `dlopen` handle across reload generations.
    pub fn handle_shared_module_reload(
        &mut self,
        new_module: &nativeview_engine::NvAppModule,
        generation: u64,
        build_ms: u64,
        rasterize: bool,
    ) -> Result<bool, crate::DesktopHostError> {
        let t0 = Instant::now();
        let layout = self
            .layout_choice
            .build_layout_engine_with(self.host_bridge.as_deref())?;
        let new_gen = self.app.reload_from_module(new_module)?;
        self.reset_replica_after_reload(layout);
        let swap_ms = t0.elapsed().as_millis();
        self.status_banner = Some(format!(
            "Hot reload gen #{new_gen} (build {build_ms}ms, swap {swap_ms}ms, srv #{generation})"
        ));
        if rasterize {
            self.render_and_rasterize()?;
        } else {
            self.ingest_frame()?;
        }
        Ok(true)
    }

    fn reset_replica_after_reload(&mut self, layout: nativeview_layout::DynLayoutEngine) {
        let prev_overlay_bits = self.debug_overlay_flags_bits();
        self.replica = crate::session::new_shell_skia_replica_with_bridge(
            self.surface_id,
            self.viewport,
            layout,
            self.host_bridge.as_deref(),
        );
        if prev_overlay_bits != 0 {
            self.debug_overlay
                .set_flags_bits_no_store(self.replica.backend_mut(), prev_overlay_bits);
        }
        self.drag = crate::drag::DragSession::default();
        self.store_generation = self.store_generation.wrapping_add(1).max(1);
        self.a11y_synced_wire_frame = 0;
        self.a11y_dirty_nodes.clear();
        self.a11y_needs_full_sync = false;
        self.last_frame_bytes.clear();
    }
}

