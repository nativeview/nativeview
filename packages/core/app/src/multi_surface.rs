//! Multi-surface coordinator ([`MultiSurface`]) and route-keyed multi-surface adapters
//! ([`ReactiveMultiSurfaceApp`], [`SurfaceMountCtx`], [`ReactiveMultiSurfaceNvApp`]).
//!
//! [`MultiSurface`] manages multiple independent [`SurfaceId`] [`ReactiveRuntimeApp`] instances,
//! each owning its own [`crate::DirectEventBus`] (seeded from a shared retained-event cache so
//! direct event fan-out always runs inside each surface's [`nativeview_reactive::ReactiveRuntime`]),
//! cross-surface [`nativeview_reactive::SharedAtom`] / [`nativeview_reactive::SharedSignal`] sync,
//! per-surface `NvDirectHostEnv` binding, shared wake sink, and [`TraitKey`] / `SERVICE_WINDOW`
//! inset broadcasts.

use core::marker::PhantomData;
use core::task::Waker;

use nativeview_abi::{
    FrameId, HostServiceId, NvDirectHostEnv, NvGestureDisposition, NvHostCallbacks,
    NvIntrinsicSize, NvPropsRef, NvSizeConstraints, SurfaceId, ValidatedEvents,
    NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::{AppFrame, HotPatchMsg, NvApp, RuntimeApp, WakeCallback};
use nativeview_interop::traits::{TraitKey, TraitOverrides};
use nativeview_reactive::{
    batch, provide_context_in_scope, try_use_context, LocalSignal, ScopeId,
};
use nativeview_view::{AnyView, Match, ReactiveSurface, View};

use crate::host_bridge::HostProps;
use crate::runtime_app::ReactiveRuntimeApp;

/// Canonical prop name carrying the logical surface route key (matches
/// `nv_runtime::SURFACE_KEY_PROP`).
pub const SURFACE_KEY_PROP: &str = "surface_key";

/// Canonical prop name carrying opaque binary initial props (matches
/// `nv_runtime::INITIAL_PROPS_PROP`).
pub const INITIAL_PROPS_PROP: &str = "initial_props";

struct RetainedDirectEvent {
    service_id: HostServiceId,
    event_id: u32,
    payload: Vec<u8>,
}

/// Coordinator managing multiple [`SurfaceId`] [`ReactiveRuntimeApp`] instances with per-surface
/// [`crate::DirectEventBus`]es (seeded from a shared retained-event cache), per-surface
/// `NvDirectHostEnv` binding, shared wake sink, cross-surface `SharedAtom` / `SharedSignal`
/// polling, and broadcast [`TraitKey`] / host-event updates.
pub struct MultiSurface {
    surfaces: Vec<(SurfaceId, ReactiveRuntimeApp)>,
    retained_events: Vec<RetainedDirectEvent>,
    wake_sink: Option<WakeCallback>,
}

impl Default for MultiSurface {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiSurface {
    /// Creates an empty multi-surface coordinator with no managed surfaces.
    #[must_use]
    pub fn new() -> Self {
        Self {
            surfaces: Vec::new(),
            retained_events: Vec::new(),
            wake_sink: None,
        }
    }

    /// Total active direct-event subscribers across all managed surfaces.
    #[inline]
    pub fn direct_event_subscriber_count(&self) -> usize {
        self.surfaces
            .iter()
            .map(|(_, app)| app.direct_events().subscriber_count())
            .sum()
    }

    /// Number of retained direct-event snapshots cached for late-mounting surfaces.
    #[inline]
    pub fn retained_direct_event_count(&self) -> usize {
        self.retained_events.len()
    }

    /// Returns the number of currently registered surfaces.
    #[inline]
    pub fn len(&self) -> usize {
        self.surfaces.len()
    }

    /// Returns `true` if no surfaces are currently registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.surfaces.is_empty()
    }

    /// Returns `true` if a surface with `surface_id` is currently registered.
    #[inline]
    pub fn contains(&self, surface_id: SurfaceId) -> bool {
        self.surfaces.iter().any(|(id, _)| *id == surface_id)
    }

    /// Iterates over all registered [`SurfaceId`]s in insertion order.
    #[inline]
    pub fn surface_ids(&self) -> impl Iterator<Item = SurfaceId> + '_ {
        self.surfaces.iter().map(|(id, _)| *id)
    }

    /// Borrows the [`ReactiveRuntimeApp`] registered under `surface_id`, if present.
    #[inline]
    pub fn get(&self, surface_id: SurfaceId) -> Option<&ReactiveRuntimeApp> {
        self.surfaces
            .iter()
            .find(|(id, _)| *id == surface_id)
            .map(|(_, app)| app)
    }

    /// Mutably borrows the [`ReactiveRuntimeApp`] registered under `surface_id`, if present.
    #[inline]
    pub fn get_mut(&mut self, surface_id: SurfaceId) -> Option<&mut ReactiveRuntimeApp> {
        self.surfaces
            .iter_mut()
            .find(|(id, _)| *id == surface_id)
            .map(|(_, app)| app)
    }

    /// Creates and mounts a new [`ReactiveSurface`] for `surface_id`, dropping any prior surface
    /// with the same ID before constructing the replacement and binding retained events and the
    /// shared wake sink.
    pub fn add_view<V: View + 'static>(
        &mut self,
        surface_id: SurfaceId,
        root: impl FnOnce() -> V + 'static,
    ) -> &mut ReactiveRuntimeApp {
        if let Some(old) = self.remove_surface(surface_id) {
            drop(old);
        }
        self.insert_surface(ReactiveSurface::new(surface_id, root))
    }

    /// Inserts an existing [`ReactiveSurface`] into this coordinator, removing and dropping any
    /// prior entry with the same [`SurfaceId`] before constructing and binding the replacement.
    pub fn insert_surface(&mut self, surface: ReactiveSurface) -> &mut ReactiveRuntimeApp {
        let surface_id = surface.surface_id();
        if let Some(old) = self.remove_surface(surface_id) {
            drop(old);
        }
        let app = ReactiveRuntimeApp::new(surface);
        for entry in &self.retained_events {
            app.direct_events()
                .seed_retained(entry.service_id, entry.event_id, &entry.payload);
        }
        if let Some(ref sink) = self.wake_sink {
            app.set_wake_sink(sink.clone());
        }
        self.surfaces.push((surface_id, app));
        let last = self.surfaces.len() - 1;
        &mut self.surfaces[last].1
    }

    /// Removes and returns the [`ReactiveRuntimeApp`] for `surface_id`, leaving sibling surfaces
    /// and their shared [`crate::DirectEventBus`] subscriptions intact.
    pub fn remove_surface(&mut self, surface_id: SurfaceId) -> Option<ReactiveRuntimeApp> {
        let pos = self.surfaces.iter().position(|(id, _)| *id == surface_id)?;
        Some(self.surfaces.remove(pos).1)
    }

    /// Installs a shared [`WakeCallback`] on all existing and future managed surfaces.
    pub fn set_wake_sink(&mut self, cb: WakeCallback) {
        for (_, app) in &self.surfaces {
            app.set_wake_sink(cb.clone());
        }
        self.wake_sink = Some(cb);
    }

    /// Clears the shared wake sink across all managed surfaces.
    pub fn clear_wake_sink(&mut self) {
        self.wake_sink = None;
        for (_, app) in &self.surfaces {
            app.clear_wake_sink();
        }
    }

    /// Polls async tasks and `SharedAtomBridge` dirty flags across every managed surface.
    pub fn poll_all(&mut self, waker: &Waker) -> bool {
        let mut any_ready = false;
        for (_, app) in &mut self.surfaces {
            any_ready |= app.poll_work(waker);
        }
        any_ready
    }

    /// Renders/reconciles every managed surface for `frame_id`. Returns the count of surfaces that
    /// produced non-empty [`AppFrame::Direct`] changes.
    pub fn reconcile_all(&mut self, frame_id: FrameId) -> usize {
        let mut changed = 0usize;
        for (_, app) in &mut self.surfaces {
            if !matches!(app.render_frame(frame_id), AppFrame::Clean) {
                changed += 1;
            }
        }
        changed
    }

    /// Broadcasts a single [`TraitKey`] update across every managed surface. Returns the number of
    /// surfaces whose trait value changed.
    pub fn set_trait_all<K: TraitKey>(&mut self, value: K::Value) -> usize
    where
        K::Value: Clone,
    {
        let mut changed = 0usize;
        for (_, app) in &mut self.surfaces {
            let traits = app.traits().clone();
            let v = value.clone();
            if app.surface().run_in_runtime(|| traits.set::<K>(v)) {
                changed += 1;
            }
        }
        changed
    }

    /// Applies [`TraitOverrides`] across every managed surface.
    pub fn apply_trait_overrides_all(&mut self, overrides: &TraitOverrides) {
        for (_, app) in &mut self.surfaces {
            let traits = app.traits().clone();
            app.surface()
                .run_in_runtime(|| traits.apply_overrides(overrides));
        }
    }

    /// Broadcasts a canonical `NVHB` v1 host event batch (window insets) across all surfaces.
    pub fn dispatch_host_events_all(&mut self, batch: &[u8]) -> bool {
        let mut any_changed = false;
        for (_, app) in &mut self.surfaces {
            any_changed |= app.dispatch_host_events(batch);
        }
        any_changed
    }

    /// Binds or unbinds `NV_IFACE_DIRECT_HOST = 6` for a single managed surface.
    ///
    /// Verifies `env.surface.surface_id == surface_id` when `env` is `Some`; returns `false`
    /// without mutating if the surface is missing or the token's `surface_id` does not match.
    #[must_use]
    pub fn bind_direct_host(
        &mut self,
        surface_id: SurfaceId,
        env: Option<NvDirectHostEnv>,
    ) -> bool {
        if let Some(e) = env
            && e.surface.surface_id != surface_id
        {
            return false;
        }
        let Some(app) = self.get_mut(surface_id) else {
            return false;
        };
        app.bind_direct_host(env);
        true
    }

    /// Unbinds `NV_IFACE_DIRECT_HOST = 6` across all managed surfaces and clears the shared
    /// retained direct-event cache.
    pub fn unbind_direct_host_all(&mut self) {
        self.retained_events.clear();
        for (_, app) in &mut self.surfaces {
            app.bind_direct_host(None);
        }
    }

    /// Fans out one Direct-FFI push event through every managed surface's own
    /// [`ReactiveRuntimeApp::dispatch_direct_event`] (entering each surface's `ReactiveRuntime`
    /// and `ScopeId::ROOT`), updating the shared retained cache when
    /// [`NV_DIRECT_EVENT_FLAG_RETAINED`] is set.
    pub fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        if (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0 {
            if let Some(entry) = self
                .retained_events
                .iter_mut()
                .find(|e| e.service_id == service_id && e.event_id == event_id)
            {
                entry.payload.clear();
                entry.payload.extend_from_slice(payload);
            } else {
                self.retained_events.push(RetainedDirectEvent {
                    service_id,
                    event_id,
                    payload: payload.to_vec(),
                });
            }
        }
        let mut any_delivered = false;
        for (_, app) in &mut self.surfaces {
            any_delivered |= app.dispatch_direct_event(service_id, event_id, flags, payload);
        }
        any_delivered
    }
}

impl Drop for MultiSurface {
    fn drop(&mut self) {
        self.surfaces.clear();
        self.retained_events.clear();
    }
}

/// Context handed to [`ReactiveMultiSurfaceApp::mount_surface`] describing which surface is being
/// rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceMountCtx {
    surface_id: SurfaceId,
    surface_key: String,
    initial_props: Vec<u8>,
}

impl SurfaceMountCtx {
    /// Creates a mount context for `surface_id` with its route `surface_key` and `initial_props`.
    #[must_use]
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

    /// Returns the target [`SurfaceId`] being mounted.
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Returns the route key identifying which view to mount on this surface.
    #[inline]
    pub fn surface_key(&self) -> &str {
        &self.surface_key
    }

    /// Returns the initial binary `NvBinValue` props payload passed by the host.
    #[inline]
    pub fn initial_props(&self) -> &[u8] {
        &self.initial_props
    }
}

/// Route-keyed multi-surface reactive application trait.
pub trait ReactiveMultiSurfaceApp: Sized + 'static {
    /// Builds the root [`AnyView`] for the surface described by `ctx`.
    fn mount_surface(ctx: SurfaceMountCtx) -> AnyView;

    /// Fallback `surface_key` when the host has not set `"surface_key"` yet.
    fn default_surface_key(_surface_id: SurfaceId) -> &'static str {
        ""
    }

    /// Optional intrinsic size override for `NV_IFACE_LAYOUT`.
    fn measure(
        _surface: &mut ReactiveSurface,
        constraints: NvSizeConstraints,
    ) -> NvIntrinsicSize {
        nativeview_engine::default_measure_constraints(constraints)
    }

    /// Optional hit-test disposition override for `NV_IFACE_LAYOUT`.
    fn hit_test(
        _surface: &mut ReactiveSurface,
        _x: f32,
        _y: f32,
        _pointer_phase: u8,
    ) -> NvGestureDisposition {
        NvGestureDisposition::Claim
    }

    /// Registers the app's own frame tick hooks on `surface`'s runtime (e.g.
    /// `nativeview_motion::install_tick_hooks` with the surface's `MotionValues`), inside the
    /// surface's reactive runtime; see `NvApp::install_tick_hooks`.
    fn install_tick_hooks(_surface: &mut ReactiveSurface, _hooks: &mut nativeview_engine::TickHookRegistrar<'_>) {}
}

#[derive(Clone, Copy)]
struct SurfaceRouteSignals {
    surface_id: SurfaceId,
    surface_key: LocalSignal<String>,
    initial_props: LocalSignal<Vec<u8>>,
}

fn multi_surface_root<A: ReactiveMultiSurfaceApp>() -> impl View {
    let route = try_use_context::<SurfaceRouteSignals>();
    let host_props = try_use_context::<HostProps>();
    Match::new(
        move || {
            let surface_id = route.map_or(SurfaceId::ROOT, |r| r.surface_id);
            let fallback_key = || route.map_or_else(String::new, |r| r.surface_key.get());
            let fallback_props = || route.map_or_else(Vec::new, |r| r.initial_props.get());
            if let Some(ref host_props) = host_props {
                let key = host_props
                    .get_str(SURFACE_KEY_PROP)
                    .unwrap_or_else(fallback_key);
                let props = host_props
                    .get_bytes_with(INITIAL_PROPS_PROP, <[u8]>::to_vec)
                    .unwrap_or_else(fallback_props);
                SurfaceMountCtx::new(surface_id, key, props)
            } else {
                SurfaceMountCtx::new(surface_id, fallback_key(), fallback_props())
            }
        },
        |ctx: &SurfaceMountCtx| A::mount_surface(ctx.clone()),
    )
}

/// Builds an in-process zero-copy [`ReactiveRuntimeApp`] routed by [`ReactiveMultiSurfaceApp`].
#[must_use]
pub fn create_multi_surface<A: ReactiveMultiSurfaceApp>(
    surface_id: SurfaceId,
    surface_key: impl Into<String>,
    initial_props: Vec<u8>,
) -> ReactiveRuntimeApp {
    let key = surface_key.into();
    let app = ReactiveRuntimeApp::from_view(surface_id, multi_surface_root::<A>);
    app.surface().run_in_runtime(|| {
        let signals = SurfaceRouteSignals {
            surface_id,
            surface_key: LocalSignal::new_in_scope(ScopeId::ROOT, key),
            initial_props: LocalSignal::new_in_scope(ScopeId::ROOT, initial_props),
        };
        provide_context_in_scope(ScopeId::ROOT, signals);
    });
    app
}

/// [`nativeview_engine::NvApp`] wrapper for exporting a [`ReactiveMultiSurfaceApp`] over
/// `nativeview_engine::export_nv_app!`, routing `surface_key` and `initial_props` received via
/// `NV_IFACE_COMPONENT::set_props`.
pub struct ReactiveMultiSurfaceNvApp<A: ReactiveMultiSurfaceApp> {
    inner: ReactiveRuntimeApp,
    route: SurfaceRouteSignals,
    _app: PhantomData<fn() -> A>,
}

impl<A: ReactiveMultiSurfaceApp> ReactiveMultiSurfaceNvApp<A> {
    /// Borrows the underlying [`ReactiveRuntimeApp`].
    #[inline]
    pub fn runtime_app(&self) -> &ReactiveRuntimeApp {
        &self.inner
    }

    /// Borrows the underlying [`ReactiveSurface`].
    #[inline]
    pub fn surface(&self) -> &ReactiveSurface {
        self.inner.surface()
    }

    /// Mutably borrows the underlying [`ReactiveSurface`].
    #[inline]
    pub fn surface_mut(&mut self) -> &mut ReactiveSurface {
        self.inner.surface_mut()
    }
}

impl<A: ReactiveMultiSurfaceApp> NvApp for ReactiveMultiSurfaceNvApp<A> {
    fn create(surface_id: SurfaceId) -> Self {
        let default_key = A::default_surface_key(surface_id).to_owned();
        let inner = ReactiveRuntimeApp::from_view(surface_id, multi_surface_root::<A>);
        let route = inner.surface().run_in_runtime(|| {
            let signals = SurfaceRouteSignals {
                surface_id,
                surface_key: LocalSignal::new_in_scope(ScopeId::ROOT, default_key),
                initial_props: LocalSignal::new_in_scope(ScopeId::ROOT, Vec::new()),
            };
            provide_context_in_scope(ScopeId::ROOT, signals);
            signals
        });
        Self {
            inner,
            route,
            _app: PhantomData,
        }
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.inner.clear_internal_wake_pending();
        self.inner.surface_mut().render_nv02_slice(frame_id)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.inner.dispatch_events(events)
    }

    fn take_close_request(&mut self) -> bool {
        self.inner.take_close_request()
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        self.inner.take_key_outcome()
    }

    fn take_default_prevented(&mut self) -> bool {
        self.inner.take_default_prevented()
    }

    fn set_gesture_settings(&mut self, settings: nativeview_abi::NvGestureSettings) {
        self.inner.set_gesture_settings(settings);
    }

    fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
    ) {
        self.inner.drain_pointer_capture_requests(sink);
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.inner.tick(now_ms)
    }

    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        self.inner.tick_demand(now_ms)
    }

    fn notify_memory_pressure(&mut self, level: nativeview_abi::MemoryPressureLevel) {
        self.inner.surface_mut().notify_memory_pressure(level);
    }

    fn set_host_text_measurer(&mut self, measurer: Option<nativeview_engine::HostTextMeasurer>) {
        self.inner.set_host_text_measurer(measurer);
    }

    fn install_tick_hooks(&mut self, hooks: &mut nativeview_engine::TickHookRegistrar<'_>) {
        let _enter = self.inner.surface().runtime().enter();
        A::install_tick_hooks(self.inner.surface_mut(), hooks);
    }

    fn poll_work(&mut self, waker: &Waker) -> bool {
        self.inner.poll_work(waker)
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        let route = self.route;
        let host_props = self.inner.host_props().clone();
        self.inner.surface().run_in_runtime(|| {
            batch(|| {
                let host_changed = host_props.replace_from_props(props);
                let mut route_changed = false;
                for (k, v) in props.iter() {
                    if k == SURFACE_KEY_PROP
                        && let Some(s) = v.as_str()
                        && route.surface_key.with_untracked(|cur| cur.as_str() != s)
                    {
                        route.surface_key.set(s.to_owned());
                        route_changed = true;
                    } else if k == INITIAL_PROPS_PROP
                        && let Some(bytes) = v.as_bytes()
                        && route.initial_props.with_untracked(|cur| cur.as_slice() != bytes)
                    {
                        route.initial_props.set(bytes.to_vec());
                        route_changed = true;
                    }
                }
                host_changed || route_changed
            })
        })
    }

    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        self.inner
            .drain_emitted_events()
            .unwrap_or(ValidatedEvents::EMPTY)
    }

    fn measure(&mut self, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        let _enter = self.inner.surface().runtime().enter();
        A::measure(self.inner.surface_mut(), constraints)
    }

    fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NvGestureDisposition {
        let _enter = self.inner.surface().runtime().enter();
        A::hit_test(self.inner.surface_mut(), x, y, pointer_phase)
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        self.inner.apply_hot_patch(patch).unwrap_or(false)
    }

    fn snapshot_state(&mut self) -> &[u8] {
        self.inner.snapshot_state().unwrap_or(&[])
    }

    fn restore_state(&mut self, state: &[u8]) {
        let _ = self.inner.restore_state(state);
    }

    fn inspect(&self, query: &[u8]) -> Vec<u8> {
        self.inner.inspect(query)
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.inner.bind_host(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.inner.dispatch_host_events(batch)
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        self.inner.bind_direct_host(env);
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.inner
            .dispatch_direct_completion(local_req_id, status, payload)
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.inner
            .dispatch_direct_event(service_id, event_id, flags, payload)
    }

    fn set_color_scheme(&mut self, scheme: nativeview_abi::ColorScheme) -> bool {
        self.inner.set_color_scheme(scheme)
    }

    fn set_scale_factor(&mut self, dpr: f32) -> bool {
        self.inner.set_scale_factor(dpr)
    }
}
