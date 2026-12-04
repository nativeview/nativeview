//! Multi-surface application routing helpers ([`DioxusMultiSurfaceApp`], [`SurfaceMountCtx`],
//! and [`DioxusMultiSurfaceNvApp`]) routing `surface_key` and optional binary `initial_props`
//! cleanly to per-surface root components across both in-process [`crate::DioxusRuntimeApp`] and
//! `cdylib` [`nativeview_engine::NvApp`] deployments.

use std::marker::PhantomData;

use dioxus_core::{Element, ScopeId};
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nativeview_abi::{
    FrameId, HostServiceId, NvDirectHostEnv, NvGestureDisposition, NvHostCallbacks,
    NvIntrinsicSize, NvPropsRef, NvSizeConstraints, SurfaceId, ValidatedEvents,
};
use nativeview_engine::{HotPatchMsg, NvApp};

use crate::runtime_app::{DioxusRuntimeApp, HostProps};
use crate::surface::DioxusSurface;

/// Canonical prop name carrying the logical surface route key (matches
/// `nv_runtime::SURFACE_KEY_PROP`).
pub const SURFACE_KEY_PROP: &str = "surface_key";

/// Canonical prop name carrying opaque binary initial props (matches
/// `nv_runtime::INITIAL_PROPS_PROP`).
pub const INITIAL_PROPS_PROP: &str = "initial_props";

/// Context handed to [`DioxusMultiSurfaceApp::mount_surface`] describing which surface is being
/// rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceMountCtx {
    surface_id: SurfaceId,
    surface_key: String,
    initial_props: Vec<u8>,
}

impl SurfaceMountCtx {
    pub fn new(
        surface_id: SurfaceId,
        surface_key: impl Into<String>,
        initial_props: Vec<u8>,
    ) -> Self {
        Self {
            surface_id,
            surface_key: surface_key.into(),
            initial_props,
        }
    }

    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    #[inline]
    pub fn surface_key(&self) -> &str {
        &self.surface_key
    }

    #[inline]
    pub fn initial_props(&self) -> &[u8] {
        &self.initial_props
    }
}

/// Multi-surface Dioxus application trait routing each mounted surface's logical `surface_key`
/// (`"controller"`, `"popover"`, `"settings"`, …) to its root component:
///
/// ```ignore
/// impl DioxusMultiSurfaceApp for SyncApp {
///     fn mount_surface(ctx: SurfaceMountCtx) -> Element {
///         match ctx.surface_key() {
///             "controller" => rsx! { AppController {} },
///             "popover"    => rsx! { SyncPopoverView {} },
///             "settings"   => rsx! { SettingsView {} },
///             _            => rsx! { SyncPopoverView {} },
///         }
///     }
/// }
/// ```
pub trait DioxusMultiSurfaceApp: Sized + 'static {
    /// Renders the root `Element` for the surface described by `ctx`.
    fn mount_surface(ctx: SurfaceMountCtx) -> Element;

    /// Fallback `surface_key` when the host has not set `"surface_key"` yet (defaults to `""`).
    fn default_surface_key(_surface_id: SurfaceId) -> &'static str {
        ""
    }

    /// Optional intrinsic size override for `NV_IFACE_LAYOUT`.
    fn measure(surface: &mut DioxusSurface, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        crate::nv_app::default_measure_surface(surface, constraints)
    }

    /// Optional hit-test disposition override for `NV_IFACE_LAYOUT`.
    fn hit_test(
        surface: &mut DioxusSurface,
        _x: f32,
        _y: f32,
        _pointer_phase: u8,
    ) -> NvGestureDisposition {
        let _ = surface;
        NvGestureDisposition::Claim
    }
}

#[derive(Clone)]
struct SurfaceRouteSignals {
    surface_id: SurfaceId,
    surface_key: Signal<String>,
    initial_props: Signal<Vec<u8>>,
}

fn multi_surface_root<A: DioxusMultiSurfaceApp>() -> Element {
    let route = dioxus_core::consume_context::<SurfaceRouteSignals>();
    // Also reactively track `HostProps` when hosted inside `DioxusRuntimeApp` so `set_props`
    // updates to `"surface_key"` / `"initial_props"` automatically route without extra plumbing.
    let (key, props) = if let Some(host_props) = dioxus_core::try_consume_context::<HostProps>() {
        let key = host_props
            .get_str(SURFACE_KEY_PROP)
            .unwrap_or_else(|| route.surface_key.read().clone());
        let props = host_props
            .get_with(INITIAL_PROPS_PROP, |v| v.as_bytes().map(<[u8]>::to_vec))
            .flatten()
            .unwrap_or_else(|| route.initial_props.read().clone());
        (key, props)
    } else {
        (
            route.surface_key.read().clone(),
            route.initial_props.read().clone(),
        )
    };
    let ctx = SurfaceMountCtx::new(route.surface_id, key, props);
    A::mount_surface(ctx)
}

/// Builds a [`DioxusSurface`] routed by [`DioxusMultiSurfaceApp`] with an initial `surface_key`
/// and optional binary `initial_props`.
pub fn create_multi_surface<A: DioxusMultiSurfaceApp>(
    surface_id: SurfaceId,
    surface_key: impl Into<String>,
    initial_props: Vec<u8>,
) -> DioxusSurface {
    let key = surface_key.into();
    let mut surface = DioxusSurface::new(surface_id, multi_surface_root::<A>);
    surface.in_root_scope(|| {
        let signals = SurfaceRouteSignals {
            surface_id,
            surface_key: Signal::new_in_scope(key, ScopeId::ROOT),
            initial_props: Signal::new_in_scope(initial_props, ScopeId::ROOT),
        };
        dioxus_core::provide_context(signals);
    });
    surface
}

/// Builds an in-process zero-copy [`DioxusRuntimeApp`] routed by [`DioxusMultiSurfaceApp`].
pub fn create_multi_surface_runtime_app<A: DioxusMultiSurfaceApp>(
    surface_id: SurfaceId,
    surface_key: impl Into<String>,
    initial_props: Vec<u8>,
) -> DioxusRuntimeApp {
    DioxusRuntimeApp::new(create_multi_surface::<A>(
        surface_id,
        surface_key,
        initial_props,
    ))
}

/// [`nativeview_engine::NvApp`] wrapper for exporting a [`DioxusMultiSurfaceApp`] over
/// `nativeview_engine::export_nv_app!`, routing `surface_key` and `initial_props` received via
/// `NV_IFACE_COMPONENT::set_props` (including `RuntimeApi::attach_module`).
pub struct DioxusMultiSurfaceNvApp<A: DioxusMultiSurfaceApp> {
    surface: DioxusSurface,
    route: SurfaceRouteSignals,
    state_scratch: Vec<u8>,
    _app: PhantomData<fn() -> A>,
}

impl<A: DioxusMultiSurfaceApp> DioxusMultiSurfaceNvApp<A> {
    #[inline]
    pub fn surface(&self) -> &DioxusSurface {
        &self.surface
    }

    #[inline]
    pub fn surface_mut(&mut self) -> &mut DioxusSurface {
        &mut self.surface
    }
}

impl<A: DioxusMultiSurfaceApp> NvApp for DioxusMultiSurfaceNvApp<A> {
    fn create(surface_id: SurfaceId) -> Self {
        let default_key = A::default_surface_key(surface_id).to_owned();
        let mut surface = DioxusSurface::new(surface_id, multi_surface_root::<A>);
        let route = surface.in_root_scope(|| {
            let signals = SurfaceRouteSignals {
                surface_id,
                surface_key: Signal::new_in_scope(default_key, ScopeId::ROOT),
                initial_props: Signal::new_in_scope(Vec::new(), ScopeId::ROOT),
            };
            dioxus_core::provide_context(signals.clone());
            signals
        });
        Self {
            surface,
            route,
            state_scratch: Vec::new(),
            _app: PhantomData,
        }
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.surface.render_nv02_slice(frame_id)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.surface.dispatch_events(events)
    }

    fn take_close_request(&mut self) -> bool {
        self.surface.take_close_request()
    }

    fn take_unconsumed_key(&mut self) -> bool {
        self.surface.take_unconsumed_key()
    }

    fn poll_work(&mut self, waker: &std::task::Waker) -> bool {
        self.surface.poll_work(waker)
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        let mut changed = false;
        let mut route = self.route.clone();
        self.surface.in_root_scope(|| {
            for (k, v) in props.iter() {
                if k == SURFACE_KEY_PROP
                    && let Some(s) = v.as_str()
                    && *route.surface_key.peek() != s
                {
                    route.surface_key.set(s.to_owned());
                    changed = true;
                } else if k == INITIAL_PROPS_PROP
                    && let Some(bytes) = v.as_bytes()
                    && route.initial_props.peek().as_slice() != bytes
                {
                    route.initial_props.set(bytes.to_vec());
                    changed = true;
                }
            }
        });
        changed
    }

    fn measure(&mut self, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        A::measure(&mut self.surface, constraints)
    }

    fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NvGestureDisposition {
        A::hit_test(&mut self.surface, x, y, pointer_phase)
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        self.surface.apply_hot_patch(patch)
    }

    fn snapshot_state(&mut self) -> &[u8] {
        crate::nv_app::snapshot_surface_state(&self.surface, &mut self.state_scratch)
    }

    fn restore_state(&mut self, state: &[u8]) {
        if !state.is_empty() {
            let _ = self.surface.hydrate_signals(state);
        }
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.surface.bind_host(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.surface.dispatch_window_inset_events(batch).0
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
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
