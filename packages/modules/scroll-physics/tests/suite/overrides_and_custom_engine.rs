//! Per-container sparse `nv.scroll_physics` override tests (nested `PageSnap` carousel inside
//! bouncing vertical feed, `Scroll::paging` activation & `ScrollSnapMode::None` disable,
//! `FixedExtent`) and whole-engine interchangeability via an independent RK4 spring-damper
//! [`ScrollPhysicsEngine`] plugged into `LaidOutScene` & `SkiaBackend`.

use nativeview_engine::Viewport;
use nativeview_layout::{
    LaidOutScene, ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult, ScrollInputKind,
    ScrollOffsets, ScrollPhysicsEngine, ScrollTouchPhase, TaffyStoreLayout,
};
use nativeview_scroll_physics::{
    PlatformScrollPhysics, ScrollBoundaryMode, ScrollPhysics, ScrollSnapMode,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, register_core_tables,
};

fn settle(scene: &mut LaidOutScene<TaffyStoreLayout>, store: &NodeStore) {
    for _ in 0..400 {
        let (active, _) = scene.step_scroll_physics(store, 1.0 / 120.0);
        if !active {
            break;
        }
    }
    assert!(!scene.has_active_scroll_physics(), "animation failed to settle");
}

#[test]
fn per_container_overrides_nested_page_snap_carousel_inside_bouncing_vertical_feed() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (v_feed, h_carousel, paging_list) = {
        let mut tx = store.tx();
        let v_feed = tx.create();
        let h_carousel = tx.create();
        let wide_child = tx.create();
        let paging_list = tx.create();
        let tall_child = tx.create();
        let feed_tail = tx.create();

        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(v_feed)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(v_feed)
            .axes(ScrollAxes::Vertical)
            .bounce(true);

        tx.edit::<Layout>(h_carousel)
            .width(Length::points(300.0))
            .height(Length::points(150.0))
            .flex_shrink(0.0);
        tx.edit::<Scroll>(h_carousel)
            .axes(ScrollAxes::Horizontal)
            .overscroll_behavior_x(OverscrollBehavior::Contain);
        tx.edit::<ScrollPhysics>(h_carousel)
            .boundary(ScrollBoundaryMode::Clamp)
            .snap_mode(ScrollSnapMode::Page)
            .wheel_smooth_tau(0.0);
        tx.edit::<Layout>(wide_child)
            .width(Length::points(1200.0))
            .height(Length::points(150.0))
            .flex_shrink(0.0);

        tx.edit::<Layout>(paging_list)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(paging_list)
            .axes(ScrollAxes::Vertical)
            .paging(true)
            .overscroll_behavior_y(OverscrollBehavior::Contain);
        tx.edit::<Layout>(tall_child)
            .width(Length::points(300.0))
            .height(Length::points(800.0))
            .flex_shrink(0.0);

        tx.edit::<Layout>(feed_tail)
            .width(Length::points(300.0))
            .height(Length::points(800.0))
            .flex_shrink(0.0);

        tx.set_children(h_carousel, &[wide_child]);
        tx.set_children(paging_list, &[tall_child]);
        tx.set_children(v_feed, &[h_carousel, paging_list, feed_tail]);
        tx.set_children(NodeId::ROOT, &[v_feed]);
        tx.commit_into(&mut changes);
        (v_feed, h_carousel, paging_list)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 300.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);

    // 1. Vertical feed still rubber-bands (no `nv.scroll_physics` row -> 0 B override).
    assert!(!store.has::<ScrollPhysics>(v_feed));
    let _ = scene.apply_scroll_chain(
        &store,
        v_feed,
        0.0,
        -100.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    assert!(scene.scroll_overscroll(v_feed).1 < -15.0);
    let _ = scene.apply_scroll_chain(
        &store,
        v_feed,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 20,
        },
    );
    settle(&mut scene, &store);

    // 2. Carousel has `ScrollBoundaryMode::Clamp` -> 0 overscroll past left edge.
    let _ = scene.apply_scroll_chain(
        &store,
        h_carousel,
        -80.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 50,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        h_carousel,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 60,
        },
    );
    assert_eq!(scene.scroll_overscroll(h_carousel).0, 0.0);

    // 3. Carousel has `wheel_smooth_tau = 0.0` -> DiscreteLines jumps immediately.
    let w_out =
        scene.apply_scroll_chain(&store, h_carousel, 40.0, 0.0, ScrollInputKind::DiscreteLines);
    assert!(w_out.any_clamped_changed && !w_out.active_physics);
    assert!((scene.scroll_offset(h_carousel).0 - 40.0).abs() < 1e-3);

    // 4. Carousel has `ScrollSnapMode::Page` -> releasing at x=190 snaps to page 1 (300px).
    let _ = scene.apply_scroll_chain(
        &store,
        h_carousel,
        150.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 100,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        h_carousel,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 300,
        },
    );
    settle(&mut scene, &store);
    assert!((scene.scroll_offset(h_carousel).0 - 300.0).abs() < 0.5);

    // 5. `paging_list` has `Scroll::paging(true)` with NO `ScrollPhysics` row -> snaps to 200px.
    assert!(!store.has::<ScrollPhysics>(paging_list));
    let _ = scene.apply_scroll_chain(
        &store,
        paging_list,
        0.0,
        140.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 400,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        paging_list,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 600,
        },
    );
    settle(&mut scene, &store);
    assert!((scene.scroll_offset(paging_list).1 - 200.0).abs() < 0.5);

    // 6. Explicit `ScrollSnapMode::None` disables `Scroll::paging(true)`.
    {
        let mut tx = store.tx();
        tx.edit::<ScrollPhysics>(paging_list)
            .snap_mode(ScrollSnapMode::None);
        tx.commit_into(&mut changes);
    }
    let _ = scene.set_scroll_offset_clamped(&store, paging_list, 0.0, 0.0);
    let _ = scene.apply_scroll_chain(
        &store,
        paging_list,
        0.0,
        140.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 700,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        paging_list,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 900,
        },
    );
    assert!(!scene.has_active_scroll_physics());
    assert!((scene.scroll_offset(paging_list).1 - 140.0).abs() < 0.5);

    // 7. `ScrollSnapMode::FixedExtent` with `snap_extent = 75.0` & custom `spring_omega = 24.0`.
    {
        let mut tx = store.tx();
        tx.edit::<ScrollPhysics>(paging_list)
            .snap_mode(ScrollSnapMode::FixedExtent)
            .snap_extent(75.0)
            .spring_omega(24.0);
        tx.commit_into(&mut changes);
    }
    let _ = scene.apply_scroll_chain(
        &store,
        paging_list,
        0.0,
        10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 1000,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        paging_list,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 1200,
        },
    );
    settle(&mut scene, &store);
    assert!((scene.scroll_offset(paging_list).1 - 150.0).abs() < 0.5);
}

/// Independent bespoke RK4 spring-damper [`ScrollPhysicsEngine`] proving full whole-engine
/// interchangeability without using [`nativeview_scroll_physics::PooledScrollPhysics`].
struct Rk4SpringScrollEngine {
    node: Option<NodeId>,
    pos: f32,
    vel: f32,
    target: f32,
    max: f32,
    stiffness: f32,
    damping: f32,
}

impl Rk4SpringScrollEngine {
    fn new(stiffness: f32, damping: f32) -> Self {
        Self {
            node: None,
            pos: 0.0,
            vel: 0.0,
            target: 0.0,
            max: 0.0,
            stiffness,
            damping,
        }
    }

    fn accel(&self, x: f32, v: f32) -> f32 {
        -self.stiffness * (x - self.target) - self.damping * v
    }

    fn rk4_step(&mut self, dt: f32) {
        let (x, v) = (self.pos, self.vel);
        let k1x = v;
        let k1v = self.accel(x, v);
        let k2x = v + 0.5 * dt * k1v;
        let k2v = self.accel(x + 0.5 * dt * k1x, k2x);
        let k3x = v + 0.5 * dt * k2v;
        let k3v = self.accel(x + 0.5 * dt * k2x, k3x);
        let k4x = v + dt * k3v;
        let k4v = self.accel(x + dt * k3x, k4x);
        self.pos = (x + (dt / 6.0) * (k1x + 2.0 * k2x + 2.0 * k3x + k4x)).clamp(0.0, self.max);
        self.vel = v + (dt / 6.0) * (k1v + 2.0 * k2v + 2.0 * k3v + k4v);
    }
}

impl ScrollPhysicsEngine for Rk4SpringScrollEngine {
    fn on_scroll_delta(
        &mut self,
        ctx: &ScrollContainerCtx<'_>,
        _dx: f32,
        dy: f32,
        _kind: ScrollInputKind,
        out: &mut ScrollDeltaResult,
    ) {
        if !ctx.allow_axes.1 || ctx.max_offset.1 <= 0.0 || dy.abs() <= 1e-4 {
            return;
        }
        let base = if self.node == Some(ctx.node) {
            self.target
        } else {
            self.pos = ctx.offset.1;
            self.vel = 0.0;
            ctx.offset.1
        };
        let next_target = (base + dy).clamp(0.0, ctx.max_offset.1);
        let used = next_target - base;
        if used.abs() > 1e-4 {
            self.node = Some(ctx.node);
            self.target = next_target;
            self.max = ctx.max_offset.1;
            out.remaining.1 = dy - used;
            out.consumed_y = true;
            out.visual_changed = true;
        }
    }

    fn step(
        &mut self,
        _store: &NodeStore,
        _bounds: &dyn ScrollBoundsLookup,
        scroll: &mut ScrollOffsets,
        dt_s: f32,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) -> bool {
        let Some(id) = self.node else {
            return false;
        };
        let prev = self.pos;
        self.rk4_step(dt_s.min(0.02));
        let settled = (self.pos - self.target).abs() < 0.25 && self.vel.abs() < 2.0;
        if settled {
            self.pos = self.target;
            self.vel = 0.0;
            self.node = None;
        }
        if (self.pos - prev).abs() > 1e-4 || settled {
            scroll.set_raw(id, 0.0, self.pos);
            out_visual.push(id);
            out_clamped.push(id);
        }
        self.node.is_some()
    }

    fn has_active(&self) -> bool {
        self.node.is_some()
    }

    fn cancel_node(&mut self, node: NodeId) {
        if self.node == Some(node) {
            self.node = None;
        }
    }

    fn clear(&mut self) {
        self.node = None;
    }
}

#[test]
fn bespoke_rk4_engine_swaps_cleanly_into_laid_out_scene_and_skia_backend() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let sc = {
        let mut tx = store.tx();
        let sc = tx.create();
        let child = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(child)
            .width(Length::points(200.0))
            .height(Length::points(1200.0))
            .flex_shrink(0.0);
        tx.set_children(sc, &[child]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 200.0,
        height: 200.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    scene.set_scroll_physics(Box::new(Rk4SpringScrollEngine::new(220.0, 28.0)));

    let out = scene.apply_scroll_chain(&store, sc, 0.0, 250.0, ScrollInputKind::DiscreteLines);
    assert!(out.consumed_y && out.active_physics);
    assert_eq!(scene.scroll_offset(sc).1, 0.0);

    let mut steps = 0;
    while scene.has_active_scroll_physics() && steps < 400 {
        let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
        steps += 1;
    }
    assert!(!scene.has_active_scroll_physics());
    assert!((scene.scroll_offset(sc).1 - 250.0).abs() < 0.5);
    assert!(steps > 10);

    #[cfg(not(target_arch = "wasm32"))]
    {
        use nativeview_abi::SurfaceId;
        use nativeview_backend_skia::SkiaBackend;
        use nativeview_engine::StoreBackend;

        let mut backend = SkiaBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 200.0,
                height: 200.0,
                scale_factor: 1.0,
            },
        );
        backend.set_scroll_physics(Box::new(Rk4SpringScrollEngine::new(220.0, 28.0)));
        backend.commit(&store, &changes).unwrap();

        let _ =
            backend.apply_scroll_chain(&store, sc, 0.0, 180.0, ScrollInputKind::DiscreteLines);
        assert!(backend.needs_next_frame());
        for _ in 0..400 {
            let (active, _) = backend.step_scroll_physics(&store, 1.0 / 120.0);
            if !active {
                break;
            }
        }
        assert!(!backend.needs_next_frame());
        assert!((backend.scroll_offset(sc).1 - 180.0).abs() < 0.5);
    }
}
