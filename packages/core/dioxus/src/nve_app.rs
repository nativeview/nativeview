//! Zero-boilerplate [`nve_engine::NveApp`] adapter ([`DioxusSurfaceApp`]) for exporting any
//! [`DioxusSurface`] app over `nve_engine::export_nve_app!` with full `NVE_IFACE_HOST = 5`
//! window insets, `NVE_IFACE_DIRECT_HOST = 6` (`DirectHostHandle` + `LocalAsyncTable` +
//! `DirectEventBus`), `NVE_SIG1` signal snapshots/hydration, and Tier-1 hot-patching wired out of
//! the box.

use std::marker::PhantomData;

use nve_abi::{
    FrameId, HostServiceId, NveDirectHostEnv, NveGestureDisposition, NveIntrinsicSize,
    NveSizeConstraints, SurfaceId, ValidatedEvents,
};
use nve_engine::{HotPatchMsg, NveApp};

use crate::surface::DioxusSurface;

/// Default intrinsic size calculation shared by [`DioxusAppSpec`] and [`crate::DioxusMultiSurfaceApp`].
#[inline]
pub(crate) fn default_measure_surface(
    _surface: &mut DioxusSurface,
    constraints: NveSizeConstraints,
) -> NveIntrinsicSize {
    let w = if constraints.max_w.is_finite() {
        constraints.max_w.max(constraints.min_w)
    } else {
        constraints.min_w
    };
    let h = if constraints.max_h.is_finite() {
        constraints.max_h.max(constraints.min_h)
    } else {
        constraints.min_h
    };
    NveIntrinsicSize {
        width: w,
        height: h,
    }
}

/// Shared `NVE_SIG1` signal snapshot helper used by [`DioxusSurfaceApp`] and [`crate::DioxusMultiSurfaceNveApp`].
pub(crate) fn snapshot_surface_state<'a>(
    surface: &DioxusSurface,
    scratch: &'a mut Vec<u8>,
) -> &'a [u8] {
    scratch.clear();
    if !surface.has_snapshot_signals() {
        return &[];
    }
    if let Ok(bytes) = surface.snapshot_signals() {
        *scratch = bytes;
    }
    scratch.as_slice()
}

/// Blueprint implemented by pure-Dioxus apps exported through [`DioxusSurfaceApp`] +
/// `nve_engine::export_nve_app!`.
///
/// Only [`Self::create_surface`] is required; optional layout hooks (`measure`, `hit_test`) carry
/// sensible defaults.
pub trait DioxusAppSpec: Sized + 'static {
    /// Constructs the root [`DioxusSurface`] for `surface_id`.
    fn create_surface(surface_id: SurfaceId) -> DioxusSurface;

    /// Optional intrinsic size override (defaults to clamping `constraints.max_*` / `min_*`).
    fn measure(surface: &mut DioxusSurface, constraints: NveSizeConstraints) -> NveIntrinsicSize {
        default_measure_surface(surface, constraints)
    }

    /// Optional hit-test disposition override (defaults to [`NveGestureDisposition::Claim`]).
    fn hit_test(
        surface: &mut DioxusSurface,
        _x: f32,
        _y: f32,
        _pointer_phase: u8,
    ) -> NveGestureDisposition {
        let _ = surface;
        NveGestureDisposition::Claim
    }
}

/// Reusable [`NveApp`] wrapper around [`DioxusSurface`] forwarding every lifecycle hook
/// (`render`, `dispatch_events`, `apply_hot_patch`, `snapshot_state`/`restore_state`,
/// `dispatch_host_events` window insets, and `NVE_IFACE_DIRECT_HOST = 6`
/// `bind_direct_host`/`dispatch_direct_completion`/`dispatch_direct_event`) uniformly.
pub struct DioxusSurfaceApp<S: DioxusAppSpec> {
    surface: DioxusSurface,
    state_scratch: Vec<u8>,
    _spec: PhantomData<fn() -> S>,
}

impl<S: DioxusAppSpec> DioxusSurfaceApp<S> {
    #[inline]
    pub fn surface(&self) -> &DioxusSurface {
        &self.surface
    }

    #[inline]
    pub fn surface_mut(&mut self) -> &mut DioxusSurface {
        &mut self.surface
    }
}

impl<S: DioxusAppSpec> NveApp for DioxusSurfaceApp<S> {
    fn create(surface_id: SurfaceId) -> Self {
        Self {
            surface: S::create_surface(surface_id),
            state_scratch: Vec::new(),
            _spec: PhantomData,
        }
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.surface.render_nve2_slice(frame_id)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.surface.dispatch_events(events)
    }

    fn take_close_request(&mut self) -> bool {
        self.surface.take_close_request()
    }

    fn measure(&mut self, constraints: NveSizeConstraints) -> NveIntrinsicSize {
        S::measure(&mut self.surface, constraints)
    }

    fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NveGestureDisposition {
        S::hit_test(&mut self.surface, x, y, pointer_phase)
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        self.surface.apply_hot_patch(patch)
    }

    fn snapshot_state(&mut self) -> &[u8] {
        snapshot_surface_state(&self.surface, &mut self.state_scratch)
    }

    fn restore_state(&mut self, state: &[u8]) {
        if !state.is_empty() {
            let _ = self.surface.hydrate_signals(state);
        }
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.surface.dispatch_window_inset_events(batch).0
    }

    fn bind_direct_host(&mut self, env: Option<NveDirectHostEnv>) {
        self.surface.bind_direct_host(env);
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
}
