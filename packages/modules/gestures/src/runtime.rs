//! [`RuntimeGestureEngine`]: the engine installed on a `LaidOutScene` (`nativeview_layout::GestureEngine`),
//! bridging the scene's pointer, trackpad, tick and core-takeover callbacks into the shared
//! [`GestureEngineState`].

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{CoreRecognizer, PointerSample, TrackpadSample};
use nativeview_engine::tracker::PointerKey;
use nativeview_layout::{GestureEngine, GestureEngineCx, LaidOutScene, StoreLayoutEngine};
use nativeview_store::NodeStore;

use crate::engine::{GestureCommandQueue, GestureEngineState, GestureHost, HostEngineMark};

/// The gesture engine of one `LaidOutScene` surface. It holds a [`HostEngineMark`] (the view
/// layer on its thread leaves recognition to it) and publishes its command queue for its surface
/// ([`GestureCommandQueue::publish`]) on its first callback, so manual gestures attached through
/// the view layer drive it.
#[derive(Debug, Default)]
pub struct RuntimeGestureEngine {
    state: GestureEngineState,
    published: Option<SurfaceId>,
    _mark: HostEngineMark,
}

impl Drop for RuntimeGestureEngine {
    fn drop(&mut self) {
        if let Some(surface) = self.published {
            self.state.commands().unpublish(surface);
        }
    }
}

impl RuntimeGestureEngine {
    /// An engine with the built-in custom kinds.
    pub fn new() -> Self {
        Self::default()
    }

    /// An engine over a prepared state (custom kinds registered).
    pub fn with_state(state: GestureEngineState) -> Self {
        Self {
            state,
            published: None,
            _mark: HostEngineMark::default(),
        }
    }

    fn publish(&mut self, surface: SurfaceId) {
        if self.published != Some(surface) {
            if let Some(old) = self.published.replace(surface) {
                self.state.commands().unpublish(old);
            }
            self.state.commands().publish(surface);
        }
    }

    /// The recognition state.
    pub fn state(&self) -> &GestureEngineState {
        &self.state
    }

    /// The recognition state, mutably (registering custom kinds).
    pub fn state_mut(&mut self) -> &mut GestureEngineState {
        &mut self.state
    }
}

/// The scene seen through one `GestureEngineCx`.
struct SceneHost<'a, 'b> {
    cx: &'a mut GestureEngineCx<'b>,
}

impl GestureHost for SceneHost<'_, '_> {
    fn store(&self) -> &NodeStore {
        self.cx.store
    }

    fn surface(&self) -> SurfaceId {
        self.cx.surface
    }

    fn hit(&self) -> Option<NodeId> {
        // The painted node also finds gesture nodes that are no interaction target.
        self.cx.painted.or(self.cx.hit)
    }

    fn viewport(&self) -> [f32; 2] {
        [self.cx.viewport.width, self.cx.viewport.height]
    }

    fn scroll_pending(&self, key: PointerKey) -> bool {
        self.cx
            .core_arena(key)
            .is_some_and(|a| a.scroll_pending || a.scrolling)
    }

    fn cancel_scroll(&mut self) {
        self.cx.request_cancel_scroll();
    }

    fn cancel_context_menu(&mut self, key: PointerKey) {
        self.cx.request_cancel_context_menu(key);
    }

    fn try_app_drag(&mut self, _node: NodeId, key: PointerKey) -> bool {
        self.cx.request_app_drag(key);
        true
    }

    fn take_over(&mut self, key: PointerKey, _node: NodeId, timestamp: TimestampUs) {
        self.cx.request_take_over(key, timestamp);
    }
}

impl GestureEngine for RuntimeGestureEngine {
    fn set_settings(&mut self, settings: NvGestureSettings) {
        self.state.set_settings(settings);
    }

    fn on_pointer(
        &mut self,
        cx: &mut GestureEngineCx<'_>,
        sample: &PointerSample,
        out: &mut EventBatchBuf,
    ) {
        self.publish(cx.surface);
        self.state.on_pointer(&mut SceneHost { cx }, sample, out);
    }

    fn on_trackpad(
        &mut self,
        cx: &mut GestureEngineCx<'_>,
        sample: &TrackpadSample,
        out: &mut EventBatchBuf,
    ) {
        self.publish(cx.surface);
        self.state.on_trackpad(&mut SceneHost { cx }, sample, out);
    }

    fn tick(&mut self, cx: &mut GestureEngineCx<'_>, now_ms: u64, out: &mut EventBatchBuf) {
        self.publish(cx.surface);
        self.state.tick(&mut SceneHost { cx }, now_ms, out);
    }

    fn demand(&self, now_ms: u64) -> TickDemand {
        self.state.demand(now_ms)
    }

    fn on_core_takeover(&mut self, key: PointerKey, _by: Option<CoreRecognizer>) {
        self.state.on_host_takeover(key);
    }

    fn reset(&mut self) {
        self.state.reset();
    }
}

/// Installs a [`RuntimeGestureEngine`] on `scene`, returning its command queue.
pub fn install_gestures<L: StoreLayoutEngine>(scene: &mut LaidOutScene<L>) -> GestureCommandQueue {
    let engine = RuntimeGestureEngine::new();
    let commands = engine.state.commands();
    scene.set_gesture_engine(Box::new(engine));
    commands
}
