//! [`Drop`] and [`nativeview_engine::RuntimeApp`] implementations for [`ReactiveRuntimeApp`].

use std::sync::Arc;

use nativeview_abi::{
    FrameId, HostServiceId, NvBufferSlice, NvDirectHostEnv, NvHostCallbacks, NvPropsRef,
    ValidatedEvents, METHOD_WINDOW_REQUEST_FRAME, SERVICE_WINDOW,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::{AppFrame, CapabilityUnsupported, HotPatchMsg, RuntimeApp, WakeBridge};
use nativeview_interop::traits::reactive::dispatch_window_events;
use nativeview_reactive::{in_scope, ScopeId};
use nativeview_store::NodeStore;

use super::ReactiveRuntimeApp;

/// Provenance-preserving wrapper for an opaque C host context pointer passed to
/// `NvHostCallbacks::invoke(SERVICE_WINDOW, METHOD_WINDOW_REQUEST_FRAME)`.
#[derive(Clone, Copy)]
struct SendOpaquePtr(*mut core::ffi::c_void);

// SAFETY: The embedding host guarantees `host_ctx` is valid for thread-safe
// `METHOD_WINDOW_REQUEST_FRAME` calls until `bind_host(None)` or `Drop`, both of which
// synchronize with any in-flight callback via `WakeBridge::clear_sink()`.
unsafe impl Send for SendOpaquePtr {}
// SAFETY: Same host lifecycle and `WakeBridge::clear_sink()` synchronization guarantee as `Send`.
unsafe impl Sync for SendOpaquePtr {}

impl Drop for ReactiveRuntimeApp {
    fn drop(&mut self) {
        self.surface.clear_wake_sink();
        if !self.has_external_wake_bridge {
            self.wake.bridge().clear_sink();
        }
        let direct_host = self.direct_host.clone();
        let direct_events = self.direct_events.clone();
        self.surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                direct_host.unbind_for_drop();
                direct_events.clear_all();
            });
        });
    }
}

impl RuntimeApp for ReactiveRuntimeApp {
    fn render_frame(&mut self, frame_id: FrameId) -> AppFrame<'_> {
        self.clear_internal_wake_pending();
        let first_mount = !self.surface.is_mounted();
        let _ = self.surface.reconcile_frame(frame_id);
        if !first_mount && self.surface.last_changes().is_empty() {
            return AppFrame::Clean;
        }
        AppFrame::Direct {
            changes: self.surface.last_changes(),
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.dispatch_events_with_commands(events, |_, _, _| false)
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.surface.tick(now_ms)
    }

    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        self.surface.tick_demand(now_ms)
    }

    fn take_close_request(&mut self) -> bool {
        self.surface.take_close_request()
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        self.surface.take_key_outcome()
    }

    fn take_default_prevented(&mut self) -> bool {
        self.surface.take_default_prevented()
    }

    fn set_gesture_settings(&mut self, settings: nativeview_abi::NvGestureSettings) {
        self.surface.set_gesture_settings(settings);
    }

    fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
    ) {
        self.surface.drain_pointer_capture_requests(sink);
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(self.surface.store())
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(self.surface.store_mut())
    }

    fn poll_async_work(&mut self) -> bool {
        self.clear_internal_wake_pending();
        self.surface.poll_work(self.wake.waker())
    }

    fn set_host_text_measurer(&mut self, measurer: Option<nativeview_engine::HostTextMeasurer>) {
        self.surface.set_host_text_measurer(measurer);
    }

    fn install_wake_bridge(&mut self, wake: Arc<WakeBridge>) -> bool {
        if !self.has_external_wake_bridge {
            self.wake.bridge().clear_sink();
        }
        self.has_external_wake_bridge = true;
        let bridge_for_shared = Arc::clone(&wake);
        self.surface.set_wake_sink(Arc::new(move || {
            bridge_for_shared.trigger();
        }));
        let had_pending = self.wake.install(wake);
        // Re-arm the surface's host waker onto the newly installed WakeBridge so already-parked
        // tasks wake the new bridge instead of the silenced old waker.
        let surface_woken = self
            .surface
            .runtime()
            .surface_waker()
            .arm_waker(self.wake.waker());
        had_pending
            || surface_woken
            || self.surface.shared_bridge().has_dirty()
            || self.surface.runtime().has_dirty_work()
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> Result<bool, CapabilityUnsupported> {
        match patch {
            #[cfg(feature = "origins")]
            HotPatchMsg::SourceEdits { edits, .. } => Ok(self.surface.set_source_edits(edits).is_ok()),
            // An app that does not know its places is built again.
            _ => Err(CapabilityUnsupported),
        }
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> Result<bool, CapabilityUnsupported> {
        let host_props = &self.host_props;
        let changed = self
            .surface
            .run_in_runtime(|| host_props.replace_from_props(props));
        Ok(changed)
    }

    fn drain_emitted_events(&mut self) -> Result<ValidatedEvents<'_>, CapabilityUnsupported> {
        self.event_emitter.drain_into(&mut self.emitted_drain);
        Ok(self.emitted_drain.as_validated())
    }

    fn supports_state(&self) -> bool {
        true
    }

    fn snapshot_state(&mut self) -> Result<&[u8], CapabilityUnsupported> {
        Ok(self.snapshot_all_state())
    }

    fn restore_state(&mut self, state: &[u8]) -> Result<(), CapabilityUnsupported> {
        let _ = self.restore_state_checked(state);
        Ok(())
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        if self.has_external_wake_bridge {
            return;
        }
        match callbacks.and_then(|cb| cb.invoke.map(|invoke| (cb.host_ctx, invoke))) {
            Some((host_ctx, invoke)) => {
                let host_ctx = SendOpaquePtr(host_ctx);
                self.wake.bridge().set_sink(Arc::new(move || {
                    let host_ctx = host_ctx;
                    let mut out_len = 0usize;
                    // SAFETY: `bind_host(None)` and `Drop` call `clear_sink()`, which acquires
                    // the `WakeBridge` write lock and blocks until any in-flight call returns.
                    unsafe {
                        let _ = invoke(
                            host_ctx.0,
                            SERVICE_WINDOW,
                            METHOD_WINDOW_REQUEST_FRAME,
                            0,
                            NvBufferSlice::EMPTY,
                            core::ptr::null_mut(),
                            0,
                            &mut out_len,
                        );
                    }
                }));
            }
            None => {
                self.wake.bridge().clear_sink();
            }
        }
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        if batch.is_empty() {
            return false;
        }
        let traits = &self.traits;
        self.surface.run_in_runtime(|| {
            dispatch_window_events(batch, traits).is_some_and(|d| d.any_trait_changed)
        })
    }

    fn notify_memory_pressure(&mut self, level: nativeview_abi::MemoryPressureLevel) {
        self.surface.notify_memory_pressure(level);
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        let _ = self.bind_direct_host_sync(env);
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        let direct_host = self.direct_host.clone();
        self.surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                direct_host.complete_in_root_scope(local_req_id, status, payload)
            })
        })
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let direct_events = self.direct_events.clone();
        self.surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                direct_events.dispatch(service_id, event_id, flags, payload)
            })
        })
    }

    fn set_color_scheme(&mut self, scheme: nativeview_abi::ColorScheme) -> bool {
        ReactiveRuntimeApp::set_color_scheme(self, scheme)
    }

    #[cfg(feature = "devtools")]
    fn origins_of(&self, nodes: &[nativeview_abi::NodeId], fields: bool) -> Vec<nativeview_engine::devtools::NodeOrigin> {
        self.surface.origins_of(nodes, fields)
    }

    #[cfg(feature = "devtools")]
    fn reactivity_graph(&self) -> nativeview_engine::devtools::ReactiveGraphWire {
        self.surface.reactivity_graph_wire()
    }

    #[cfg(feature = "devtools")]
    fn component_page(
        &self,
        req: &nativeview_engine::devtools::ComponentPageRequest,
    ) -> Result<nativeview_engine::devtools::ComponentPageStatus, String> {
        self.surface.component_page(req)
    }
}
