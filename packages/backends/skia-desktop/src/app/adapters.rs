//! [`DesktopApp`] adapters for apps that are not a loaded `cdylib`: a paired remote session
//! ([`PairReplicaClient`]) and any in-process [`RuntimeApp`] ([`RuntimeAppDesktopBridge`]).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId, ValidatedEvents};
use nativeview_engine::{AppFrame, HotPatchMsg, RuntimeApp, WakeBridge};
use nv_runtime::PairReplicaClient;
use nativeview_store::wire::WireEncoder;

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
