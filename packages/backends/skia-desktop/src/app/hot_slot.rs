//! Hot-swappable `cdylib` app slot ([`HotAppSlot`]) delegating lifecycle, state preservation,
//! host/direct/wake bindings, and tick hooks to [`nv_runtime::ManagedHotApp`].

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    FrameId, HostServiceId, NvIntrinsicSize, NvSizeConstraints, SurfaceId, SurfaceToken,
    ValidatedEvents,
};
#[cfg(feature = "devtools")]
use nativeview_engine::devtools;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::{NvAppModule, SharedTickHooks, TickDemand};
use nv_runtime::ManagedHotApp;

use crate::core_services::CoreHostServices;
use crate::host_bridge::DesktopHostEvent;
use crate::{DesktopApp, DesktopHostError};

pub(crate) fn dispatch_initial_viewport(
    surface_id: SurfaceId,
    viewport: nativeview_engine::Viewport,
    dispatch: impl FnOnce(ValidatedEvents<'_>) -> bool,
) {
    if !(viewport.width.is_finite()
        && viewport.height.is_finite()
        && viewport.width > 0.0
        && viewport.height > 0.0)
    {
        return;
    }
    let mut batch = nativeview_abi::EventBatchBuf::with_capacity(1, 0);
    batch.push_viewport(
        surface_id,
        nativeview_abi::TimestampUs::ZERO,
        viewport.width,
        viewport.height,
    );
    let _ = dispatch(batch.as_validated());
}

pub(crate) fn dispatch_desktop_host_event<T>(
    target: Option<&mut T>,
    event: &DesktopHostEvent,
    on_ev: impl FnOnce(&mut T, HostServiceId, u32, u32, &[u8]) -> bool,
) -> bool {
    match (target, event) {
        (
            Some(t),
            DesktopHostEvent::DirectEvent {
                service_id,
                event_id,
                flags,
                payload,
                ..
            },
        ) => on_ev(t, *service_id, *event_id, *flags, payload),
        _ => false,
    }
}

/// [`DesktopApp`] adapter over [`ManagedHotApp`] preserving state snapshots, host/direct/wake
/// bindings, and [`SharedTickHooks`] across Tier-2 reloads.
pub struct HotAppSlot {
    inner: ManagedHotApp,
}

impl HotAppSlot {
    /// Loads a `cdylib` app from `dylib_path` for `surface_id` with empty initial state.
    pub fn load(dylib_path: &Path, surface_id: SurfaceId) -> Result<Self, DesktopHostError> {
        Ok(Self {
            inner: ManagedHotApp::load(dylib_path, surface_id)?,
        })
    }

    /// Instantiates a surface slot backed by one shared [`NvAppModule`] without staging or
    /// `dlopen`ing the library again (`[INV:multi-surface-shared-dylib]`).
    pub fn from_module(
        module: &NvAppModule,
        surface_id: SurfaceId,
        surface_key: &str,
        initial_props: &[u8],
    ) -> Result<Self, DesktopHostError> {
        Ok(Self {
            inner: ManagedHotApp::from_module(module, surface_id, surface_key, initial_props)?,
        })
    }

    /// Instantiates a surface slot backed by one shared [`NvAppModule`] and forwards
    /// `launch_props` (e.g. `--prop`, `--demo`, `--theme`, `--chrome`) via `set_props`.
    pub fn from_module_with_props(
        module: &NvAppModule,
        surface_id: SurfaceId,
        surface_key: &str,
        initial_props: &[u8],
        launch_props: &[(String, String)],
    ) -> Result<Self, DesktopHostError> {
        Ok(Self {
            inner: ManagedHotApp::from_module_with_props(
                module,
                surface_id,
                surface_key,
                initial_props,
                launch_props,
            )?,
        })
    }

    /// Loads a `cdylib` app from `dylib_path`, optionally restoring a serialized `prior_state`
    /// snapshot.
    pub fn load_with_state(
        dylib_path: &Path,
        surface_id: SurfaceId,
        prior_state: Option<&[u8]>,
    ) -> Result<Self, DesktopHostError> {
        Ok(Self {
            inner: ManagedHotApp::load_with_state(dylib_path, surface_id, prior_state)?,
        })
    }
}

impl DesktopApp for HotAppSlot {
    fn generation(&self) -> u64 { self.inner.generation() }
    fn render(&mut self, frame_id: FrameId) -> &[u8] { self.inner.render(frame_id) }
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool { self.inner.dispatch_events(events) }
    fn take_close_request(&mut self) -> bool { self.inner.take_close_request() }
    fn tick(&mut self, now_ms: u64) -> bool { self.inner.tick(now_ms) }
    fn tick_demand(&self, now_ms: u64) -> TickDemand { self.inner.tick_demand(now_ms) }
    fn bind_tick_hooks(&mut self, hooks: Option<SharedTickHooks>) -> bool { self.inner.bind_tick_hooks(hooks) }
    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome { self.inner.take_key_outcome() }
    fn take_default_prevented(&mut self) -> bool { self.inner.take_default_prevented() }
    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        self.inner.drain_pointer_capture_requests(sink);
    }
    fn poll_async_work(&mut self) -> bool { self.inner.poll_work() }
    fn apply_hot_patch(&mut self, patch: &[u8]) -> bool { self.inner.apply_hot_patch(patch) }
    #[cfg(feature = "devtools")]
    fn origins_of(&self, nodes: &[nativeview_abi::NodeId], fields: bool) -> Vec<devtools::NodeOrigin> { devtools::ask_origins(nodes, fields, |q| self.inner.inspect(q)) }
    #[cfg(feature = "devtools")]
    fn reactivity_graph(&self) -> devtools::ReactiveGraphWire { devtools::ask_reactivity_graph(|q| self.inner.inspect(q)) }
    #[cfg(feature = "devtools")]
    fn component_page(&self, req: &devtools::ComponentPageRequest) -> Result<devtools::ComponentPageStatus, String> { devtools::ask_component_page(req, |q| self.inner.inspect(q)) }
    fn reload(&mut self, new_dylib_path: &Path, surface_id: SurfaceId, generation: u64, base_generation: u64, place_remap: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(self.inner.reload(new_dylib_path, surface_id, generation, base_generation, place_remap)?)
    }
    fn measure_surface(&mut self, constraints: NvSizeConstraints) -> Option<NvIntrinsicSize> {
        self.inner.measure(constraints)
    }
    fn reload_from_module(&mut self, new_module: &NvAppModule, base_generation: u64, place_remap: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(self.inner.reload_from_module(new_module, base_generation, place_remap)?)
    }
    fn has_host_interface(&self) -> bool { self.inner.has_host_interface() }
    fn has_direct_host_interface(&self) -> bool { self.inner.has_direct_host_interface() }
    fn bind_host_services(&mut self, services: Option<Arc<CoreHostServices>>) -> bool {
        let attaching = services.is_some();
        let bound = self.inner.bind_host_services(services);
        if attaching && bound {
            let _ = self.inner.drain_direct_host_events();
        }
        bound
    }
    fn dispatch_host_batch(&mut self, batch: &[u8]) -> bool { self.inner.dispatch_host_batch(batch) }
    fn drain_direct_host_events(&mut self) -> bool { self.inner.drain_direct_host_events() }
    fn host_owner_tag(&self) -> u64 { self.inner.host_owner_tag() }
    fn direct_surface_token(&self) -> SurfaceToken { self.inner.direct_surface_token() }
    fn dispatch_host_event(&mut self, event: &DesktopHostEvent) -> bool {
        dispatch_desktop_host_event(Some(&mut self.inner), event, ManagedHotApp::dispatch_direct_event)
    }
    fn apply_initial_viewport(&mut self, surface_id: SurfaceId, viewport: nativeview_engine::Viewport) {
        dispatch_initial_viewport(surface_id, viewport, |ev| self.inner.dispatch_events(ev));
    }
}
