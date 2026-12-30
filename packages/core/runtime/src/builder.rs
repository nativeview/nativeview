//! [`RuntimeBuilder`], [`RuntimeError`], and platform-safe monotonic timer for
//! [`SurfaceRuntime`].

use std::cell::UnsafeCell;
use std::fmt;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use nativeview_abi::{
    EventBatchBuf, FrameId, NvHostEventBatchBuilder, NvRuntimeMetrics, NvRuntimeStatus,
    NvSceneView,
    SurfaceId, SurfaceToken, NV_RUNTIME_SCHEMA_HASH,
};
use nativeview_tables::tables::{core_realization_order, register_core_tables};
use nativeview_engine::drag::DragPayloadContributor;
use nativeview_engine::ext::frame::{FrameTickRegistry, TickPriority};
use nativeview_engine::ext::input::{InputKinds, InputPriority};
use nativeview_engine::Viewport;
use nativeview_interop::traits::{PlatformOs, PointerKind};
use nativeview_layout::{
    DynLayoutEngine, FocusTraversalPolicy, LaidOutScene, LeafHitTestHook, LeafMeasureHook,
    GestureEngine, ScrollPhysicsEngine, TaffyStoreLayout, TextMeasurer,
};
use nativeview_resources::MemoryPressureHub;
use nativeview_store::wire::WireDecoder;
use nativeview_store::{ChangeSet, NodeStore, RealizationOrder, TableSlot};

use crate::app::{FrameTickHook, RuntimeApp};
use crate::delta::SceneDelta;
use crate::direct::{DirectDrainScratch, DirectSurfaceBinding};
use crate::hooks::IntrinsicSizeNotifier;
use crate::host_router::RuntimeHostRouter;
use crate::input::{
    RuntimeDefaultAction, RuntimeDefaultActionChain, RuntimeInputInterceptor,
    RuntimeInterceptorChain,
};
use crate::lock::SceneLock;
use crate::state::{PublishedResources, RuntimeInner, SurfaceState};
use crate::surface::SurfaceRuntime;
use crate::wake::WakeBridge;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Timer(std::time::Instant);

#[cfg(not(target_arch = "wasm32"))]
impl Timer {
    #[inline]
    pub(crate) fn start() -> Self {
        Self(std::time::Instant::now())
    }

    #[inline]
    pub(crate) fn elapsed_us(&self) -> u64 {
        self.0.elapsed().as_micros() as u64
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct Timer;

#[cfg(target_arch = "wasm32")]
impl Timer {
    #[inline]
    pub(crate) fn start() -> Self {
        Self
    }

    #[inline]
    pub(crate) fn elapsed_us(&self) -> u64 {
        0
    }
}

/// Error returned by [`SurfaceRuntime`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    /// A host still holds an active `scene_acquire` read lock or concurrent hit-test lock.
    SceneBusy,
    /// Invalid binary `NV02` wire frame payload.
    WireDecode(String),
    /// Transport or runtime I/O failure (e.g. pairing client spawn/connect failure).
    Io(String),
    /// Invalid argument or owner-thread contract violation.
    InvalidArg(&'static str),
    /// Feature or capability not compiled into this build (e.g. wire pairing disabled).
    Unsupported(&'static str),
    /// Target node was missing, stale, or not scrollable.
    NotFound(&'static str),
    /// A previous mutating operation panicked and invalidated the surface state.
    Poisoned,
}

impl RuntimeError {
    /// Maps this error variant to its wire-stable [`NvRuntimeStatus`] C ABI status code.
    pub const fn status(&self) -> NvRuntimeStatus {
        match self {
            Self::SceneBusy => NvRuntimeStatus::Busy,
            Self::WireDecode(_) | Self::Io(_) => NvRuntimeStatus::Io,
            Self::InvalidArg(_) => NvRuntimeStatus::InvalidArg,
            Self::Unsupported(_) => NvRuntimeStatus::Unsupported,
            Self::NotFound(_) => NvRuntimeStatus::NotFound,
            Self::Poisoned => NvRuntimeStatus::Panic,
        }
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SceneBusy => {
                f.write_str("runtime scene is busy (held by an active reader or writer)")
            }
            Self::WireDecode(msg) => write!(f, "NV02 wire decode failed: {msg}"),
            Self::Io(msg) => write!(f, "runtime I/O error: {msg}"),
            Self::InvalidArg(msg) => write!(f, "invalid runtime argument: {msg}"),
            Self::Unsupported(msg) => write!(f, "unsupported runtime operation: {msg}"),
            Self::NotFound(msg) => write!(f, "runtime target not found: {msg}"),
            Self::Poisoned => f.write_str("runtime surface was poisoned by a prior panic"),
        }
    }
}

impl std::error::Error for RuntimeError {}

enum GestureEngineOption {
    Default,
    Custom(Box<dyn GestureEngine>),
    Disabled,
}

/// Builder for configuring a [`SurfaceRuntime`] with a custom layout engine, text measurer,
/// realization order, frame-tick hooks, and initial app.
pub struct RuntimeBuilder {
    surface_id: SurfaceId,
    viewport: Viewport,
    headless: bool,
    overlay_scrollbars: bool,
    layout: Option<DynLayoutEngine>,
    text_measurer: Option<Arc<dyn TextMeasurer>>,
    realization: Option<RealizationOrder>,
    app: Option<Box<dyn RuntimeApp>>,
    tick_hooks: Vec<(TickPriority, Box<dyn FrameTickHook>)>,
    focus_traversal_policy: Option<Box<dyn FocusTraversalPolicy>>,
    scroll_physics: Option<Box<dyn ScrollPhysicsEngine>>,
    gesture_engine: GestureEngineOption,
    input_interceptors: RuntimeInterceptorChain,
    default_actions: RuntimeDefaultActionChain,
    memory_pressure_hub: Option<Arc<MemoryPressureHub>>,
    direct_event_hub: Option<Arc<crate::direct::DirectEventHub>>,
    measure_hooks: Vec<(TableSlot, Arc<dyn LeafMeasureHook>)>,
    drag_contributors: Vec<(TableSlot, Arc<dyn DragPayloadContributor>)>,
    hit_test_hooks: Vec<(TableSlot, Arc<dyn LeafHitTestHook>)>,
}

impl Default for RuntimeBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl RuntimeBuilder {
    /// Creates a default [`RuntimeBuilder`] targeting [`SurfaceId::ROOT`].
    pub fn new() -> Self {
        Self {
            surface_id: SurfaceId::ROOT,
            viewport: Viewport::default(),
            headless: false,
            overlay_scrollbars: false,
            layout: None,
            text_measurer: None,
            realization: None,
            app: None,
            tick_hooks: Vec::new(),
            focus_traversal_policy: None,
            scroll_physics: None,
            gesture_engine: GestureEngineOption::Default,
            input_interceptors: RuntimeInterceptorChain::new(),
            default_actions: RuntimeDefaultActionChain::new(),
            memory_pressure_hub: None,
            direct_event_hub: None,
            measure_hooks: Vec::new(),
            drag_contributors: Vec::new(),
            hit_test_hooks: Vec::new(),
        }
    }

    /// Configures this runtime as a `SurfacePresentation::Headless` controller surface: skips
    /// `LaidOutScene` / Taffy layout engine allocation and scene publication while still running
    /// app logic, host/direct events, wakes, and atomic module reloads.
    pub fn headless(mut self, headless: bool) -> Self {
        self.headless = headless;
        self
    }

    /// Enables core pointer-stage overlay scrollbar thumb drag and track-jump handling
    /// (used by self-drawing hosts such as Windows D2D via `NV_RUNTIME_FLAG_OVERLAY_SCROLLBARS`).
    pub fn overlay_scrollbars(mut self, enabled: bool) -> Self {
        self.overlay_scrollbars = enabled;
        self
    }

    /// Sets the [`SurfaceId`] owned by the resulting [`SurfaceRuntime`].
    pub fn surface_id(mut self, id: SurfaceId) -> Self {
        self.surface_id = id;
        self
    }

    /// Sets the initial [`Viewport`] dimensions and scale factor.
    pub fn viewport(mut self, viewport: Viewport) -> Self {
        self.viewport = viewport;
        self
    }

    /// Supplies a custom [`DynLayoutEngine`] (defaults to `TaffyStoreLayout`).
    pub fn layout(mut self, engine: DynLayoutEngine) -> Self {
        self.layout = Some(engine);
        self
    }

    /// Supplies a custom [`TextMeasurer`] for intrinsic text sizing.
    pub fn text_measurer(mut self, measurer: Arc<dyn TextMeasurer>) -> Self {
        self.text_measurer = Some(measurer);
        self
    }

    /// Overrides the [`RealizationOrder`] used when publishing scene nodes.
    pub fn realization_order(mut self, order: RealizationOrder) -> Self {
        self.realization = Some(order);
        self
    }

    /// Attaches an initial [`RuntimeApp`] to mount on build.
    pub fn app(mut self, app: Box<dyn RuntimeApp>) -> Self {
        self.app = Some(app);
        self
    }

    /// Registers a [`FrameTickHook`] at [`TickPriority::NORMAL`].
    pub fn tick_hook(mut self, hook: Box<dyn FrameTickHook>) -> Self {
        self.tick_hooks.push((TickPriority::NORMAL, hook));
        self
    }

    /// Registers a [`FrameTickHook`] at the specified [`TickPriority`].
    pub fn tick_hook_with_priority(
        mut self,
        priority: TickPriority,
        hook: Box<dyn FrameTickHook>,
    ) -> Self {
        self.tick_hooks.push((priority, hook));
        self
    }

    /// Overrides the [`FocusTraversalPolicy`] used for keyboard and spatial focus movement.
    pub fn focus_traversal_policy(mut self, policy: Box<dyn FocusTraversalPolicy>) -> Self {
        self.focus_traversal_policy = Some(policy);
        self
    }

    /// Installs a custom [`ScrollPhysicsEngine`] for momentum and overscroll stepping.
    pub fn scroll_physics(mut self, engine: Box<dyn ScrollPhysicsEngine>) -> Self {
        self.scroll_physics = Some(engine);
        self
    }

    /// Installs a [`GestureEngine`] fed every raw pointer and trackpad sample (ignored by headless
    /// runtimes, which have no scene). By default, non-headless runtimes install
    /// [`crate::DefaultGestureEngine`] (or the factory registered via
    /// [`crate::register_default_gesture_engine`]).
    pub fn gesture_engine(mut self, engine: Box<dyn GestureEngine>) -> Self {
        self.gesture_engine = GestureEngineOption::Custom(engine);
        self
    }

    /// Opts out of installing the default [`GestureEngine`] on this runtime (useful for low-level
    /// pointer/scroll tests that explicitly want no Stage 2 gesture engine).
    pub fn without_gesture_engine(mut self) -> Self {
        self.gesture_engine = GestureEngineOption::Disabled;
        self
    }

    /// Registers a [`RuntimeInputInterceptor`] for `kinds` at [`InputPriority::NORMAL`].
    pub fn input_interceptor(
        mut self,
        kinds: InputKinds,
        interceptor: Box<RuntimeInputInterceptor>,
    ) -> Self {
        self.input_interceptors.push(kinds, interceptor);
        self
    }

    /// Registers a [`RuntimeInputInterceptor`] for `kinds` at the specified [`InputPriority`].
    pub fn input_interceptor_with_priority(
        mut self,
        kinds: InputKinds,
        priority: InputPriority,
        interceptor: Box<RuntimeInputInterceptor>,
    ) -> Self {
        self.input_interceptors
            .push_with_priority(kinds, priority, interceptor);
        self
    }

    /// Registers a [`RuntimeDefaultAction`] handler for `kinds` at [`InputPriority::NORMAL`].
    pub fn default_action(
        mut self,
        kinds: InputKinds,
        action: Box<RuntimeDefaultAction>,
    ) -> Self {
        self.default_actions.push(kinds, action);
        self
    }

    /// Registers a [`RuntimeDefaultAction`] handler for `kinds` at the specified [`InputPriority`].
    pub fn default_action_with_priority(
        mut self,
        kinds: InputKinds,
        priority: InputPriority,
        action: Box<RuntimeDefaultAction>,
    ) -> Self {
        self.default_actions
            .push_with_priority(kinds, priority, action);
        self
    }

    /// Overrides the [`MemoryPressureHub`] bound to this surface (defaults to
    /// [`MemoryPressureHub::global`]). Useful for isolated multi-tenant hosts and tests.
    pub fn memory_pressure_hub(mut self, hub: Arc<MemoryPressureHub>) -> Self {
        self.memory_pressure_hub = Some(hub);
        self
    }

    /// Injects an isolated [`crate::DirectEventHub`] instead of the process-global hub (useful
    /// for parallel tests and isolated multi-tenant runtimes).
    pub fn direct_event_hub(mut self, hub: Arc<crate::direct::DirectEventHub>) -> Self {
        self.direct_event_hub = Some(hub);
        self
    }

    /// Registers an intrinsic [`LeafMeasureHook`] for nodes carrying `slot`.
    pub fn register_measure_hook(
        mut self,
        slot: TableSlot,
        hook: Arc<dyn LeafMeasureHook>,
    ) -> Self {
        self.measure_hooks.push((slot, hook));
        self
    }

    /// Registers a [`DragPayloadContributor`] for nodes carrying `slot`.
    pub fn register_drag_contributor(
        mut self,
        slot: TableSlot,
        contributor: Arc<dyn DragPayloadContributor>,
    ) -> Self {
        self.drag_contributors.push((slot, contributor));
        self
    }

    /// Registers a [`LeafHitTestHook`] for nodes carrying `slot`.
    pub fn register_hit_test_hook(
        mut self,
        slot: TableSlot,
        hook: Arc<dyn LeafHitTestHook>,
    ) -> Self {
        self.hit_test_hooks.push((slot, hook));
        self
    }

    /// Builds and initializes the configured [`SurfaceRuntime`] on the current owner thread.
    pub fn build(self) -> SurfaceRuntime {
        register_core_tables();
        let mut scene = if self.headless {
            None
        } else {
            let layout: DynLayoutEngine = self
                .layout
                .unwrap_or_else(|| Box::new(TaffyStoreLayout::new()));
            let mut s = match self.text_measurer {
                Some(m) => LaidOutScene::with_text_measurer(layout, m),
                None => LaidOutScene::new(layout),
            };
            s.set_viewport(self.viewport);
            // The app's `PointerKind` trait starts from the same rule.
            let mut media = s.media_env();
            media.coarse_pointer = PointerKind::primary_of(PlatformOs::runtime()) == PointerKind::Coarse;
            let _ = s.set_media_env(media);
            s.set_overlay_scrollbars(self.overlay_scrollbars);
            if let Some(policy) = self.focus_traversal_policy {
                s.set_focus_traversal_policy(policy);
            }
            if let Some(physics) = self.scroll_physics {
                s.set_scroll_physics(physics);
            }
            match self.gesture_engine {
                GestureEngineOption::Default => {
                    s.set_gesture_engine(crate::input::create_default_gesture_engine());
                }
                GestureEngineOption::Custom(engine) => {
                    s.set_gesture_engine(engine);
                }
                GestureEngineOption::Disabled => {}
            }
            for (slot, hook) in self.measure_hooks {
                s.register_measure_hook(slot, hook);
            }
            for (slot, contributor) in self.drag_contributors {
                s.register_drag_contributor(slot, contributor);
            }
            for (slot, hook) in self.hit_test_hooks {
                s.register_hit_test_hook(slot, hook);
            }
            Some(s)
        };

        let realization_order = self.realization.unwrap_or_else(core_realization_order);
        let mut replica_store = NodeStore::replica();
        replica_store.set_realization_order(realization_order.clone());

        let wake = Arc::new(WakeBridge::new());
        let direct_event_hub = self
            .direct_event_hub
            .unwrap_or_else(|| Arc::clone(crate::direct::DirectEventHub::global_arc()));
        let host_router = RuntimeHostRouter::new(Arc::clone(&wake), Arc::clone(&direct_event_hub));
        if let Some(ref mut s) = scene {
            let _ = s.set_display_corners(host_router.window_state().display_corners());
        }
        // Unwind guard ensures `app` is unbound and dropped BEFORE `host_binding` if either
        // `bind_host` or `install_wake_bridge` panics during `build()`.
        let mut init_guard = crate::direct::AttachAppGuard {
            host_binding: None,
            direct_binding: None,
            app: self.app,
            router: &host_router,
        };
        let mut active_host_owner_tag = 0u64;
        let mut direct_reload_gen = 0u32;
        if let Some(ref mut a) = init_guard.app {
            let binding = host_router.new_owner_binding();
            active_host_owner_tag = binding.owner_tag();
            let callbacks = binding.callbacks();
            init_guard.host_binding = Some(binding);
            direct_reload_gen = crate::direct::next_global_reload_gen();
            let token = SurfaceToken::new(self.surface_id, direct_reload_gen);
            let (direct, seeded) = DirectSurfaceBinding::new_with_hub(
                token,
                Arc::clone(&wake),
                Arc::clone(&direct_event_hub),
            );
            let direct_env = direct.env();
            init_guard.direct_binding = Some(direct);
            a.bind_host(Some(callbacks));
            a.bind_direct_host(Some(direct_env));
            a.set_gesture_settings(nativeview_abi::NvGestureSettings::DEFAULT);
            if let Some(ref s) = scene {
                a.set_host_text_measurer(Some(nativeview_engine::HostTextMeasurer::new(
                    Arc::clone(s.text_measurer()),
                )));
            }
            if a.install_wake_bridge(Arc::clone(&wake)) || seeded > 0 {
                wake.trigger();
            }
        }
        let app = init_guard.app.take();
        let host_binding = init_guard.host_binding.take();
        let direct_binding = init_guard.direct_binding.take();
        drop(init_guard);
        let layout_engine_name = scene
            .as_ref()
            .map_or("headless", LaidOutScene::layout_engine_name);
        // Even the never-published first view carries every scene fact (boxed: the pointers
        // survive moving the runtime).
        let mut published_facts = crate::scene_facts::PublishedFacts::new();
        let (facts, fact_count) = published_facts.publish(None, None, 0);

        let wake_cb: Arc<dyn Fn() + Send + Sync> = {
            let wake_ref = Arc::clone(&wake);
            Arc::new(move || wake_ref.trigger())
        };
        let tick_hooks = FrameTickRegistry::from_entries_with_on_wake(self.tick_hooks, wake_cb);
        let frame_waker = tick_hooks.waker();

        let memory_pressure = self
            .memory_pressure_hub
            .unwrap_or_else(|| Arc::clone(MemoryPressureHub::global()));
        let memory_pressure_sink = Arc::new(
            crate::control_block::SurfaceMemoryPressureSink::new(Arc::clone(&wake)),
        );
        let memory_pressure_reg = memory_pressure.register_scoped(Arc::clone(&memory_pressure_sink)
            as Arc<dyn nativeview_resources::MemoryTrimParticipant>);

        let runtime = SurfaceRuntime {
            core: Arc::new(crate::control_block::SurfaceRuntimeCore {
                surface_id: self.surface_id,
                lock: SceneLock::new(),
                wake,
                frame_waker,
                intrinsic_size: IntrinsicSizeNotifier::new(),
                host_router,
                memory_pressure,
                memory_pressure_sink,
                _memory_pressure_reg: memory_pressure_reg,
                pair_connected: Arc::new(AtomicBool::new(false)),
                #[cfg(not(target_arch = "wasm32"))]
                owner_thread: std::thread::current().id(),
                #[cfg(not(target_arch = "wasm32"))]
                started_at: std::time::Instant::now(),
                #[cfg(target_arch = "wasm32")]
                legacy_now_ms: std::sync::atomic::AtomicU64::new(0),
                poisoned: AtomicBool::new(false),
                destroyed: AtomicBool::new(false),
                owner_torn_down: AtomicBool::new(false),
                cached_surface_token: std::sync::atomic::AtomicU64::new(
                    direct_binding
                        .as_ref()
                        .map_or(nativeview_abi::SurfaceToken::NULL.to_u64(), |b| b.token().to_u64()),
                ),
                paragraph_hooks: crate::c_api::paragraph_hooks::HostParagraphHookState::default(),
                inner: UnsafeCell::new(RuntimeInner {
                app,
                app_tick_hooks: Vec::new(),
                host_binding,
                direct_binding,
                module_attachment: None,
                pair: None,
                replica_store,
                state: SurfaceState {
                    headless: self.headless,
                    pointer_scratch: nativeview_abi::EventBatchBuf::new(),
                    gesture_scratch: nativeview_abi::EventBatchBuf::new(),
                    layout_event_scratch: nativeview_abi::EventBatchBuf::new(),
                    gesture: nativeview_abi::runtime::NvGestureSettings::DEFAULT,
                    frame_id: FrameId::ZERO,
                    scene_epoch: 0,
                    layout_engine_name,
                    realization_order,
                    wire_decoder: WireDecoder::default(),
                    has_replica_state: false,
                    wire_changes: ChangeSet::default(),
                    hook_changes: ChangeSet::default(),
                    merged_changes: ChangeSet::default(),
                    pass1_changes: ChangeSet::default(),
                    empty_changes: ChangeSet::default(),
                    pass0_delta_carry: crate::delta::Pass0DeltaCarry::default(),
                    scene,
                    keyed_measure_hooks: Vec::new(),
                    keyed_measure_bound_slots: 0,
                    keyed_measure_seen_slots: 0,
                    keyed_measure_store_id: 0,
                    tick_hooks,
                    publish_overrides: nativeview_engine::ScenePublishOverrides::default(),
                    override_buffers: crate::publish::PublishOverrideBuffers::default(),
                    override_resources: crate::publish::OverrideResources::default(),
                    top_layer_shadow: crate::publish::TopLayerShadow::default(),
                    hit_overrides_source_id: nativeview_layout::HitOverrideSourceId::next(),
                    hit_overrides_epoch: 1,
                    hit_overrides_fingerprint: 0,
                    delta: SceneDelta::default(),
                    published_tables: Vec::new(),
                    published_dirty_buf: Vec::new(),
                    published_scroll: Vec::new(),
                    scroll_containers: crate::publish::ScrollContainerIndex::default(),
                    dirty_resources: Vec::new(),
                    published_overlays: Vec::new(),
                    published_facts,
                    published_resources: PublishedResources::None,
                    committed_store: 0,
                    published_view: NvSceneView {
                        schema_hash: NV_RUNTIME_SCHEMA_HASH,
                        facts,
                        fact_count,
                        ..NvSceneView::default()
                    },
                    metrics: NvRuntimeMetrics::default(),
                    host_batch_builder: NvHostEventBatchBuilder::with_capacity(256),
                    direct_drain_scratch: DirectDrainScratch::default(),
                    close_request_batch: EventBatchBuf::with_capacity(1, 8),
                    input_interceptors: self.input_interceptors,
                    default_actions: self.default_actions,
                    input_filter_scratch: EventBatchBuf::new(),
                    input_synthetic_scratch: EventBatchBuf::new(),
                    headless_focused: None,
                    direct_reload_gen,
                    active_host_owner_tag,
                    intrinsic_size_dirty: false,
                    needs_render: true,
                    needs_publish: true,
                    app_clock: crate::input::AppClock::default(),
                    host_clock: crate::input::HostClock::default(),
                    reduced_motion: false,
                    compositor_anim_caps: 0,
                },
            }),
            }),
        };
        let core = &runtime.core;
        if core.with_write(|inner| Ok(inner.install_app_tick_hooks())).unwrap_or(false) {
            core.wake.trigger();
        }
        runtime
    }
}
