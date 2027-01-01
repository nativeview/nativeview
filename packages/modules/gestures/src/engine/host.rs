//! [`GestureHost`]: what the engine needs from whoever feeds it samples — the layout scene
//! (`RuntimeGestureEngine`) or the web host (Slice 3) — so one [`GestureEngineState`] serves both.
//!
//! [`GestureEngineState`]: super::GestureEngineState

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::tracker::PointerKey;
use nativeview_store::NodeStore;

/// The scene around a [`GestureEngineState`](super::GestureEngineState) during one callback:
/// the store to read `nv.gesture` from, the hit of the sample, and the arbitration requests
/// against the host's own gestures (scrolling, long-press context menus, the app's pointer
/// events).
pub trait GestureHost {
    /// The node store.
    fn store(&self) -> &NodeStore;
    /// The surface the sample arrived on.
    fn surface(&self) -> SurfaceId;
    /// The deepest node under the sample (`None` on ticks and outside the scene); the engine
    /// walks its ancestors for gesture nodes.
    fn hit(&self) -> Option<NodeId>;
    /// Surface size in dp.
    fn viewport(&self) -> [f32; 2];
    /// The host is scrolling, or still deciding whether to scroll, with contact `key`.
    fn scroll_pending(&self, key: PointerKey) -> bool;
    /// Every host scroll drag yields (a gesture claimed the contacts).
    fn cancel_scroll(&mut self);
    /// Contact `key`'s pending long-press context menu yields.
    fn cancel_context_menu(&mut self, key: PointerKey);
    /// Offers a single touch hold to an app that drives its own drag on `node`. Returning
    /// true retires the host's pending gestures but keeps pointer delivery with the app.
    fn try_app_drag(&mut self, _node: NodeId, _key: PointerKey) -> bool {
        false
    }
    /// A gesture of `node` owns contact `key` from `timestamp` on: the app gets `pointercancel`, or learns that `node`
    /// claimed it.
    fn take_over(&mut self, key: PointerKey, node: NodeId, timestamp: TimestampUs);
}

/// One callback's host and output buffer.
pub(crate) struct Cx<'a, H: GestureHost> {
    pub(crate) host: &'a mut H,
    pub(crate) out: &'a mut EventBatchBuf,
}
