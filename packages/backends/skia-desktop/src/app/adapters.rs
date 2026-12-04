//! [`DesktopApp`] adapters for apps that are not a loaded `cdylib`: a paired remote session
//! ([`PairReplicaClient`]) and any in-process [`RuntimeApp`] ([`RuntimeAppDesktopBridge`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId, ValidatedEvents};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{AppFrame, HotPatchMsg, RuntimeApp, WakeBridge};
use nativeview_view::{ReactiveSurface, View};
use nv_runtime::PairReplicaClient;
use nativeview_store::wire::WireEncoder;

use crate::host_bridge::{DesktopHostBridge, MinimalDesktopHostBridge};
use crate::{session, DesktopApp, DesktopHostError, DesktopPreviewOptions, DesktopWindowHost};

impl DesktopApp for PairReplicaClient {
    fn generation(&self) -> u64 {
        self.frames_received().max(1)
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        &[]
    }

    fn uses_queued_wire_frames(&self) -> bool {
        true
    }

    fn take_queued_wire_frame(&mut self) -> Option<(bool, Vec<u8>)> {
        PairReplicaClient::take_queued_wire_frame(self)
    }

    fn on_queued_wire_frame_applied(&mut self, is_keyframe: bool) {
        PairReplicaClient::on_queued_wire_frame_applied(self, is_keyframe);
    }

    fn on_queued_wire_frame_error(&mut self) {
        PairReplicaClient::on_queued_wire_frame_error(self);
    }

    fn ack_presented_frame(&mut self) {
        PairReplicaClient::ack_presented_frame(self);
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.send_events(events)
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(
        &mut self,
        _new_dylib_path: &Path,
        _surface_id: SurfaceId,
    ) -> Result<u64, DesktopHostError> {
        Err(DesktopHostError::Reload(
            "paired remote session does not support local dylib reload".into(),
        ))
    }

    fn install_wake_callback(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.set_wake_callback(Some(wake));
    }

    fn has_pending_remote_frame(&self) -> bool {
        self.has_pending_frame()
    }

    fn remote_status_banner(&self) -> Option<String> {
        Some(PairReplicaClient::remote_status_banner(self))
    }
}

/// Generic [`DesktopApp`] adapter hosting any [`nativeview_engine::RuntimeApp`] (such as
/// `nativeview_dioxus::DioxusRuntimeApp`) inside [`DesktopSession`] / [`DesktopWindowHost`].
#[cfg_attr(not(test), allow(dead_code))]
pub struct RuntimeAppDesktopBridge<A: RuntimeApp> {
    // Declared first so `app` drops before `wake` clears.
    app: A,
    wake: Arc<WakeBridge>,
    encoder: WireEncoder,
    changes_scratch: nativeview_store::ChangeSet,
    wire_buf: Vec<u8>,
    generation: u64,
}

#[cfg_attr(not(test), allow(dead_code))]
impl<A: RuntimeApp> RuntimeAppDesktopBridge<A> {
    pub fn new(mut app: A) -> Self {
        let wake = Arc::new(WakeBridge::new());
        if app.install_wake_bridge(Arc::clone(&wake)) {
            wake.trigger();
        }
        Self {
            app,
            wake,
            encoder: WireEncoder::default(),
            changes_scratch: nativeview_store::ChangeSet::default(),
            wire_buf: Vec::new(),
            generation: 1,
        }
    }

    pub fn app(&self) -> &A {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }
}

impl<A: RuntimeApp> Drop for RuntimeAppDesktopBridge<A> {
    fn drop(&mut self) {
        self.app.bind_host(None);
        self.wake.clear_sink();
    }
}

impl<A: RuntimeApp> DesktopApp for RuntimeAppDesktopBridge<A> {
    fn generation(&self) -> u64 {
        self.generation
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.wire_buf.clear();
        let direct_ready = match self.app.render_frame(frame_id) {
            AppFrame::Clean => return &[],
            AppFrame::Wire(bytes) => {
                self.wire_buf.extend_from_slice(bytes);
                false
            }
            AppFrame::Direct { changes } => {
                self.changes_scratch.copy_from(changes);
                true
            }
        };
        if direct_ready && let Some(store) = self.app.direct_store() {
            self.encoder
                .encode(store, &self.changes_scratch, &mut self.wire_buf);
        }
        &self.wire_buf
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        if events.is_empty() {
            return false;
        }
        self.app.dispatch_events(events)
    }

    fn take_close_request(&mut self) -> bool {
        self.app.take_close_request()
    }

    fn take_unconsumed_key(&mut self) -> bool {
        self.app.take_unconsumed_key()
    }

    fn apply_hot_patch(&mut self, patch: &[u8]) -> bool {
        let Ok(msg) = HotPatchMsg::from_bytes(patch) else {
            return false;
        };
        if self.app.apply_hot_patch(&msg) == Ok(true) {
            self.generation = self.generation.saturating_add(1);
            true
        } else {
            false
        }
    }

    fn reload(
        &mut self,
        _new_dylib_path: &Path,
        _surface_id: SurfaceId,
    ) -> Result<u64, DesktopHostError> {
        Err(DesktopHostError::Reload(
            "in-process RuntimeApp does not support dylib reload".into(),
        ))
    }

    fn install_wake_callback(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake.set_sink(wake);
    }

    fn poll_async_work(&mut self) -> bool {
        let _ = self.wake.take_pending();
        self.app.poll_async_work()
    }

    fn dispatch_host_batch(&mut self, batch: &[u8]) -> bool {
        self.app.dispatch_host_events(batch)
    }
}

impl<A: RuntimeApp> DesktopWindowHost<RuntimeAppDesktopBridge<A>> {
    /// Creates a [`DesktopWindowHost`] directly hosting any [`nativeview_engine::RuntimeApp`]
    /// (such as `nativeview_dioxus::DioxusRuntimeApp`) with zero `cdylib` boundary.
    pub fn new_runtime_app(
        app: A,
        options: DesktopPreviewOptions,
    ) -> Result<Self, DesktopHostError> {
        Self::new_runtime_app_with_bridge(
            app,
            options,
            crate::host_bridge::MinimalDesktopHostBridge::new(),
        )
    }

    pub fn new_runtime_app_with_bridge(
        app: A,
        options: DesktopPreviewOptions,
        host_services: Arc<dyn crate::host_bridge::DesktopHostBridge>,
    ) -> Result<Self, DesktopHostError> {
        let scale = if options.scale_factor.is_finite() && options.scale_factor > 0.0 {
            options.scale_factor
        } else {
            1.0
        };
        let initial_viewport = nativeview_engine::Viewport {
            width: options.width,
            height: options.height,
            scale_factor: scale,
        };
        let mut session = session::DesktopSession::new_with_bridge(
            RuntimeAppDesktopBridge::new(app),
            options.surface_id,
            initial_viewport,
            options.clear_color,
            options.show_hud,
            options.layout_engine,
            Some(Arc::clone(&host_services)),
        )?;
        let _ = session.notify_viewport_resize();
        if options.initial_debug_overlay_flags != 0 {
            session.set_debug_overlay_flags_bits(options.initial_debug_overlay_flags);
        }
        session.ingest_frame()?;
        Ok(Self::from_primary_session_with_bridge(
            options,
            session,
            host_services,
        ))
    }
}

/// Type alias for hosting a [`ReactiveRuntimeApp`] in-process inside [`DesktopSession`] /
/// [`DesktopWindowHost`] via [`RuntimeAppDesktopBridge`].
pub type ReactiveSkiaApp = RuntimeAppDesktopBridge<ReactiveRuntimeApp>;

impl ReactiveSkiaApp {
    /// Wraps an existing [`ReactiveSurface`] in a [`ReactiveSkiaApp`] adapter.
    pub fn from_reactive_surface(surface: ReactiveSurface) -> Self { Self::new(ReactiveRuntimeApp::new(surface)) }

    /// Builds a [`ReactiveSkiaApp`] adapter directly from a root [`View`] factory.
    pub fn from_reactive_view<V: View + 'static>(sid: SurfaceId, root: impl FnOnce() -> V + 'static) -> Self {
        Self::new(ReactiveRuntimeApp::from_view(sid, root))
    }
}

/// Runs an in-process reactive [`View`] in a live Skia desktop window using [`MinimalDesktopHostBridge`].
pub fn run_reactive_app<V: View + 'static>(options: DesktopPreviewOptions, root: impl FnOnce() -> V + 'static) -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(options, MinimalDesktopHostBridge::new(), root)
}

/// Runs an in-process reactive [`View`] in a live Skia desktop window using `host_bridge`.
pub fn run_reactive_app_with_bridge<V: View + 'static>(options: DesktopPreviewOptions, host_bridge: Arc<dyn DesktopHostBridge>, root: impl FnOnce() -> V + 'static) -> Result<(), DesktopHostError> {
    DesktopWindowHost::new_runtime_app_with_bridge(ReactiveRuntimeApp::from_view(options.surface_id, root), options, host_bridge)?.run()
}

/// Headlessly renders one frame of an in-process reactive [`View`] using `host_bridge` and writes PNG or `P6` PPM.
pub fn render_reactive_headless_screenshot_with_bridge<V: View + 'static>(options: DesktopPreviewOptions, screenshot_path: PathBuf, host_bridge: Arc<dyn DesktopHostBridge>, root: impl FnOnce() -> V + 'static) -> Result<(), DesktopHostError> {
    let mut host = DesktopWindowHost::new_runtime_app_with_bridge(ReactiveRuntimeApp::from_view(options.surface_id, root), options, host_bridge)?;
    host.session_mut().write_screenshot(&screenshot_path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::task::{Poll, Waker};

    use nativeview_abi::{ColorRgba, EventBatchBuf, SurfaceId, TimestampUs};
    use nativeview_engine::Viewport;
    use nativeview_reactive::{spawn, LocalSignal};
    use nativeview_tables::TestIdExt;
    use nativeview_view::{Node, Text};

    use super::*;
    use crate::DesktopSession;

    #[test]
    fn reactive_skia_app_renders_handles_events_and_wakes_from_background_thread() {
        #[derive(Clone, Default)]
        struct Gate {
            ready: Arc<AtomicBool>,
            waker: Arc<Mutex<Option<Waker>>>,
        }

        let gate = Gate::default();
        let gate_view = gate.clone();

        let mut app = ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, move || {
            let count = LocalSignal::new(0u32);
            let status = LocalSignal::new("PENDING".to_owned());
            let g = gate_view.clone();
            spawn(async move {
                core::future::poll_fn(|cx| {
                    if g.ready.load(Ordering::Acquire) {
                        Poll::Ready(())
                    } else {
                        *g.waker.lock().unwrap() = Some(cx.waker().clone());
                        if g.ready.load(Ordering::Acquire) {
                            Poll::Ready(())
                        } else {
                            Poll::Pending
                        }
                    }
                })
                .await;
                status.set("DONE".to_owned());
            });
            Node::new()
                .child(Text(move || format!("count={} status={}", count.get(), status.get())).test_id("lbl"))
                .child(
                    Node::new()
                        .test_id("btn")
                        .on_press(move |_| count.with_mut(|v| *v += 1))
                        .child(Text("+1")),
                )
        });

        let wake_hits = Arc::new(AtomicUsize::new(0));
        let hits_cb = Arc::clone(&wake_hits);
        app.install_wake_callback(Arc::new(move || {
            hits_cb.fetch_add(1, Ordering::SeqCst);
        }));

        let mut session = DesktopSession::new(
            app,
            SurfaceId::ROOT,
            Viewport {
                width: 320.0,
                height: 200.0,
                scale_factor: 1.0,
            },
            ColorRgba::BLACK,
            false,
        );
        session.render_and_rasterize().unwrap();
        while session.app_mut().poll_async_work() {
            session.render_and_rasterize().unwrap();
        }
        assert!(session.replica().store().live_nodes().count() > 1);

        // Press event increments reactive signal and emits updated NV02 frame.
        let btn = session.app().app().surface().store().get_by_test_id("btn").unwrap();
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_press(SurfaceId::ROOT, btn, TimestampUs::ZERO, 2.0, 2.0);
        assert!(session.app_mut().dispatch_events(batch.as_validated()));
        let bytes_before_press = session.last_frame_bytes().to_vec();
        session.render_and_rasterize().unwrap();
        assert_ne!(session.last_frame_bytes(), bytes_before_press.as_slice());

        // Background thread async wake triggers wake callback and updates frame.
        let before_wake = wake_hits.load(Ordering::SeqCst);
        let bg_gate = gate.clone();
        std::thread::spawn(move || {
            bg_gate.ready.store(true, Ordering::Release);
            if let Some(w) = bg_gate.waker.lock().unwrap().take() {
                w.wake();
            }
        })
        .join()
        .unwrap();

        assert!(wake_hits.load(Ordering::SeqCst) > before_wake);
        assert!(session.app_mut().poll_async_work());
        let bytes_before_wake = session.last_frame_bytes().to_vec();
        session.render_and_rasterize().unwrap();
        assert_ne!(session.last_frame_bytes(), bytes_before_wake.as_slice());
        assert!(!session.app_mut().poll_async_work());

        // Verify `DesktopWindowHost::new_runtime_app` constructs cleanly with `ReactiveRuntimeApp`.
        let host = DesktopWindowHost::new_runtime_app(
            ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || Node::new().child(Text("host-ok"))),
            DesktopPreviewOptions::default(),
        )
        .expect("DesktopWindowHost::new_runtime_app for ReactiveRuntimeApp");
        assert_eq!(host.window_count(), 0);
    }
}
