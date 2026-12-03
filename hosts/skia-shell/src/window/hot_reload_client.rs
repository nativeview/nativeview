//! Background WebSocket client subscribing to `nve dev` (`HotPatchMsg` JSON frames) and waking
//! the `winit` event loop whenever a hot-reload patch arrives.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, Receiver};
use nve_engine::HotPatchMsg;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::Message;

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

/// Background WebSocket client subscribing to `nve dev` (`HotPatchMsg` JSON frames) and waking
/// the UI event loop whenever a patch arrives.
pub struct HotReloadClient {
    rx: Receiver<HotPatchMsg>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl HotReloadClient {
    pub fn spawn<F>(ws_url: String, on_wake: F) -> Self
    where
        F: Fn() + Send + 'static,
    {
        let (tx, rx) = unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);

        let worker = thread::Builder::new()
            .name("nve-hot-reload-ws".to_string())
            .spawn(move || {
                let mut backoff = Duration::from_millis(150);
                let max_backoff = Duration::from_secs(2);

                while !stop_flag.load(Ordering::Relaxed) {
                    match tungstenite::connect(ws_url.as_str()) {
                        Ok((mut ws, _response)) => {
                            backoff = Duration::from_millis(150);
                            if let MaybeTlsStream::Plain(stream) = ws.get_ref() {
                                let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                            }
                            while !stop_flag.load(Ordering::Relaxed) {
                                match ws.read() {
                                    Ok(Message::Binary(bytes)) => {
                                        if let Ok(msg) = HotPatchMsg::from_bytes(&bytes) {
                                            if tx.send(msg).is_err() {
                                                return;
                                            }
                                            on_wake();
                                        }
                                    }
                                    Ok(Message::Ping(payload)) => {
                                        let _ = ws.send(Message::Pong(payload));
                                    }
                                    Ok(Message::Close(_)) => break,
                                    Ok(_) => {}
                                    Err(tungstenite::Error::Io(ref err))
                                        if err.kind() == ErrorKind::WouldBlock
                                            || err.kind() == ErrorKind::TimedOut =>
                                    {
                                        continue;
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                        Err(_) => {
                            let deadline = Instant::now() + backoff;
                            while Instant::now() < deadline && !stop_flag.load(Ordering::Relaxed) {
                                thread::sleep(Duration::from_millis(50));
                            }
                            backoff = (backoff * 2).min(max_backoff);
                        }
                    }
                }
            })
            .ok();

        Self { rx, stop, worker }
    }

    pub fn try_drain(&self) -> Vec<HotPatchMsg> {
        let mut out = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            out.push(msg);
        }
        out
    }

    #[cfg(test)]
    pub fn receiver(&self) -> &Receiver<HotPatchMsg> {
        &self.rx
    }
}

impl Drop for HotReloadClient {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl<A: super::DesktopApp> super::session::DesktopSession<A> {
    /// Processes a 2-tier hot-reload message from `nve dev` and returns `true` when the frame
    /// buffer was updated and should be presented.
    pub fn handle_hot_patch(&mut self, msg: HotPatchMsg) -> Result<bool, super::DesktopHostError> {
        match &msg {
            HotPatchMsg::TemplatePatch { generation, .. } => {
                let bytes = msg
                    .to_bytes()
                    .map_err(|e| super::DesktopHostError::Reload(e.to_string()))?;
                let changed = self.app.apply_hot_patch(&bytes);
                self.status_banner = Some(format!("Tier-1 patch gen #{generation}"));
                if changed {
                    self.render_and_rasterize()?;
                } else {
                    self.rasterize_current();
                }
                Ok(true)
            }
            HotPatchMsg::DylibReload {
                generation,
                dylib_path,
                build_ms,
            } => {
                let t0 = Instant::now();
                let resolved = resolve_dylib_path(dylib_path);
                let layout = match self.layout_choice.build_layout_engine() {
                    Ok(layout) => layout,
                    Err(err) => {
                        self.status_banner =
                            Some(format!("Reload gen #{generation} failed: {err}"));
                        self.rasterize_current();
                        return Err(err);
                    }
                };
                let prev_inspector = self.inspector_flags();
                match self.app.reload(&resolved, self.surface_id) {
                    Ok(new_gen) => {
                        self.replica = super::session::new_shell_skia_replica_with_layout(
                            self.surface_id,
                            self.viewport,
                            layout,
                        );
                        self.rebind_camera_preview_hub();
                        if prev_inspector.is_enabled() {
                            self.inspector
                                .set_flags(self.replica.backend_mut(), prev_inspector);
                        }
                        self.drag = super::drag::DragSession::default();
                        self.store_generation = self.store_generation.wrapping_add(1).max(1);
                        self.a11y_synced_wire_frame = 0;
                        self.a11y_dirty_nodes.clear();
                        self.a11y_needs_full_sync = false;
                        self.last_frame_bytes.clear();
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
        }
    }

    /// Transactionally reloads this session onto a pre-loaded shared [`nve_engine::NveAppModule`]
    /// so multi-surface apps share one `dlopen` handle across reload generations.
    pub fn handle_shared_module_reload(
        &mut self,
        new_module: &nve_engine::NveAppModule,
        generation: u64,
        build_ms: u64,
        rasterize: bool,
    ) -> Result<bool, super::DesktopHostError> {
        let t0 = Instant::now();
        let layout = self.layout_choice.build_layout_engine()?;
        let prev_inspector = self.inspector_flags();
        let new_gen = self.app.reload_from_module(new_module)?;
        self.replica =
            super::session::new_shell_skia_replica_with_layout(self.surface_id, self.viewport, layout);
        self.rebind_camera_preview_hub();
        if prev_inspector.is_enabled() {
            self.inspector
                .set_flags(self.replica.backend_mut(), prev_inspector);
        }
        self.drag = super::drag::DragSession::default();
        self.store_generation = self.store_generation.wrapping_add(1).max(1);
        self.a11y_synced_wire_frame = 0;
        self.a11y_dirty_nodes.clear();
        self.a11y_needs_full_sync = false;
        self.last_frame_bytes.clear();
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
}

pub(crate) fn resolve_reload_dylib_path(dylib_path: &str) -> PathBuf {
    resolve_dylib_path(dylib_path)
}
