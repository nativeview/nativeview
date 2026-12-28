//! Owned host-callback bridge slot & `NV_IFACE_HOST = 5` / `NV_IFACE_DIRECT_HOST = 6`
//! binding methods for [`WebAppSession`].
//!
//! Enforces strict teardown ordering: `WebSessionApp::bind_host(None)` ALWAYS runs before the
//! pinned [`HostCallbackBridge`] is dropped, preventing any dangling `host_ctx` window.

use nativeview_abi::{HostServiceId, NvDirectHostEnv, NvHostCallbacks};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{BackendError, FrameTiming};
use nativeview_host_services::{HostCallbackBridge, HostServiceProvider};

use crate::host_direct::{WebDirectCompletion, WebDirectDrainScratch, WebDirectEvent};
use crate::session::WebAppSession;

/// Defers `WebAppSession::unbind_host()` across microtask/macrotask boundaries when teardown
/// happens re-entrantly while `session` is mutably borrowed on the call stack.
#[cfg(target_arch = "wasm32")]
pub fn defer_session_unbind_host(
    session: std::rc::Rc<std::cell::RefCell<WebAppSession>>,
    attempt: u8,
) {
    const MAX_ATTEMPTS: u8 = 16;
    if attempt >= MAX_ATTEMPTS {
        return;
    }
    let owner_key = std::rc::Rc::as_ptr(&session) as usize;
    let task = move || {
        let unbound = if let Ok(mut guard) = session.try_borrow_mut() {
            guard.pacer_mut().cancel_all();
            guard.set_tick_wake_callback(None);
            guard.backend_mut().detach_dom();
            guard.unbind_host();
            true
        } else {
            false
        };
        if !unbound {
            defer_session_unbind_host(session, attempt.saturating_add(1));
        }
    };
    if attempt < 4 {
        nativeview_backend_web::microtask::enqueue_microtask(owner_key, task);
    } else {
        nativeview_backend_web::microtask::enqueue_macrotask(owner_key, task);
    }
}

/// Type-erased pinned host-bridge owner held by [`WebAppSession`] so `Drop` unbinds the app
/// before releasing the underlying `HostCallbackBridge<P>` allocation.
pub trait OwnedHostBridge: 'static {
    /// Cancels pending host operations before the bridge allocation is dropped.
    fn cancel_before_drop(&mut self) {}
    /// Registers any host-provided web table systems onto `backend`.
    fn register_web_systems(&self, _backend: &mut WebBackend) {}
}

struct GenericBridgeOwner<P: HostServiceProvider> {
    _bridge: HostCallbackBridge<P>,
}

impl<P: HostServiceProvider + 'static> OwnedHostBridge for GenericBridgeOwner<P> {}

impl WebAppSession {
    /// Binds or unbinds raw `NV_IFACE_HOST = 5` C-ABI callbacks onto the active app.
    pub fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) -> bool {
        let _ = self.app.bind_direct_host(None);
        let dirty = self.app.bind_host(callbacks);
        if let Some(mut bridge) = self.host_bridge.take() {
            bridge.cancel_before_drop();
        }
        dirty
    }

    /// Binds or unbinds raw `NV_IFACE_DIRECT_HOST = 6` onto the active app.
    pub fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        self.app.bind_direct_host(env)
    }

    /// Binds an owned [`HostCallbackBridge`] onto this session via `NV_IFACE_HOST = 5`,
    /// guaranteeing the app is unbound before the bridge drops.
    pub fn bind_host_bridge<P: HostServiceProvider + 'static>(
        &mut self,
        bridge: HostCallbackBridge<P>,
    ) -> bool {
        let callbacks = bridge.callbacks();
        let _ = self.app.bind_direct_host(None);
        let dirty = self.app.bind_host(Some(callbacks));
        if let Some(mut old) = self
            .host_bridge
            .replace(Box::new(GenericBridgeOwner { _bridge: bridge }))
        {
            old.cancel_before_drop();
        }
        dirty
    }

    /// Binds both `NV_IFACE_HOST = 5` callbacks and `NV_IFACE_DIRECT_HOST = 6` env backed by
    /// a custom [`OwnedHostBridge`], registering its web table systems onto `self.backend`.
    pub fn bind_owned_host_bridge(
        &mut self,
        callbacks: NvHostCallbacks,
        direct_env: NvDirectHostEnv,
        owner: Box<dyn OwnedHostBridge>,
    ) -> bool {
        owner.register_web_systems(&mut self.backend);
        let dirty_env = self.app.dispatch_host_events(&self.backend.host_environment_batch());
        let dirty_host = self.app.bind_host(Some(callbacks));
        let dirty_direct = self.app.bind_direct_host(Some(direct_env));
        if let Some(mut old) = self.host_bridge.replace(owner) {
            old.cancel_before_drop();
        }
        dirty_env || dirty_host || dirty_direct
    }

    /// Unbinds `NV_IFACE_DIRECT_HOST = 6` and `NV_IFACE_HOST = 5` from the app, runs any
    /// installed cleanup hook, cancels pending async host calls, and drops the owned bridge.
    pub fn unbind_host(&mut self) {
        if let Some(hook) = self.on_unbind.as_mut() {
            hook(&mut self.backend);
        }
        let _ = self.app.bind_direct_host(None);
        let _ = self.app.bind_host(None);
        if let Some(mut bridge) = self.host_bridge.take() {
            bridge.cancel_before_drop();
        }
    }

    /// Delivers a canonical `NvHostEventBatch` (`NVHB` v1) byte buffer to the app without
    /// committing a frame, allowing pre-boot host traits (such as safe-area insets) to be seeded
    /// before Frame 1 renders.
    pub fn seed_host_events(&mut self, batch: &[u8]) -> bool {
        self.app.dispatch_host_events(batch)
    }

    /// Seeds the browser host [`nativeview_abi::ColorScheme`] without committing a frame so CSR
    /// Frame 1 renders directly in the user's preferred appearance with zero light/dark flash.
    pub fn seed_color_scheme(&mut self, scheme: nativeview_abi::ColorScheme) -> bool {
        self.backend.media_env_mut().dark_mode = scheme == nativeview_abi::ColorScheme::Dark;
        let changed = self.app.set_color_scheme(scheme);
        if !changed && self.frame_id != nativeview_abi::FrameId::ZERO {
            self.backend.refresh_visibility(self.app.store());
        }
        changed
    }

    /// Updates the browser host [`nativeview_abi::ColorScheme`] and commits an incremental frame
    /// if the app's reactive state changed.
    pub fn set_color_scheme(
        &mut self,
        scheme: nativeview_abi::ColorScheme,
    ) -> Result<Option<FrameTiming>, BackendError> {
        self.backend.media_env_mut().dark_mode = scheme == nativeview_abi::ColorScheme::Dark;
        if !self.app.set_color_scheme(scheme) {
            self.backend.refresh_visibility(self.app.store());
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }

    /// Seeds the browser host [`nativeview_abi::DeviceTier`] without committing a frame
    /// so Frame 1 renders directly with the detected client capability tier.
    pub fn seed_device_tier(&mut self, tier: nativeview_abi::DeviceTier) -> bool {
        self.backend.media_env_mut().device_tier = tier;
        self.app.set_device_tier(tier)
    }

    /// Updates the browser host [`nativeview_abi::DeviceTier`] and commits an
    /// incremental frame if the app's reactive state changed.
    pub fn set_device_tier(
        &mut self,
        tier: nativeview_abi::DeviceTier,
    ) -> Result<Option<FrameTiming>, BackendError> {
        self.backend.media_env_mut().device_tier = tier;
        if !self.app.set_device_tier(tier) {
            self.backend.refresh_visibility(self.app.store());
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }

    /// Sets [`nativeview_interop::Printing`] without committing a frame.
    pub fn seed_printing(&mut self, printing: bool) -> bool {
        self.backend.media_env_mut().is_print = printing;
        let changed = self.app.set_printing(printing);
        if !changed {
            self.backend.refresh_visibility(self.app.store());
        }
        changed
    }

    /// Updates `ReducedMotion` on the app first (matching native order), then notifies live and
    /// future [`nativeview_engine::FrameTickHook`]s and updates the pacer without committing a frame.
    pub fn seed_reduced_motion(&mut self, reduced: bool) -> bool {
        self.backend.media_env_mut().reduced_motion = reduced;
        let changed = self.app.set_reduced_motion(reduced);
        let now = self.current_tick_now_ms();
        self.tick_hooks.set_reduced_motion(reduced, now);
        self.apply_demand_and_wake(now);
        if !changed {
            self.backend.refresh_visibility(self.app.store());
        }
        changed
    }

    /// Updates [`nativeview_interop::traits::HighContrast`] without committing a frame,
    /// preserving finer `prefers-contrast` (`Less` / `Custom`) and `forced_colors` values.
    pub fn seed_high_contrast(&mut self, high_contrast: bool) -> bool {
        let media = self.backend.media_env_mut();
        if high_contrast {
            if media.contrast == nativeview_tables::media::MediaContrastPref::NoPreference
                && !media.forced_colors
            {
                media.contrast = nativeview_tables::media::MediaContrastPref::More;
            }
        } else if media.contrast == nativeview_tables::media::MediaContrastPref::More {
            media.contrast = nativeview_tables::media::MediaContrastPref::NoPreference;
        }
        let changed = self.app.set_high_contrast(high_contrast);
        if !changed {
            self.backend.refresh_visibility(self.app.store());
        }
        changed
    }

    /// Updates [`nativeview_abi::BrowserViewportAlignment`] without committing a frame.
    pub fn seed_browser_viewport_alignment(&mut self, alignment: nativeview_abi::BrowserViewportAlignment) -> bool {
        self.app.set_browser_viewport_alignment(alignment)
    }

    /// Dispatches a canonical `NvHostEventBatch` (`NVHB` v1) byte buffer to the app via
    /// `NV_IFACE_HOST = 5`, rendering an incremental frame if the app updated state.
    pub fn dispatch_host_events(
        &mut self,
        batch: &[u8],
    ) -> Result<Option<FrameTiming>, BackendError> {
        if !self.app.dispatch_host_events(batch) {
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }

    /// Delivers one Direct-FFI async completion (`NV_IFACE_DIRECT_HOST = 6`) to the app, rendering
    /// an incremental frame if the app updated state.
    pub fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> Result<Option<FrameTiming>, BackendError> {
        if !self
            .app
            .dispatch_direct_completion(local_req_id, status, payload)
        {
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }

    /// Delivers one Direct-FFI push event (`NV_IFACE_DIRECT_HOST = 6`) to the app, rendering an
    /// incremental frame if the app updated state.
    pub fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> Result<Option<FrameTiming>, BackendError> {
        if !self
            .app
            .dispatch_direct_event(service_id, event_id, flags, payload)
        {
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }

    /// Dispatches drained Direct-FFI completions and push events from a zero-alloc
    /// [`WebDirectDrainScratch`], committing at most one incremental frame if any item dirtied state.
    pub fn dispatch_direct_scratch(
        &mut self,
        scratch: &WebDirectDrainScratch,
    ) -> Result<Option<FrameTiming>, BackendError> {
        let mut dirty = false;
        for c in scratch.completions() {
            dirty |= self
                .app
                .dispatch_direct_completion(c.local_req_id, c.status, c.payload);
        }
        for ev in scratch.events() {
            dirty |= self
                .app
                .dispatch_direct_event(ev.service_id, ev.event_id, ev.flags, ev.payload);
        }
        if !dirty {
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }

    /// Dispatches drained Direct-FFI completions and push events, committing at most one
    /// incremental frame if any item dirtied app state.
    pub fn dispatch_direct_items(
        &mut self,
        completions: &[WebDirectCompletion],
        events: &[WebDirectEvent],
    ) -> Result<Option<FrameTiming>, BackendError> {
        let mut dirty = false;
        for c in completions {
            dirty |= self
                .app
                .dispatch_direct_completion(c.local_req_id, c.status, &c.payload);
        }
        for ev in events {
            dirty |= self.app.dispatch_direct_event(
                ev.service_id,
                ev.event_id,
                ev.flags,
                &ev.payload,
            );
        }
        if !dirty {
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }
}
