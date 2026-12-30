//! [`NvApp`] trait implementation for [`StudioWorkspaceModule`].

use std::sync::Arc;

use nativeview_abi::{
    FrameId, HostServiceId, LayoutEvent, NvDirectHostEnv, NvGestureDisposition, NvHostCallbacks,
    NvIntrinsicSize, NvPropsRef, NvSizeConstraints, ScrollEvent, SurfaceId, TimestampUs,
    ValidatedEvents, ROOT_NODE_ID,
};
use nativeview_engine::{HotPatchMsg, NvApp, RuntimeApp};

use crate::direct_host;
use crate::props::{apply_prop_updates, PropUpdates};
use crate::sdk::StudioHostServices;
use crate::state::ActiveView;

use super::StudioWorkspaceModule;

impl NvApp for StudioWorkspaceModule {
    /// Pure-spec entry point: starts with deterministic Studio defaults; real OS theme and locale
    /// sync immediately when the host binds `NV_IFACE_DIRECT_HOST = 6` before Frame 1.
    fn create(surface_id: SurfaceId) -> Self {
        Self::with_services(surface_id, Arc::new(StudioHostServices::new()))
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.mounted = true;
        self.app.render_nv02_slice(frame_id)
    }

    fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        self.app.poll_work(waker)
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        RuntimeApp::tick(&mut self.app, now_ms)
    }

    fn tick_demand(&self, now_ms: u64) -> nativeview_engine::TickDemand {
        RuntimeApp::tick_demand(&self.app, now_ms)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled_host_event = false;
        for ev in events.iter() {
            if ev.layout_event() == Some(LayoutEvent::Layout)
                && ev.node() == ROOT_NODE_ID
                && ev.width() > 0.0
            {
                handled_host_event |= self.update_state(|state| {
                    let prev_stream_h = state.current.stream.viewport_height;
                    let mask = state.update_viewport_with_mask(ev.width(), ev.height());
                    mask.any_breakpoint_changed()
                        || (state.current.active_view == ActiveView::Stream100k
                            && state.current.stream.viewport_height != prev_stream_h)
                });
            } else if ev.scroll_event() == Some(ScrollEvent::Scroll) {
                handled_host_event |= self.update_state(|state| {
                    let streaming = state.current.active_view == ActiveView::Stream100k;
                    if streaming {
                        let y = ev.y();
                        state.set_stream_scroll_offset(if y.is_finite() && y >= 0.0 {
                            y as u32
                        } else {
                            0
                        });
                    }
                    streaming
                });
            }
        }
        let handled_ui = RuntimeApp::dispatch_events(&mut self.app, events);
        if handled_host_event || handled_ui {
            self.sync_native_menu_state();
            self.persist_if_dirty();
        }
        handled_host_event || handled_ui
    }

    fn take_close_request(&mut self) -> bool {
        RuntimeApp::take_close_request(&mut self.app)
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        RuntimeApp::take_key_outcome(&mut self.app)
    }

    fn take_default_prevented(&mut self) -> bool {
        RuntimeApp::take_default_prevented(&mut self.app)
    }

    fn measure(&mut self, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        let clamp_axis = |min_in: f32, max_in: f32, lo: f32, hi: f32, default: f32| {
            let min_v = min_in.clamp(lo, hi);
            let max_v = if max_in.is_finite() && max_in > 0.0 {
                max_in.min(hi)
            } else {
                default
            };
            if max_v < min_v { max_v } else { max_v.clamp(min_v, hi) }
        };
        NvIntrinsicSize {
            width: clamp_axis(constraints.min_w, constraints.max_w, 320.0, 1280.0, 960.0),
            height: clamp_axis(constraints.min_h, constraints.max_h, 240.0, 840.0, 640.0),
        }
    }

    fn hit_test(&mut self, _x: f32, _y: f32, _pointer_phase: u8) -> NvGestureDisposition {
        NvGestureDisposition::Claim
    }

    fn set_color_scheme(&mut self, scheme: nativeview_abi::ColorScheme) -> bool {
        self.app.set_color_scheme(scheme)
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        let opt_i64 = |k: &str| {
            props
                .get(k)
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        };
        let upd = PropUpdates {
            studio_open: props.get("studioOpen").and_then(|v| v.as_bool()),
            accent: props.get("accent").and_then(|v| v.as_str()),
            layout_engine: props.get("layoutEngine").and_then(|v| v.as_str()),
            view: props.get("view").and_then(|v| v.as_str()),
            route: props.get("route").and_then(|v| v.as_str()),
            viewport_width: props.get("viewportWidth").and_then(|v| v.as_number()),
            viewport_height: props.get("viewportHeight").and_then(|v| v.as_number()),
            stream_scroll_y: opt_i64("streamScrollY").filter(|&n| n >= 0).map(|n| n as u64),
            sync_transport: props.get("syncTransport").and_then(|v| v.as_str()),
            sync_peers: opt_i64("syncPeers").and_then(|n| u16::try_from(n).ok()),
            sync_kbps: props.get("syncKbps").and_then(|v| v.as_number()),
            sync_compression: props.get("syncCompression").and_then(|v| v.as_number()),
            sync_rtt_ms: props.get("syncRttMs").and_then(|v| v.as_number()),
        };
        let changed = self.update_state(|state| apply_prop_updates(state, upd));
        if changed {
            self.sync_native_menu_state();
            self.persist_if_dirty();
        }
        changed
    }

    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        let current_engine = self
            .store
            .lock()
            .map(|g| g.current.studio.layout_engine)
            .unwrap_or(self.last_reported_layout_engine);
        self.last_emitted_events.clear();
        if current_engine != self.last_reported_layout_engine {
            self.last_reported_layout_engine = current_engine;
            self.last_emitted_events.push_custom(
                self.surface_id,
                ROOT_NODE_ID,
                TimestampUs::ZERO,
                "layout_engine_changed",
                current_engine.as_str().as_bytes(),
            );
        }
        self.last_emitted_events.as_validated()
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        RuntimeApp::apply_hot_patch(&mut self.app, patch).unwrap_or(false)
    }

    fn inspect(&self, query: &[u8]) -> Vec<u8> {
        self.app.inspect(query)
    }

    fn snapshot_state(&mut self) -> &[u8] {
        self.last_state_buf = self.store.lock().map(|g| g.to_bytes()).unwrap_or_default();
        &self.last_state_buf
    }

    fn restore_state(&mut self, state: &[u8]) {
        let _ = self.try_restore_state(state);
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        let _ = self.bind_host_sync(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        if !batch.is_empty() {
            let (insets_changed, has_other) = self.app.dispatch_window_events(batch);
            if !has_other {
                return insets_changed;
            }
            let Ok(report) = self.host_services.ingest_host_batch(batch) else {
                return insets_changed;
            };
            let env_applied = self.apply_env_report(report);
            return insets_changed || env_applied;
        }
        let report = self.host_services.drain_system_env_events();
        self.apply_env_report(report)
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
        let before = self.state_stamp();
        let completed = RuntimeApp::dispatch_direct_completion(
            &mut self.app,
            local_req_id,
            status,
            payload,
        );
        let mutated = self.state_stamp() != before;
        if mutated {
            self.sync_native_menu_state();
            self.persist_if_dirty();
        }
        completed || mutated
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let before = self.state_stamp();
        let surface_handled = RuntimeApp::dispatch_direct_event(
            &mut self.app,
            service_id,
            event_id,
            flags,
            payload,
        );
        let host_changed = if service_id == nativeview_system_env::NV_MOD_SYSTEM_ENV_SERVICE_ID {
            direct_host::decode_environment(event_id, payload)
                .is_some_and(|report| self.apply_env_report(report))
        } else if !self.mounted {
            let mut guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
            direct_host::apply_direct_event_to_state(
                &mut guard, Some(self.app.direct_host()), Some(self.host_services.slots()),
                service_id, event_id, payload,
            ).mutated
        } else {
            false
        };
        let mutated = host_changed || self.state_stamp() != before;
        if mutated {
            self.sync_native_menu_state();
            self.persist_if_dirty();
        }
        if direct_host::is_studio_builtin_direct_event(service_id, event_id) {
            mutated
        } else {
            surface_handled || mutated
        }
    }
}
