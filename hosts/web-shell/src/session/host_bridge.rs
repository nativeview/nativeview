//! Owned host-callback bridge slot & `NVE_IFACE_HOST = 5` binding methods for [`WebAppSession`].
//!
//! Enforces strict teardown ordering: `SessionApp::bind_host(None)` ALWAYS runs before the
//! pinned [`HostCallbackBridge`] is dropped, preventing any dangling `host_ctx` window.

#[cfg(feature = "web-host-services")]
use std::sync::Arc;

use nve_abi::{HostServiceId, NveDirectHostEnv, NveHostCallbacks};
use nve_engine::{BackendError, FrameTiming};
use nve_host_services::{HostCallbackBridge, HostServiceProvider};

#[cfg(feature = "web-host-services")]
use crate::host::direct::{WebDirectCompletion, WebDirectEvent};
#[cfg(feature = "web-host-services")]
use crate::host::services::WebHostServices;
use crate::session::WebAppSession;

/// Defers `WebAppSession::unbind_host()` across microtask/macrotask boundaries when teardown
/// happens re-entrantly while `session` is mutably borrowed on the call stack.
#[cfg(target_arch = "wasm32")]
pub(crate) fn defer_session_unbind_host(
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
        nve_backend_web::microtask::enqueue_microtask(owner_key, task);
    } else {
        nve_backend_web::microtask::enqueue_macrotask(owner_key, task);
    }
}

/// Type-erased pinned host-bridge owner held by [`WebAppSession`] so `Drop` unbinds the app
/// before releasing the underlying `HostCallbackBridge<P>` allocation.
pub(crate) trait OwnedHostBridge {
    fn cancel_before_drop(&mut self) {}
    #[cfg(target_arch = "wasm32")]
    fn register_web_systems(&self, _backend: &mut nve_backend_web::WebBackend) {}
}

struct GenericBridgeOwner<P: HostServiceProvider> {
    _bridge: HostCallbackBridge<P>,
}

impl<P: HostServiceProvider> OwnedHostBridge for GenericBridgeOwner<P> {}

#[cfg(feature = "web-host-services")]
struct WebHostBridgeOwner {
    services: Arc<WebHostServices>,
    _bridge: HostCallbackBridge<Arc<WebHostServices>>,
}

#[cfg(feature = "web-host-services")]
impl OwnedHostBridge for WebHostBridgeOwner {
    fn cancel_before_drop(&mut self) {
        let _ = self.services.cancel_pending();
        self.services.notify_surface_teardown();
    }
    #[cfg(target_arch = "wasm32")]
    fn register_web_systems(&self, backend: &mut nve_backend_web::WebBackend) {
        backend.table_registry_mut().register(self.services.webview().table_system());
        backend.table_registry_mut().register(self.services.video().table_system());
    }
}

impl WebAppSession {
    /// Binds or unbinds raw `NVE_IFACE_HOST = 5` C-ABI callbacks onto the active app.
    ///
    /// Returns `true` when binding mutated app state and requires a re-render. Unconditionally
    /// releases and cancels any previously owned bridge so swapping to raw callbacks never leaks.
    pub fn bind_host(&mut self, callbacks: Option<NveHostCallbacks>) -> bool {
        let _ = self.app.bind_direct_host(None);
        let dirty = self.app.bind_host(callbacks);
        if let Some(mut bridge) = self.host_bridge.take() {
            bridge.cancel_before_drop();
        }
        dirty
    }

    /// Binds or unbinds raw `NVE_IFACE_DIRECT_HOST = 6` onto the active app.
    pub fn bind_direct_host(&mut self, env: Option<NveDirectHostEnv>) -> bool {
        self.app.bind_direct_host(env)
    }

    /// Binds an owned [`HostCallbackBridge`] onto this session via `NVE_IFACE_HOST = 5`,
    /// guaranteeing the app is unbound before the bridge drops.
    pub fn bind_host_bridge<P: HostServiceProvider + 'static>(
        &mut self,
        bridge: HostCallbackBridge<P>,
    ) -> bool {
        let callbacks = bridge.callbacks();
        let _ = self.app.bind_direct_host(None);
        // Bind new callbacks before dropping any prior bridge (zero dangling-pointer window).
        let dirty = self.app.bind_host(Some(callbacks));
        if let Some(mut old) = self
            .host_bridge
            .replace(Box::new(GenericBridgeOwner { _bridge: bridge }))
        {
            old.cancel_before_drop();
        }
        dirty
    }

    /// Binds a [`WebHostServices`] instance through lean `NVE_IFACE_HOST = 5` (`SERVICE_WINDOW` /
    /// `SERVICE_CHANNEL`) AND Direct-First `NVE_IFACE_DIRECT_HOST = 6` (OS capabilities).
    #[cfg(feature = "web-host-services")]
    pub fn bind_web_host_services(&mut self, services: Arc<WebHostServices>) -> bool {
        self.backend.table_registry_mut().register(services.webview().table_system());
        let bridge = services.into_bridge();
        let callbacks = bridge.callbacks();
        let direct_env = services.direct_env();
        self.backend_mut().table_registry_mut().register(services.video().table_system());
        let dirty_host = self.app.bind_host(Some(callbacks));
        let dirty_direct = self.app.bind_direct_host(Some(direct_env));
        if let Some(mut old) = self.host_bridge.replace(Box::new(WebHostBridgeOwner {
            services,
            _bridge: bridge,
        })) {
            old.cancel_before_drop();
        }
        dirty_host || dirty_direct
    }

    /// Unbinds `NVE_IFACE_DIRECT_HOST = 6` and `NVE_IFACE_HOST = 5` from the app, cancels
    /// pending async host calls, and drops the owned bridge in safe order.
    pub fn unbind_host(&mut self) {
        use nve_inspector_web::WebBackendInspectorExt;
        self.backend
            .set_inspector_flags(nve_inspector_web::InspectorFlags::NONE);
        let _ = self.app.bind_direct_host(None);
        let _ = self.app.bind_host(None);
        if let Some(mut bridge) = self.host_bridge.take() {
            bridge.cancel_before_drop();
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn set_inspector_flags_synced(
        &mut self,
        flags: nve_inspector_web::InspectorFlags,
    ) -> nve_inspector_web::InspectorFlags {
        use nve_inspector_web::WebBackendInspectorExt;
        let store = self.app.store();
        self.backend.set_inspector_flags_with_store(store, flags);
        self.backend.inspector_flags()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn toggle_inspector_synced(&mut self) -> nve_inspector_web::InspectorFlags {
        use nve_inspector_web::WebBackendInspectorExt;
        let store = self.app.store();
        self.backend.toggle_inspector_with_store(store)
    }

    /// Direct access to the hosted Kitchen Sink module's `FfiHostServices` (tests only).
    #[cfg(all(test, feature = "app-kitchen-sink"))]
    pub(crate) fn kitchen_sink_host_services(&self) -> Option<&nve_host_services::FfiHostServices> {
        match &self.app {
            crate::session::SessionApp::KitchenSink(module) => Some(module.host_services()),
            _ => None,
        }
    }

    /// Dispatches a canonical `NveHostEventBatch` (`NVHB` v1) byte buffer to the app via
    /// `NVE_IFACE_HOST = 5`, rendering an incremental frame if the app updated state.
    pub fn dispatch_host_events(
        &mut self,
        batch: &[u8],
    ) -> Result<Option<FrameTiming>, BackendError> {
        if !self.app.dispatch_host_events(batch) {
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }

    /// Delivers one Direct-FFI push event (`NVE_IFACE_DIRECT_HOST = 6`) to the app, rendering an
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

    /// Dispatches drained Direct-FFI completions and push events from a [`WebHostServices`] queue,
    /// committing at most one incremental frame if any item dirtied app state.
    #[cfg(feature = "web-host-services")]
    pub(crate) fn dispatch_direct_items(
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

    /// Drains all queued Direct-FFI completions and events from `services` into the active app,
    /// rendering an incremental frame if app state changed.
    #[cfg(feature = "web-host-services")]
    pub fn drain_direct_host_events(
        &mut self,
        services: &WebHostServices,
    ) -> Result<Option<FrameTiming>, BackendError> {
        let mut completions = Vec::new();
        let mut events = Vec::new();
        if services.drain_direct_into(&mut completions, &mut events) == 0 {
            return Ok(None);
        }
        self.dispatch_direct_items(&completions, &events)
    }
}
