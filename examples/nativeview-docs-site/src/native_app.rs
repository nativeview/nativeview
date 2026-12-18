//! Native `NvApp` implementation and `export_nv_app!` C ABI export so the exact same
//! `native-view-engine` documentation site runs natively inside Desktop Skia, macOS, Windows,
//! iOS, Android, SwiftUI, and Flutter hosts.

use std::sync::Arc;

use nativeview_abi::{
    ColorScheme, FrameId, HostServiceId, NvDirectHostEnv, NvGestureDisposition, NvHostCallbacks,
    NvIntrinsicSize, NvPropsRef, NvSizeConstraints, SurfaceId, ValidatedEvents,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_docs::{DocsLanguage, DocsRoute, DocsViewport};
use nativeview_engine::{HotPatchMsg, NvApp, RuntimeApp, TickHookRegistrar};
use nativeview_system_env::spec::SystemEnvBackend as DirectSystemEnvOps;
use nativeview_system_env::{
    decode_system_env_theme_changed, DirectSystemEnvClient, ThemeSnapshot, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_view::ReactiveSurface;

use crate::host::DocsHost;
use crate::site::embedded_compiled_site;

/// Native host module exporting the embedded `nativeview-docs-site` application over `nv_get_interface`.
pub struct DocsSiteModule {
    surface_id: SurfaceId,
    route: String,
    viewport: DocsViewport,
    /// Pure-spec host state; theme and clipboard sync live via `NV_IFACE_DIRECT_HOST = 6`.
    host: DocsHost,
    app: ReactiveRuntimeApp,
    last_state_buf: Vec<u8>,
}

impl DocsSiteModule {
    /// A module on an explicit host (tests, embedders with their own appearance source).
    pub fn with_host(surface_id: SurfaceId, host: DocsHost) -> Self {
        let route = "/".to_string();
        let viewport = DocsViewport::desktop_default();
        let surface = host.mount(surface_id, embedded_compiled_site(), &route, "", viewport);
        let app = ReactiveRuntimeApp::new(surface);
        Self {
            surface_id,
            route,
            viewport,
            host,
            app,
            last_state_buf: Vec::new(),
        }
    }

    pub fn surface(&self) -> &ReactiveSurface {
        self.app.surface()
    }

    pub fn host(&self) -> &DocsHost {
        &self.host
    }

    fn rebuild_surface(&mut self) {
        let next = self.host.mount(
            self.surface_id,
            embedded_compiled_site(),
            &self.route,
            "",
            self.viewport,
        );
        let mut next_app = ReactiveRuntimeApp::new(next);
        next_app.inherit_host_state_from(&mut self.app);
        self.app = next_app;
    }
}

impl NvApp for DocsSiteModule {
    fn create(surface_id: SurfaceId) -> Self {
        Self::with_host(surface_id, DocsHost::native())
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.app.surface_mut().render_nv02_slice(frame_id)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.app.dispatch_events(events)
    }

    fn take_close_request(&mut self) -> bool {
        self.app.take_close_request()
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        self.app.take_key_outcome()
    }

    fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
    ) {
        self.app.drain_pointer_capture_requests(sink);
    }

    fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        self.app.poll_work(waker)
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.app.tick(now_ms)
    }

    fn tick_demand(&self, now_ms: u64) -> nativeview_engine::TickDemand {
        self.app.tick_demand(now_ms)
    }

    fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
        let _ =
            nativeview_motion::install_tick_hooks(hooks, nativeview_motion::MotionValues::global());
    }

    fn measure(&mut self, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        let w = if constraints.max_w.is_finite() && constraints.max_w > 0.0 {
            constraints.max_w.max(constraints.min_w)
        } else {
            self.viewport.width
        };
        let h = if constraints.max_h.is_finite() && constraints.max_h > 0.0 {
            constraints.max_h.max(constraints.min_h)
        } else {
            self.viewport.height
        };
        if (w - self.viewport.width).abs() > 1.0 || (h - self.viewport.height).abs() > 1.0 {
            let prev_mode = self.viewport.mode_label();
            self.viewport = DocsViewport::new(w, h);
            if self.viewport.mode_label() != prev_mode {
                self.rebuild_surface();
            }
        }
        NvIntrinsicSize {
            width: w,
            height: h,
        }
    }

    fn hit_test(&mut self, _x: f32, _y: f32, _pointer_phase: u8) -> NvGestureDisposition {
        NvGestureDisposition::Claim
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        let mut changed = false;
        if let Some(lang) = props
            .get("language")
            .and_then(|v| v.as_str())
            .and_then(DocsLanguage::parse)
            && self
                .host
                .state_handle()
                .write_with(|s| {
                    if s.language() != lang {
                        s.set_language(lang);
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false)
        {
            changed = true;
        }
        if let Some(route) = props.get("route").and_then(|v| v.as_str()) {
            let normalized = DocsRoute::new(route);
            let current = self
                .host
                .state_handle()
                .active_route()
                .unwrap_or_else(|| DocsRoute::new(&self.route));
            if normalized != current {
                self.route = normalized.as_str().to_owned();
                if !self.host.state_handle().navigate(normalized) {
                    self.rebuild_surface();
                }
                changed = true;
            }
        }
        changed
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        self.host.publish_theme(ThemeSnapshot {
            color_scheme: Some(scheme),
            ..ThemeSnapshot::default()
        });
        true
    }

    /// Binds the host's capability callbacks (`NV_IFACE_HOST = 5`), through which the workbench's
    /// **Layout inspector** switch calls `SERVICE_WINDOW` / `METHOD_WINDOW_SET_INSPECTOR`.
    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
        self.host.bind_host(callbacks);
        self.app.bind_host(callbacks);
    }

    /// Lean `NV_IFACE_HOST = 5` dispatch strictly for `SERVICE_WINDOW` keyboard/safe-area insets.
    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.app.dispatch_host_events(batch)
    }

    /// Binds the non-reloaded Direct-First host environment (`NV_IFACE_DIRECT_HOST = 6`),
    /// routes clipboard writes through the bound host, and syncs the host's current theme snapshot
    /// when available.
    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        self.app.bind_direct_host(env);
        #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
        self.host.bind_direct_host(env);
        if let Some(env) = env {
            let local_async = Arc::clone(self.app.direct_host().local_async());
            // SAFETY: `env` was provided by the live host in `NvDirectHostApi::bind_direct_host`
            // and remains valid for the duration of this synchronous call.
            let client = unsafe { DirectSystemEnvClient::from_env(env, local_async) };
            if let Some(client) = client
                && let Ok(raw) = client.get_theme()
            {
                let theme = ThemeSnapshot::from(raw);
                self.host.publish_theme(theme);
                let _ = self.app.set_text_scale(theme.font_scale());
            }
        }
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.app
            .dispatch_direct_completion(local_req_id, status, payload)
    }

    /// Direct-FFI appearance push events (`NV_MOD_SYSTEM_ENV_SERVICE_ID` / `EVENT_THEME_CHANGED`)
    /// re-theme the mounted docs in place through `nativeview-system-env`, with no rebuild.
    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let surface_handled =
            self.app
                .dispatch_direct_event(service_id, event_id, flags, payload);
        if service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID
            && event_id == EVENT_THEME_CHANGED
            && let Ok(ev) = decode_system_env_theme_changed(payload)
        {
            let theme = ThemeSnapshot::from(ev.snapshot);
            self.host.publish_theme(theme);
            let _ = self.app.set_text_scale(theme.font_scale());
            return true;
        }
        surface_handled
    }

    fn apply_hot_patch(&mut self, msg: &HotPatchMsg) -> bool {
        self.app.apply_hot_patch(msg).unwrap_or(false)
    }

    fn snapshot_state(&mut self) -> &[u8] {
        // Binary route snapshot: magic "NVDS" + UTF-8 route bytes.
        let current = self
            .host
            .state_handle()
            .active_route()
            .map_or_else(|| self.route.clone(), |r| r.as_str().to_owned());
        self.route = current;
        self.last_state_buf.clear();
        self.last_state_buf.extend_from_slice(b"NVDS");
        self.last_state_buf.extend_from_slice(self.route.as_bytes());
        &self.last_state_buf
    }

    fn restore_state(&mut self, state: &[u8]) {
        if let Some(rest) = state.strip_prefix(b"NVDS")
            && let Ok(route) = std::str::from_utf8(rest)
            && !route.is_empty()
        {
            let normalized = DocsRoute::new(route);
            let current = self
                .host
                .state_handle()
                .active_route()
                .unwrap_or_else(|| DocsRoute::new(&self.route));
            if normalized == current {
                return;
            }
            self.route = normalized.as_str().to_owned();
            if !self.host.state_handle().navigate(normalized) {
                self.rebuild_surface();
            }
        }
    }
}
