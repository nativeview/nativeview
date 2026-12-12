//! Strict 0-allocation and same-tick convergence guards for:
//! 1. `SurfaceRuntime::tick_ex` post-physics `pump_app_renders` (eliminating 1-frame fling lag).
//! 2. Multi-pass (`MAX_LAYOUT_FEEDBACK_PASSES = 4`) pre-publish layout-feedback convergence and
//!    intermediate `Pass0DeltaCarry` accumulation.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, LayoutEvent, NodeId, NvLayoutRect,
    NvScrollOffset, ScrollEvent, SurfaceId, TimestampUs, ValidatedEvents,
};
use nativeview_engine::ext::frame::FrameTickHook;
use nativeview_engine::Viewport;
use nativeview_layout::{
    ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult, ScrollInputKind, ScrollOffsets,
    ScrollPhysicsEngine,
};
use nativeview_store::{ChangeSet, Length, NodeStore, Transaction};
use nativeview_tables::tables::{
    FlexDirection, Layout, Position, Scroll, ScrollAxes, TextContent, Visual,
    register_core_tables,
};
use nativeview_test_support::count_allocs;
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder, SurfaceRuntime, TickDemand};

struct FixedStepPhysics {
    target: Option<NodeId>,
    step_y: f32,
    remaining: u32,
}

impl ScrollPhysicsEngine for FixedStepPhysics {
    fn on_scroll_delta(
        &mut self,
        ctx: &ScrollContainerCtx<'_>,
        dx: f32,
        dy: f32,
        _kind: ScrollInputKind,
        out: &mut ScrollDeltaResult,
    ) {
        let next_y = (ctx.offset.1 + dy).clamp(0.0, ctx.max_offset.1);
        out.next_offset = (ctx.offset.0, next_y);
        out.remaining = (dx, 0.0);
        out.consumed_y = true;
        out.visual_changed = (next_y - ctx.offset.1).abs() > 1e-4;
        out.clamped_changed = out.visual_changed;
        self.target = Some(ctx.node);
    }

    fn step(
        &mut self,
        store: &NodeStore,
        bounds: &dyn ScrollBoundsLookup,
        scroll: &mut ScrollOffsets,
        _dt_s: f32,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) -> bool {
        let Some(node) = self.target else {
            return false;
        };
        if self.remaining == 0 {
            self.target = None;
            return false;
        }
        self.remaining -= 1;
        let cur = scroll.get(node);
        let max_y = bounds
            .scroll_bounds(store, node)
            .map_or(f32::MAX, |(_, _, _, my)| my);
        let next_y = (cur.1 + self.step_y).clamp(0.0, max_y);
        scroll.set_raw(node, cur.0, next_y);
        out_visual.push(node);
        out_clamped.push(node);
        self.remaining > 0
    }

    fn has_active(&self) -> bool {
        self.target.is_some() && self.remaining > 0
    }
}

struct SyncFollowerApp {
    store: NodeStore,
    changes: ChangeSet,
    scroller: NodeId,
    follower: NodeId,
    dirty: bool,
    mutate_layout: bool,
    scroll_events: Arc<AtomicUsize>,
}

impl RuntimeApp for SyncFollowerApp {
    fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
        if !self.dirty {
            return AppFrame::Clean;
        }
        self.dirty = false;
        AppFrame::Direct {
            changes: &self.changes,
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut dirtied = false;
        for ev in events.iter() {
            if ev.node() == self.scroller && ev.scroll_event() == Some(ScrollEvent::Scroll) {
                self.scroll_events.fetch_add(1, Ordering::Relaxed);
                let mut tx = self.store.tx();
                if self.mutate_layout {
                    tx.edit::<Layout>(self.follower)
                        .inset_top(Length::points(ev.y()));
                } else {
                    let op = 0.25 + ((ev.y() / 10_000.0).fract() * 0.5);
                    tx.edit::<Visual>(self.follower).opacity(op);
                }
                tx.commit_into(&mut self.changes);
                self.dirty = true;
                dirtied = true;
            }
        }
        dirtied
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

fn published_rect(rt: &SurfaceRuntime, id: NodeId) -> NvLayoutRect {
    let g = rt.acquire_scene().expect("scene");
    let v = g.view();
    assert!(id.index() < v.node_capacity as usize);
    // SAFETY: `g` holds the scene lock and `id.index() < node_capacity`.
    unsafe { *v.rects.add(id.index()) }
}

fn published_scroll_y(rt: &SurfaceRuntime, scroller: NodeId) -> f32 {
    let g = rt.acquire_scene().expect("scene");
    let v = g.view();
    if v.scroll_count == 0 || v.scroll_offsets.is_null() {
        return 0.0;
    }
    // SAFETY: `g` holds the scene lock for `scroll_count` entries.
    let slice = unsafe { std::slice::from_raw_parts(v.scroll_offsets, v.scroll_count as usize) };
    slice
        .iter()
        .find(|s| s.node_id == scroller.raw())
        .map_or(0.0, |s: &NvScrollOffset| s.y)
}

#[test]
fn scroll_physics_same_tick_app_pump_is_zero_lag_and_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, follower) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let canvas = tx.create();
        let fol = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .listeners(EventSet::one(ScrollEvent::Scroll));
        tx.edit::<Layout>(canvas)
            .width(Length::points(400.0))
            .height(Length::points(50_000.0))
            .flex_shrink(0.0)
            .position(Position::Relative);
        tx.edit::<Layout>(fol)
            .position(Position::Absolute)
            .inset_top(Length::points(0.0))
            .inset_left(Length::points(0.0))
            .width(Length::points(400.0))
            .height(Length::points(400.0));
        tx.set_children(canvas, &[fol]);
        tx.set_children(sc, &[canvas]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, fol)
    };

    let scroll_events = Arc::new(AtomicUsize::new(0));
    let app = SyncFollowerApp {
        store,
        changes,
        scroller,
        follower,
        dirty: true,
        mutate_layout: true,
        scroll_events: Arc::clone(&scroll_events),
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();
    rt.set_scroll_physics(Box::new(FixedStepPhysics {
        target: None,
        step_y: 64.0,
        remaining: 20,
    }))
    .expect("physics");

    assert!(rt.tick_ex(1.0 / 60.0, 0).expect("init tick").changed);

    let mut wheel = EventBatchBuf::with_capacity(1, 0);
    wheel.push_wheel(
        SurfaceId::ROOT,
        scroller,
        TimestampUs(16_000),
        0.0,
        64.0,
        EventFlags::EMPTY,
    );
    let _ = rt.dispatch_events(wheel.as_validated()).expect("wheel");

    // 1. Layout-follower proof: follower rect tracks published scroll_y on EVERY SINGLE frame (0-frame lag).
    for i in 1u64..=20 {
        let out = rt.tick_ex(1.0 / 60.0, i * 16).expect("layout physics tick");
        assert!(out.changed);
        if i < 20 {
            assert_eq!(out.demand, TickDemand::NextFrame);
        } else {
            assert_eq!(out.demand, TickDemand::Idle);
        }
        let sy = published_scroll_y(&rt, scroller);
        let fy = published_rect(&rt, follower).y;
        assert!(
            (fy - sy).abs() < 0.5,
            "frame {i}: follower rect must match published scroll_y in the SAME tick (fy={fy}, sy={sy})"
        );
    }
    assert!(scroll_events.load(Ordering::Relaxed) >= 20);

    // 2. Strict 0-alloc proof on the runtime's post-physics `pump_app_renders` + publish path
    //    (paint/Visual edit avoids external Taffy relayout scratch allocations).
    let mut vstore = NodeStore::new();
    let mut vchanges = ChangeSet::default();
    let (vscroller, vfollower) = {
        let mut tx = vstore.tx();
        let sc = tx.create();
        let canvas = tx.create();
        let fol = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .listeners(EventSet::one(ScrollEvent::Scroll));
        tx.edit::<Layout>(canvas)
            .width(Length::points(400.0))
            .height(Length::points(50_000.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(fol)
            .width(Length::points(400.0))
            .height(Length::points(400.0));
        tx.edit::<Visual>(fol).opacity(1.0);
        tx.set_children(canvas, &[fol]);
        tx.set_children(sc, &[canvas]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut vchanges);
        (sc, fol)
    };
    let v_scroll_events = Arc::new(AtomicUsize::new(0));
    let mut vrt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        })
        .app(Box::new(SyncFollowerApp {
            store: vstore,
            changes: vchanges,
            scroller: vscroller,
            follower: vfollower,
            dirty: true,
            mutate_layout: false,
            scroll_events: Arc::clone(&v_scroll_events),
        }))
        .build();
    vrt.set_scroll_physics(Box::new(FixedStepPhysics {
        target: None,
        step_y: 64.0,
        remaining: 40,
    }))
    .expect("physics");
    assert!(vrt.tick_ex(1.0 / 60.0, 0).expect("v init tick").changed);
    wheel.clear();
    wheel.push_wheel(
        SurfaceId::ROOT,
        vscroller,
        TimestampUs(16_000),
        0.0,
        64.0,
        EventFlags::EMPTY,
    );
    let _ = vrt.dispatch_events(wheel.as_validated()).expect("v wheel");
    for i in 1u64..=4 {
        assert!(vrt.tick_ex(1.0 / 60.0, i * 16).expect("v warm tick").changed);
    }
    let (_, allocs) = count_allocs(|| {
        for i in 5u64..=40 {
            let out = vrt.tick_ex(1.0 / 60.0, i * 16).expect("v steady tick");
            assert!(out.changed);
            let g = vrt.acquire_scene().expect("scene");
            assert!(g.view().dirty_count >= 1, "post-physics app render must publish in same tick");
        }
    });
    assert!(v_scroll_events.load(Ordering::Relaxed) >= 40);
    assert_eq!(
        allocs, 0,
        "steady-state scroll-physics -> ScrollEvent -> post-physics pump -> publish MUST allocate 0 times"
    );
}

#[test]
fn three_pass_layout_feedback_converges_single_frame_and_preserves_intermediate_carry() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (step_a, step_b, sibling) = {
        let mut tx = store.tx();
        let (a, b, sib) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(a)
            .width(Length::points(400.0))
            .height(Length::points(40.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(b)
            .width(Length::points(400.0))
            .height(Length::points(40.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(sib)
            .width(Length::points(400.0))
            .height(Length::points(20.0));
        tx.set_children(NodeId::ROOT, &[a, b, sib]);
        tx.commit_into(&mut changes);
        (a, b, sib)
    };

    // Pass 0: a=40, b=40 -> Pass 1 shrinks a->20 (moves b & sib!) -> Pass 2 shrinks b->15 ->
    // Pass 3 mounts final height a->10 -> converges in 4 total passes on Frame 1!
    struct ThreeStepApp {
        store: NodeStore,
        changes: ChangeSet,
        dirty: bool,
        step: u8,
        a: NodeId,
        b: NodeId,
    }
    impl RuntimeApp for ThreeStepApp {
        fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
            if !self.dirty {
                return AppFrame::Clean;
            }
            self.dirty = false;
            AppFrame::Direct {
                changes: &self.changes,
            }
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut dirtied = false;
            for ev in events.iter() {
                if ev.layout_event() == Some(LayoutEvent::Layout) && !ev.is_viewport() {
                    if self.step == 0 && ev.node() == self.a && (ev.height() - 40.0).abs() < 0.5 {
                        self.step = 1;
                        let mut tx = self.store.tx();
                        tx.edit::<Layout>(self.a).height(Length::points(20.0));
                        tx.commit_into(&mut self.changes);
                        self.dirty = true;
                        dirtied = true;
                    } else if self.step == 1
                        && ev.node() == self.b
                        && (ev.y() - 20.0).abs() < 0.5
                    {
                        self.step = 2;
                        let mut tx = self.store.tx();
                        tx.edit::<Layout>(self.b).height(Length::points(15.0));
                        tx.commit_into(&mut self.changes);
                        self.dirty = true;
                        dirtied = true;
                    } else if self.step == 2
                        && ev.node() == self.b
                        && (ev.height() - 15.0).abs() < 0.5
                    {
                        self.step = 3;
                        let mut tx = self.store.tx();
                        tx.edit::<Layout>(self.a).height(Length::points(10.0));
                        tx.commit_into(&mut self.changes);
                        self.dirty = true;
                        dirtied = true;
                    }
                }
            }
            dirtied
        }
        fn direct_store(&self) -> Option<&NodeStore> {
            Some(&self.store)
        }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
            Some(&mut self.store)
        }
    }

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        })
        .app(Box::new(ThreeStepApp {
            store,
            changes,
            dirty: true,
            step: 0,
            a: step_a,
            b: step_b,
        }))
        .build();

    let out = rt.tick_ex(1.0 / 60.0, 100).expect("3-step tick");
    assert!(out.changed);
    assert_eq!(out.demand, TickDemand::Idle);
    assert_eq!(rt.acquire_scene().expect("scene").view().frame_id, 1);
    assert_eq!(published_rect(&rt, step_a).height, 10.0);
    assert_eq!(published_rect(&rt, step_b).y, 10.0);
    assert_eq!(published_rect(&rt, step_b).height, 15.0);
    assert_eq!(published_rect(&rt, sibling).y, 25.0);
}

#[test]
fn post_physics_tick_hook_on_commit_receives_each_delta_once_and_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, pre_node, post_node) = {
        let mut tx = store.tx();
        let (sc, canvas, pre, post) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.0)).height(Length::points(400.0));
        tx.edit::<Layout>(sc).width(Length::points(400.0)).height(Length::points(400.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical).listeners(EventSet::one(ScrollEvent::Scroll));
        tx.edit::<Layout>(canvas).width(Length::points(400.0)).height(Length::points(50_000.0)).flex_shrink(0.0);
        for n in [pre, post] {
            tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(40.0));
            tx.edit::<Visual>(n).opacity(1.0);
        }
        tx.set_children(canvas, &[pre, post]);
        tx.set_children(sc, &[canvas]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, pre, post)
    };

    struct DualDeltaApp {
        store: NodeStore, changes: ChangeSet, scroller: NodeId, pre_node: NodeId, post_node: NodeId,
        dirty: bool, step: u32, armed_pre: bool,
    }
    impl RuntimeApp for DualDeltaApp {
        fn poll_async_work(&mut self) -> bool {
            if !self.armed_pre { return false; }
            self.armed_pre = false;
            self.step = self.step.wrapping_add(1);
            let mut tx = self.store.tx();
            tx.edit::<Visual>(self.pre_node).opacity(0.2 + ((self.step % 50) as f32) * 0.01);
            tx.commit_into(&mut self.changes);
            self.dirty = true;
            true
        }
        fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
            if !self.dirty { return AppFrame::Clean; }
            self.dirty = false;
            AppFrame::Direct { changes: &self.changes }
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut dirtied = false;
            for ev in events.iter() {
                if ev.node() == self.scroller && ev.scroll_event() == Some(ScrollEvent::Scroll) {
                    self.armed_pre = true;
                    let mut tx = self.store.tx();
                    tx.edit::<Visual>(self.post_node).opacity(0.3 + ((ev.y() / 10_000.0).fract() * 0.4));
                    tx.commit_into(&mut self.changes);
                    self.dirty = true;
                    dirtied = true;
                }
            }
            dirtied
        }
        fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    }

    struct CommitCounterHook {
        pre_node: NodeId, post_node: NodeId, pre_seen: Arc<AtomicUsize>, post_seen: Arc<AtomicUsize>,
    }
    impl FrameTickHook for CommitCounterHook {
        fn demand(&self) -> TickDemand { TickDemand::Idle }
        fn on_commit(&mut self, _: &NodeStore, changes: &ChangeSet) -> TickDemand {
            for &id in &changes.touched {
                if id == self.pre_node { self.pre_seen.fetch_add(1, Ordering::Relaxed); }
                if id == self.post_node { self.post_seen.fetch_add(1, Ordering::Relaxed); }
            }
            TickDemand::Idle
        }
        fn tick(&mut self, _: &mut Transaction<'_>, _: f32, _: u64) -> TickDemand { TickDemand::Idle }
    }

    let (pre_seen, post_seen) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 })
        .app(Box::new(DualDeltaApp {
            store, changes, scroller, pre_node, post_node, dirty: true, step: 0, armed_pre: false,
        }))
        .build();
    rt.add_tick_hook(Box::new(CommitCounterHook {
        pre_node, post_node, pre_seen: Arc::clone(&pre_seen), post_seen: Arc::clone(&post_seen),
    })).expect("hook");
    rt.set_scroll_physics(Box::new(FixedStepPhysics { target: None, step_y: 48.0, remaining: 35 })).expect("physics");
    assert!(rt.tick_ex(1.0 / 60.0, 0).expect("init").changed);

    let mut wheel = EventBatchBuf::with_capacity(1, 0);
    wheel.push_wheel(SurfaceId::ROOT, scroller, TimestampUs(16_000), 0.0, 48.0, EventFlags::EMPTY);
    let _ = rt.dispatch_events(wheel.as_validated()).expect("wheel");
    for i in 1u64..=4 { assert!(rt.tick_ex(1.0 / 60.0, i * 16).expect("warm").changed); }

    pre_seen.store(0, Ordering::Relaxed);
    post_seen.store(0, Ordering::Relaxed);
    let (_, allocs) = count_allocs(|| {
        for i in 5u64..=34 { assert!(rt.tick_ex(1.0 / 60.0, i * 16).expect("steady").changed); }
    });
    assert_eq!(pre_seen.load(Ordering::Relaxed), 30, "pre-physics delta must fire on_commit once per tick");
    assert_eq!(post_seen.load(Ordering::Relaxed), 30, "post-physics delta must fire on_commit once per tick");
    assert_eq!(allocs, 0, "isolated post-physics on_commit delta path must allocate 0 times");
}

#[test]
fn multi_pass_box_inline_oscillation_emits_deduplicated_removed_id() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (driver, box_host, para_node, span_flip) = {
        let mut tx = store.tx();
        let (drv, host, para, span) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(300.0)).height(Length::points(300.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(drv).width(Length::points(200.0)).height(Length::points(40.0)).listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(host).width(Length::points(200.0)).flex_shrink(0.0);
        tx.edit::<Layout>(para).width(Length::points(200.0)).flex_shrink(0.0);
        tx.edit::<TextContent>(para).text("");
        tx.edit::<Layout>(span).width(Length::points(60.0)).height(Length::points(20.0));
        tx.edit::<TextContent>(span).text("flip");
        tx.set_children(host, &[span]);
        tx.set_children(NodeId::ROOT, &[drv, host, para]);
        tx.commit_into(&mut changes);
        (drv, host, para, span)
    };

    let reached_phase = Arc::new(AtomicUsize::new(0));
    struct OscApp {
        store: NodeStore, changes: ChangeSet, dirty: bool, phase: Arc<AtomicUsize>,
        drv: NodeId, host: NodeId, para: NodeId, span: NodeId,
    }
    impl RuntimeApp for OscApp {
        fn poll_async_work(&mut self) -> bool {
            if self.phase.load(Ordering::Relaxed) != 1 { return false; }
            self.phase.store(2, Ordering::Relaxed);
            let mut tx = self.store.tx();
            tx.edit::<Layout>(self.drv).height(Length::points(30.0));
            tx.set_children(self.host, &[]);
            tx.set_children(self.para, &[self.span]);
            tx.commit_into(&mut self.changes);
            self.dirty = true;
            true
        }
        fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
            if !self.dirty { return AppFrame::Clean; }
            self.dirty = false;
            AppFrame::Direct { changes: &self.changes }
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let cur = self.phase.load(Ordering::Relaxed);
            for ev in events.iter() {
                if ev.layout_event() == Some(LayoutEvent::Layout) && ev.node() == self.drv {
                    if cur == 0 && (ev.height() - 40.0).abs() < 0.5 {
                        self.phase.store(1, Ordering::Relaxed);
                    } else if cur == 2 && (ev.height() - 30.0).abs() < 0.5 {
                        self.phase.store(3, Ordering::Relaxed);
                        let mut tx = self.store.tx();
                        tx.edit::<Layout>(self.drv).height(Length::points(20.0));
                        tx.set_children(self.para, &[]);
                        tx.set_children(self.host, &[self.span]);
                        tx.commit_into(&mut self.changes);
                        self.dirty = true;
                        return true;
                    } else if cur == 3 && (ev.height() - 20.0).abs() < 0.5 {
                        self.phase.store(4, Ordering::Relaxed);
                        let mut tx = self.store.tx();
                        tx.set_children(self.host, &[]);
                        tx.set_children(self.para, &[self.span]);
                        tx.commit_into(&mut self.changes);
                        self.dirty = true;
                        return true;
                    }
                }
            }
            false
        }
        fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    }

    let mut rt = RuntimeBuilder::new().viewport(Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(OscApp { store, changes, dirty: true, phase: Arc::clone(&reached_phase), drv: driver, host: box_host, para: para_node, span: span_flip }))
        .build();
    assert!(rt.tick_ex(1.0 / 60.0, 0).expect("frame 1").changed);
    assert!(rt.tick_ex(1.0 / 60.0, 16).expect("frame 2 oscillation").changed);
    assert_eq!(reached_phase.load(Ordering::Relaxed), 4, "must complete full box->inline->box->inline cycle");
    let g = rt.acquire_scene().expect("scene");
    let v = g.view();
    assert_eq!(v.frame_id, 2);
    // SAFETY: `g` holds the scene lock for `removed_count` ids.
    let removed = if v.removed_count == 0 || v.removed_ids.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(v.removed_ids, v.removed_count as usize) } };
    assert_eq!(removed.iter().filter(|&&id| id == span_flip.raw()).count(), 1, "box->inline->box->inline oscillation must emit removed id once, got {removed:?}");
}
