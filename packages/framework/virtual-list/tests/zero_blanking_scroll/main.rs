//! Quantitative zero-blanking, latency, allocation, and Skia pixel-render verification suite
//! for Slice 1 of True Native-Toolkit Synchronous Zero-Blanking Scrolling.

#![cfg(not(target_arch = "wasm32"))]

nativeview_test_support::install_counting_allocator!();

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    FrameId, KeyOutcome, NodeId, NvLayoutRect, NvSceneView, NvScrollOffset, SurfaceId,
    ValidatedEvents,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_layout::{
    ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult, ScrollInputKind, ScrollOffsets,
    ScrollPhysicsEngine,
};
use nativeview_store::NodeStore;
use nativeview_view::{ReactiveSurface, View};
use nv_runtime::{AppFrame, RuntimeApp, SurfaceRuntime};

type SurfaceTask = Box<dyn FnOnce(&mut ReactiveSurface)>;
type TaskQueue = Rc<RefCell<Vec<SurfaceTask>>>;

/// Thin `RuntimeApp` wrapper around `ReactiveRuntimeApp` exposing queued surface inspections /
/// mutations via `poll_async_work` with zero allocations when idle.
struct TestRuntimeApp {
    inner: ReactiveRuntimeApp,
    tasks: TaskQueue,
}

impl TestRuntimeApp {
    fn from_view<V: View + 'static>(
        surface_id: SurfaceId,
        root: impl FnOnce() -> V + 'static,
    ) -> (Self, TaskQueue) {
        let tasks: TaskQueue = Rc::new(RefCell::new(Vec::new()));
        let app = Self {
            inner: ReactiveRuntimeApp::from_view(surface_id, root),
            tasks: Rc::clone(&tasks),
        };
        (app, tasks)
    }
}

impl RuntimeApp for TestRuntimeApp {
    fn render_frame(&mut self, frame_id: FrameId) -> AppFrame<'_> {
        self.inner.render_frame(frame_id)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.inner.dispatch_events(events)
    }

    fn poll_async_work(&mut self) -> bool {
        let mut ran = false;
        if !self.tasks.borrow().is_empty() {
            let pending: Vec<SurfaceTask> = self.tasks.borrow_mut().drain(..).collect();
            for task in pending {
                task(self.inner.surface_mut());
                ran = true;
            }
        }
        self.inner.poll_async_work() || ran
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        self.inner.direct_store()
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        self.inner.direct_store_mut()
    }

    fn take_close_request(&mut self) -> bool {
        self.inner.take_close_request()
    }

    fn take_key_outcome(&mut self) -> KeyOutcome {
        self.inner.take_key_outcome()
    }

    fn take_default_prevented(&mut self) -> bool {
        self.inner.take_default_prevented()
    }

    fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(PointerCaptureRequest),
    ) {
        self.inner.drain_pointer_capture_requests(sink);
    }
}

/// Runs `f` inside `ReactiveSurface` on the next `tick_ex` and returns its result.
fn run_on_surface<R: 'static>(
    rt: &mut SurfaceRuntime,
    tasks: &TaskQueue,
    now_ms: u64,
    f: impl FnOnce(&mut ReactiveSurface) -> R + 'static,
) -> R {
    let slot: Rc<Cell<Option<R>>> = Rc::new(Cell::new(None));
    let cap = Rc::clone(&slot);
    tasks.borrow_mut().push(Box::new(move |surface| {
        cap.set(Some(f(surface)));
    }));
    let _ = rt.tick_ex(1.0 / 60.0, now_ms).expect("surface task tick");
    slot.take().expect("surface task executed")
}

/// Deterministic high-velocity vertical fling `ScrollPhysicsEngine` for stress testing
/// synchronous scroll-physics stepping in `SurfaceRuntime::tick_ex`.
struct ConstantVelocityFlingPhysics {
    target: Option<NodeId>,
    velocity_y: f32,
    initial_velocity_y: f32,
    frames_left: u32,
    total_frames: u32,
}

impl ConstantVelocityFlingPhysics {
    fn new(velocity_y: f32, total_frames: u32) -> Self {
        Self {
            target: None,
            velocity_y: 0.0,
            initial_velocity_y: velocity_y,
            frames_left: 0,
            total_frames,
        }
    }
}

impl ScrollPhysicsEngine for ConstantVelocityFlingPhysics {
    fn on_scroll_delta(
        &mut self,
        ctx: &ScrollContainerCtx<'_>,
        dx: f32,
        dy: f32,
        _kind: ScrollInputKind,
        out: &mut ScrollDeltaResult,
    ) {
        if dy.abs() <= f32::EPSILON {
            return;
        }
        let next_y = (ctx.offset.1 + dy).clamp(0.0, ctx.max_offset.1);
        out.next_offset = (ctx.offset.0, next_y);
        out.remaining = (dx, 0.0);
        out.consumed_y = true;
        out.visual_changed = (next_y - ctx.offset.1).abs() > 1e-4;
        out.clamped_changed = out.visual_changed;
        self.target = Some(ctx.node);
        self.velocity_y = self.initial_velocity_y.copysign(dy);
        self.frames_left = self.total_frames;
    }

    fn step(
        &mut self,
        store: &NodeStore,
        bounds: &dyn ScrollBoundsLookup,
        scroll: &mut ScrollOffsets,
        dt_s: f32,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) -> bool {
        let Some(node) = self.target else {
            return false;
        };
        if self.frames_left == 0 {
            self.target = None;
            return false;
        }
        self.frames_left -= 1;
        let cur = scroll.get(node);
        let max_y = bounds
            .scroll_bounds(store, node)
            .map_or(f32::MAX, |(_, _, _, my)| my);
        let next_y = (cur.1 + self.velocity_y * dt_s).clamp(0.0, max_y);
        if (next_y - cur.1).abs() > 1e-4 {
            scroll.set_raw(node, cur.0, next_y);
            out_visual.push(node);
            out_clamped.push(node);
        }
        if self.frames_left == 0 || (next_y >= max_y && self.velocity_y > 0.0) {
            self.target = None;
            false
        } else {
            true
        }
    }

    fn has_active(&self) -> bool {
        self.target.is_some() && self.frames_left > 0
    }

    fn cancel_node(&mut self, node: NodeId) {
        if self.target == Some(node) {
            self.target = None;
            self.frames_left = 0;
        }
    }

    fn clear(&mut self) {
        self.target = None;
        self.frames_left = 0;
    }
}

fn published_rect(view: &NvSceneView, id: NodeId) -> NvLayoutRect {
    assert!(id.index() < view.node_capacity as usize);
    // SAFETY: `view` borrows live slabs under an active `SceneGuard`.
    unsafe { *view.rects.add(id.index()) }
}

fn published_scroll_y(view: &NvSceneView, scroller: NodeId) -> f32 {
    if view.scroll_count == 0 || view.scroll_offsets.is_null() {
        return 0.0;
    }
    // SAFETY: `view` borrows live slabs under an active `SceneGuard`.
    let slice =
        unsafe { std::slice::from_raw_parts(view.scroll_offsets, view.scroll_count as usize) };
    slice
        .iter()
        .find(|s| s.node_id == scroller.raw())
        .map_or(0.0, |s: &NvScrollOffset| s.y)
}

/// Inspects a published `NvSceneView` and verifies 100% continuous vertical coverage across
/// `[scroll_y, scroll_y + scroller_rect.height]` by the mounted row children of `rows_parent`.
fn assert_zero_blank_coverage(
    rt: &SurfaceRuntime,
    scroller: NodeId,
    rows_parent: NodeId,
    frame_label: &str,
) -> (usize, f32) {
    let guard = rt.acquire_scene().expect("acquire_scene");
    let view = guard.view();
    let scroller_rect = published_rect(view, scroller);
    let scroll_y = published_scroll_y(view, scroller);
    let vp_top = scroll_y;
    let vp_bot = scroll_y + scroller_rect.height;

    assert!(
        scroller_rect.height > 1.0,
        "{frame_label}: scroller has collapsed height {}",
        scroller_rect.height
    );

    // SAFETY: `view` borrows live slabs under `guard`.
    let rows = unsafe { std::slice::from_raw_parts(view.rows, view.node_capacity as usize) };
    // SAFETY: `view.children_slab` is valid for `view.children_slab_len` elements while `guard` is held.
    let children_slab =
        unsafe { std::slice::from_raw_parts(view.children_slab, view.children_slab_len as usize) };
    let parent_row = rows[rows_parent.index()];
    let c_off = parent_row.child_off as usize;
    let c_len = parent_row.child_len as usize;
    let child_ids = &children_slab[c_off..c_off + c_len];

    let mut intervals: Vec<(f32, f32)> = Vec::with_capacity(child_ids.len());
    for &raw_id in child_ids {
        let Some(cid) = NodeId::from_raw(raw_id) else {
            continue;
        };
        let r = published_rect(view, cid);
        if r.height <= 0.5 || r.width <= 0.5 {
            continue;
        }
        let rel_top = r.y - scroller_rect.y;
        let rel_bot = rel_top + r.height;
        if rel_bot > vp_top - 0.5 && rel_top < vp_bot + 0.5 {
            intervals.push((rel_top, rel_bot));
        }
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));

    assert!(
        !intervals.is_empty(),
        "{frame_label}: ZERO mounted rows overlap viewport [{vp_top:.1}..{vp_bot:.1}]"
    );

    let mut covered_until = vp_top;
    for &(start, end) in &intervals {
        assert!(
            start <= covered_until + 0.75,
            "{frame_label}: BLANK GAP [{covered_until:.2}..{start:.2}] inside viewport [{vp_top:.1}..{vp_bot:.1}] (intervals={intervals:?})"
        );
        if end > covered_until {
            covered_until = end;
        }
    }
    assert!(
        covered_until >= vp_bot - 0.75,
        "{frame_label}: BLANK BOTTOM BAND [{covered_until:.2}..{vp_bot:.2}] inside viewport [{vp_top:.1}..{vp_bot:.1}] (intervals={intervals:?})"
    );
    (intervals.len(), scroll_y)
}

mod dynamic_and_prepare;
mod fling_and_lazy;
