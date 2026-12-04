//! Application seam ([`WebSessionApp`]) and generic [`DioxusWebApp`] adapter for
//! [`crate::session::WebAppSession`].

use std::any::Any;

use nativeview_abi::{FrameId, HostServiceId, NvDirectHostEnv, NvHostCallbacks, SurfaceId, ValidatedEvents};
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_dioxus::DioxusSurface;
use nativeview_engine::{BackendApplyStats, BackendError, Viewport};
use nativeview_store::NodeStore;

/// Hosted application seam decoupled from specific app crates so `nativeview-backend-web-runtime`
/// remains reusable across any web host or bundle.
pub trait WebSessionApp: 'static {
    /// Registers the hosted app family's shared web table plugins (the same set its SSR server
    /// or prerenderer registers) onto `backend`.
    fn register_web_systems(&self, backend: &mut WebBackend);

    /// Stable persistence slug (e.g. `"studio"`, `"kitchen-sink"`), or `None` if stateless.
    fn app_slug(&self) -> Option<&'static str> {
        None
    }

    /// Snapshot state schema version associated with [`Self::app_slug`].
    fn schema_version(&self) -> u32 {
        1
    }

    /// Applies the initial browser viewport before Frame 0 for apps that consume layout events.
    fn apply_initial_viewport(&mut self, _surface_id: SurfaceId, _viewport: Viewport) {}

    fn commit_to_timed(
        &mut self,
        frame_id: FrameId,
        backend: &mut WebBackend,
    ) -> Result<(u64, BackendApplyStats), BackendError>;

    fn store(&self) -> &NodeStore;

    #[cfg(feature = "dev")]
    fn apply_hot_patch(&mut self, _patch: &nativeview_engine::HotPatchMsg) -> bool {
        false
    }

    fn poll_work(&mut self, waker: &core::task::Waker) -> bool;

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool;

    fn take_unconsumed_key(&mut self) -> bool;

    fn bind_host(&mut self, _callbacks: Option<NvHostCallbacks>) -> bool {
        false
    }

    fn dispatch_host_events(&mut self, _batch: &[u8]) -> bool {
        false
    }

    fn bind_direct_host(&mut self, _env: Option<NvDirectHostEnv>) -> bool {
        false
    }

    fn dispatch_direct_completion(
        &mut self,
        _local_req_id: u64,
        _status: i32,
        _payload: &[u8],
    ) -> bool {
        false
    }

    fn dispatch_direct_event(
        &mut self,
        _service_id: HostServiceId,
        _event_id: u32,
        _flags: u32,
        _payload: &[u8],
    ) -> bool {
        false
    }

    fn snapshot_state(&mut self) -> Option<Vec<u8>> {
        None
    }

    fn try_restore_state(&mut self, _bytes: &[u8]) -> bool {
        false
    }

    /// Builds a fresh canonical instance restored from `state_bytes` for 0ms SSR snapshot capture.
    fn build_canonical_for_state(
        &self,
        _surface_id: SurfaceId,
        _viewport: Viewport,
        _state_bytes: &[u8],
    ) -> Option<Box<dyn WebSessionApp>> {
        None
    }

    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Generic [`WebSessionApp`] hosting any [`DioxusSurface`] with its web plugin registrar.
pub struct DioxusWebApp {
    surface: DioxusSurface,
    register: fn(&mut WebTableRegistry),
}

impl DioxusWebApp {
    pub fn new(surface: DioxusSurface, register: fn(&mut WebTableRegistry)) -> Self {
        Self { surface, register }
    }

    pub fn surface(&self) -> &DioxusSurface {
        &self.surface
    }

    pub fn surface_mut(&mut self) -> &mut DioxusSurface {
        &mut self.surface
    }
}

impl WebSessionApp for DioxusWebApp {
    fn register_web_systems(&self, backend: &mut WebBackend) {
        (self.register)(backend.table_registry_mut());
    }

    fn commit_to_timed(
        &mut self,
        frame_id: FrameId,
        backend: &mut WebBackend,
    ) -> Result<(u64, BackendApplyStats), BackendError> {
        self.surface.commit_to_timed(frame_id, backend)
    }

    fn store(&self) -> &NodeStore {
        self.surface.store()
    }

    #[cfg(feature = "dev")]
    fn apply_hot_patch(&mut self, patch: &nativeview_engine::HotPatchMsg) -> bool {
        self.surface.apply_hot_patch(patch)
    }

    fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        self.surface.poll_work(waker)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.surface.dispatch_events(events)
    }

    fn take_unconsumed_key(&mut self) -> bool {
        self.surface.take_unconsumed_key()
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.surface.dispatch_window_inset_events(batch).0
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        self.surface.bind_direct_host(env)
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.surface
            .dispatch_direct_completion(local_req_id, status, payload)
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.surface
            .dispatch_direct_event(service_id, event_id, flags, payload)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
