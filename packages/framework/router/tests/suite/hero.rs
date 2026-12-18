//! Integration, edge-case, and zero-allocation tests for shared-element [`Hero`] transitions
//! (`HeroStore`, `HeroRegistry`, and `Hero` across `RouterProvider` & standalone scopes).

use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Mutex;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_router::view_ui::prelude::*;
use nativeview_store::{NodeId, NodeStore};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Transform, Visual};
use nativeview_tables::transform::Transform2D;
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_view::{Node, ReactiveSurface, Text};

static HERO_ALLOC_LOCK: Mutex<()> = Mutex::new(());

define_routes! {
    pub enum HeroRoute {
        #[route("/", title = "List")]
        List,
        #[route("/item/:id", title = "Detail")]
        Detail { id: u32 },
        #[route("/settings", title = "Settings")]
        Settings,
    }
}

fn find_by_test_id(store: &NodeStore, target: &str) -> Option<NodeId> {
    store.find_by_test_id(target)
}

fn send_layout(surface: &mut ReactiveSurface, node: NodeId, x: f32, y: f32, w: f32, h: f32) {
    let mut batch = EventBatchBuf::new();
    batch.push_layout(nativeview_abi::LayoutEventInput { surface: SurfaceId::new(1, 0), node, timestamp: TimestampUs(1), x, y, width: w, height: h });
    surface.dispatch_events(batch.as_validated());
}

fn read_transform(store: &NodeStore, node: NodeId) -> Transform2D {
    store
        .try_row::<Transform>(node)
        .map(|r| {
            Transform2D::translate(r.translate_x(), r.translate_y())
                .with_scale_xy(r.scale_x(), r.scale_y())
                .with_rotate(r.rotate_deg())
                .with_origin(r.origin_x(), r.origin_y())
        })
        .unwrap_or_default()
}

fn assert_approx(actual: f32, expected: f32, eps: f32, label: &str) {
    assert!(
        (actual - expected).abs() <= eps,
        "{label}: expected {expected} ± {eps}, got {actual}"
    );
}

#[test]
fn hero_route_transition_applies_exact_flip_transform_and_settles_to_identity() {
    let nav_slot: Rc<RefCell<Option<Navigator<HeroRoute>>>> = Rc::new(RefCell::new(None));
    let reg_slot: Rc<RefCell<Option<HeroRegistry>>> = Rc::new(RefCell::new(None));
    let nav_capture = Rc::clone(&nav_slot);
    let reg_capture = Rc::clone(&reg_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let nav_c = Rc::clone(&nav_capture);
        let reg_c = Rc::clone(&reg_capture);
        RouterProvider::new(HeroRoute::List, move |route| {
            *nav_c.borrow_mut() = Some(use_router::<HeroRoute>());
            *reg_c.borrow_mut() = Some(use_hero_registry());
            match route {
                HeroRoute::List => Hero::new("cover", Text("Thumb"))
                    .border_radius(16.0)
                    .test_id("hero-list"),
                HeroRoute::Detail { .. } => Hero::new("cover", Text("Banner"))
                    .border_radius(0.0)
                    .spring(SpringSpec::snappy())
                    .test_id("hero-detail"),
                HeroRoute::Settings => Hero::new("unrelated", Text("Settings"))
                    .test_id("hero-settings"),
            }
        })
        .retention(nativeview_router::RetentionPolicy::Unmount)
    });
    let _ = surface.reconcile(FrameId(1));

    let nav = nav_slot.borrow().expect("navigator");
    let reg = reg_slot.borrow().expect("hero registry");
    assert_eq!(surface.runtime().run(|| reg.active_flight_count()), 0);

    // 1. Measure List hero thumbnail: (20, 40, 120, 120), r=16 -> center = (80, 100).
    let list_node = find_by_test_id(surface.store(), "hero-list").expect("hero-list");
    send_layout(&mut surface, list_node, 20.0, 40.0, 120.0, 120.0);
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(surface.runtime().run(|| reg.active_flight_count()), 0);
    assert_eq!(
        surface.runtime().run(|| reg.last_rect("cover")),
        Some(HeroRect::new(20.0, 40.0, 120.0, 120.0, 16.0))
    );

    // 2. Navigate List -> Detail; measure Detail banner: (0, 0, 360, 240), r=0 -> center = (180, 120).
    surface.runtime().run(|| {
        nav.push(HeroRoute::Detail { id: 7 }).unwrap();
    });
    let _ = surface.reconcile(FrameId(3));
    let detail_node = find_by_test_id(surface.store(), "hero-detail").expect("hero-detail");
    send_layout(&mut surface, detail_node, 0.0, 0.0, 360.0, 240.0);
    let _ = surface.reconcile(FrameId(4));

    assert_eq!(surface.runtime().run(|| reg.active_flight_count()), 1);
    assert!(surface.store().try_row::<Transform>(detail_node).is_some());
    let tf = read_transform(surface.store(), detail_node);
    assert_approx(tf.translate_x, -100.0, 1e-3, "initial translate_x");
    assert_approx(tf.translate_y, -20.0, 1e-3, "initial translate_y");
    assert_approx(tf.scale_x, 120.0 / 360.0, 1e-3, "initial scale_x");
    assert_approx(tf.scale_y, 120.0 / 240.0, 1e-3, "initial scale_y");
    let vis = surface
        .store()
        .try_row::<Visual>(detail_node)
        .expect("Visual row");
    assert_approx(vis.border_radius(), 16.0, 1e-3, "initial border_radius");

    // 3. Advance spring at 60Hz until settled; confirm transform clears and radius reaches 0.
    let mut frames = 0u32;
    let mut saw_mid_frame = false;
    loop {
        let active = surface.runtime().run(|| reg.step(1.0 / 60.0));
        frames += 1;
        let _ = surface.reconcile(FrameId(4 + u64::from(frames)));
        if frames == 5 {
            let mid = read_transform(surface.store(), detail_node);
            assert!(mid.translate_x > -100.0 && mid.translate_x < 0.0, "mid={mid:?}");
            assert!(mid.scale_x > 120.0 / 360.0 && mid.scale_x < 1.0, "mid={mid:?}");
            saw_mid_frame = true;
        }
        if !active || frames > 300 {
            break;
        }
    }
    assert!(saw_mid_frame);
    assert!(frames < 240, "spring should settle promptly, took {frames} frames");
    assert_eq!(surface.runtime().run(|| reg.active_flight_count()), 0);
    let settled_tf = read_transform(surface.store(), detail_node);
    assert!(settled_tf.is_identity(), "expected identity transform after settle, got {settled_tf:?}");
    let settled_r = surface
        .store()
        .try_row::<Visual>(detail_node)
        .map(|v| v.border_radius())
        .unwrap_or(0.0);
    assert_approx(settled_r, 0.0, 1e-3, "settled border_radius");

    // 4. Pop back to List -> reverse Hero flight launches from Detail (0,0,360,240,0) -> List (20,40,120,120,16).
    surface.runtime().run(|| {
        nav.pop().unwrap();
    });
    let _ = surface.reconcile(FrameId(500));
    let list_node_back = find_by_test_id(surface.store(), "hero-list").expect("hero-list back");
    send_layout(&mut surface, list_node_back, 20.0, 40.0, 120.0, 120.0);
    let _ = surface.reconcile(FrameId(501));

    assert_eq!(surface.runtime().run(|| reg.active_flight_count()), 1);
    let back_tf = read_transform(surface.store(), list_node_back);
    assert_approx(back_tf.translate_x, 100.0, 1e-3, "reverse translate_x");
    assert_approx(back_tf.translate_y, 20.0, 1e-3, "reverse translate_y");
    assert_approx(back_tf.scale_x, 3.0, 1e-3, "reverse scale_x");
    assert_approx(back_tf.scale_y, 2.0, 1e-3, "reverse scale_y");
}

#[test]
fn hero_store_handles_mid_flight_interruption_retarget_scrub_reverse_and_ownership() {
    let mut store = HeroStore::new();

    // Mount A, measure, unmount A, mount B, launch flight.
    let a_id = store.register_mount("card");
    assert!(store
        .on_layout("card", a_id, HeroRect::new(0.0, 0.0, 100.0, 100.0, 8.0), None)
        .is_none());
    store.on_unmount("card", a_id);

    let b_id = store.register_mount("card");
    let start = store
        .on_layout("card", b_id, HeroRect::new(200.0, 100.0, 300.0, 200.0, 0.0), None)
        .expect("flight starts");
    assert_approx(start.progress, 0.0, 1e-4, "start progress");

    // Advance partway, then live-retarget destination (e.g. window resize).
    for _ in 0..4 {
        assert!(store.step(1.0 / 60.0));
    }
    let before_retarget = store.transform("card").expect("mid-flight");
    let after_retarget = store
        .on_layout("card", b_id, HeroRect::new(240.0, 120.0, 320.0, 220.0, 0.0), None)
        .expect("retargeted");
    // The live flying rect is continuous across the retarget (zero teleportation); only the
    // FLIP base moves to the new layout box and progress is re-projected onto from -> new_to.
    let (b, a) = (before_retarget.current_rect, after_retarget.current_rect);
    for (x, y, label) in [
        (a.x, b.x, "retarget keeps live x"),
        (a.y, b.y, "retarget keeps live y"),
        (a.width, b.width, "retarget keeps live width"),
        (a.height, b.height, "retarget keeps live height"),
    ] {
        assert_approx(x, y, 1e-3, label);
    }
    assert!(after_retarget.progress > 0.0 && after_retarget.progress < before_retarget.progress);

    // Mid-flight unmount snapshots exact live interpolated rect (zero teleportation!).
    let mid_rect = after_retarget.current_rect;
    store.on_unmount("card", b_id);
    assert_eq!(store.last_rect("card"), Some(mid_rect));
    assert!(!store.has_active_flights());

    // Overlapping ownership: mount C, then Modal D mounts same tag before C unmounts.
    let c_id = store.register_mount("card");
    let _ = store.on_layout("card", c_id, HeroRect::new(0.0, 0.0, 100.0, 100.0, 8.0), None);
    while store.step(1.0 / 60.0) {}

    let d_id = store.register_mount("card");
    let modal_tf = store
        .on_layout("card", d_id, HeroRect::new(50.0, 50.0, 400.0, 400.0, 20.0), None)
        .expect("modal launches from C rect");
    assert_approx(modal_tf.scale_x, 0.25, 1e-3, "modal initial scale");

    // Stale unmount of C must NOT clobber Modal D's active flight!
    assert!(!store.on_unmount("card", c_id));
    assert_eq!(store.active_flight_count(), 1);
    assert!(store.transform_for_mount("card", d_id).is_some());
    assert!(store.transform_for_mount("card", c_id).is_none());

    // Mid-flight reverse flips direction and settles back to source rect without teleporting.
    assert!(store.reverse("card"));
    while store.step(1.0 / 60.0) {}
    assert_eq!(store.active_flight_count(), 0);
    assert_eq!(
        store.last_rect("card"),
        Some(HeroRect::new(0.0, 0.0, 100.0, 100.0, 8.0))
    );
    let settled_rev = store
        .transform_for_mount("card", d_id)
        .expect("settled reversed flight retains transform until unmount/reset");
    assert_approx(settled_rev.progress, 0.0, 1e-4, "settled reversed progress");
    assert_approx(settled_rev.scale_x, 0.25, 1e-3, "settled reversed scale_x");

    // Interactive return scrub from settled state + release cancel.
    assert!(store.on_unmount("card", d_id));
    let e_id = store.register_mount("card");
    let _ = store.on_layout("card", e_id, HeroRect::new(100.0, 200.0, 300.0, 300.0, 0.0), None);
    while store.step(1.0 / 60.0) {}
    let scrubbed = store.scrub_return("card", 0.5).expect("scrub_return");
    assert_approx(scrubbed.progress, 0.5, 1e-4, "scrub midpoint progress");
    assert_approx(scrubbed.border_radius, 4.0, 1e-3, "scrub midpoint radius");
    assert!(store.release_all(1.0, true));
    while store.step(1.0 / 60.0) {}
    assert_eq!(
        store.last_rect("card"),
        Some(HeroRect::new(100.0, 200.0, 300.0, 300.0, 0.0))
    );
}

#[test]
fn hero_overlapping_modal_gates_owner_and_launches_return_flight_on_dismiss() {
    use nativeview_reactive::Signal;
    use nativeview_view::Show;

    let reg_slot: Rc<RefCell<Option<HeroRegistry>>> = Rc::new(RefCell::new(None));
    let modal_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let reg_c = Rc::clone(&reg_slot);
    let modal_c = Rc::clone(&modal_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let reg = HeroRegistry::provide();
        let show_modal = Signal::new(false);
        *reg_c.borrow_mut() = Some(reg);
        *modal_c.borrow_mut() = Some(show_modal);

        Node::new()
            .child(
                Hero::new("photo", Text("Route A"))
                    .border_radius(12.0)
                    .test_id("route-hero"),
            )
            .child(
                Hero::new("idle-other", Text("Unrelated"))
                    .border_radius(f32::INFINITY)
                    .test_id("idle-hero"),
            )
            .child(Show::new(show_modal, move || {
                Hero::new("photo", Text("Modal B"))
                    .border_radius(24.0)
                    .test_id("modal-hero")
            }))
    });
    let _ = surface.reconcile(FrameId(1));

    let reg = reg_slot.borrow().expect("registry");
    let show_modal = modal_slot.borrow().expect("show_modal");

    // Measure Route A hero (10, 20, 100, 100), r=12 -> center (60, 70).
    let route_node = find_by_test_id(surface.store(), "route-hero").expect("route-hero");
    send_layout(&mut surface, route_node, 10.0, 20.0, 100.0, 100.0);
    let idle_node = find_by_test_id(surface.store(), "idle-hero").expect("idle-hero");
    send_layout(&mut surface, idle_node, 200.0, 20.0, 80.0, 80.0);
    let _ = surface.reconcile(FrameId(2));
    // Non-finite border_radius(INFINITY) was ignored; idle hero layout rect is valid & finite.
    assert_eq!(
        surface.runtime().run(|| reg.last_rect("idle-other")),
        Some(HeroRect::new(200.0, 20.0, 80.0, 80.0, 0.0))
    );

    // Open overlapping Modal B while Route A stays mounted.
    surface.runtime().run(|| show_modal.set(true));
    let _ = surface.reconcile(FrameId(3));
    let modal_node = find_by_test_id(surface.store(), "modal-hero").expect("modal-hero");
    // Modal B laid out at (0, 0, 400, 400), r=24 -> center (200, 200).
    send_layout(&mut surface, modal_node, 0.0, 0.0, 400.0, 400.0);
    let _ = surface.reconcile(FrameId(4));

    // P0 #1: Modal B gets FLIP transform; underlying Route A MUST remain identity!
    assert_eq!(surface.runtime().run(|| reg.active_flight_count()), 1);
    let modal_tf = read_transform(surface.store(), modal_node);
    assert_approx(modal_tf.scale_x, 0.25, 1e-3, "modal scale_x");
    let route_tf_during_modal = read_transform(surface.store(), route_node);
    assert!(
        route_tf_during_modal.is_identity(),
        "underlying Route A hero must NOT be transformed while Modal B owns tag, got {route_tf_during_modal:?}"
    );

    // Identical repeat layout on Modal B must be a no-op (no rev bump).
    let rev_before = surface.runtime().run(|| reg.rev_signal().peek());
    send_layout(&mut surface, modal_node, 0.0, 0.0, 400.0, 400.0);
    assert_eq!(surface.runtime().run(|| reg.rev_signal().peek()), rev_before);

    // Settle Modal B, then dismiss it -> P0 #2: Route A regains ownership & launches return flight!
    let mut f = 5u64;
    while surface.runtime().run(|| reg.step_frame(1.0 / 60.0)) {
        let _ = surface.reconcile(FrameId(f));
        f += 1;
    }
    let _ = surface.reconcile(FrameId(f));
    assert_eq!(surface.runtime().run(|| reg.active_flight_count()), 0);

    surface.runtime().run(|| show_modal.set(false));
    let _ = surface.reconcile(FrameId(f + 1));

    assert_eq!(surface.runtime().run(|| reg.active_flight_count()), 1);
    assert!(surface.runtime().run(|| reg.is_active()));
    let return_tf = read_transform(surface.store(), route_node);
    assert_approx(return_tf.scale_x, 4.0, 1e-3, "return flight scale_x");
    assert_approx(return_tf.translate_x, 140.0, 1e-3, "return flight translate_x");
    assert_approx(return_tf.translate_y, 130.0, 1e-3, "return flight translate_y");

    // Settle return flight -> Route A rests cleanly at identity.
    let mut k = f + 2;
    while surface.runtime().run(|| reg.step_frame(1.0 / 60.0)) {
        let _ = surface.reconcile(FrameId(k));
        k += 1;
    }
    let _ = surface.reconcile(FrameId(k));
    assert!(read_transform(surface.store(), route_node).is_identity());
    assert!(!surface.runtime().run(|| reg.is_active()));
}

#[test]
fn hero_reversed_settle_keeps_visual_transform_and_scrub_return_zero_is_non_sticky() {
    let reg_slot: Rc<RefCell<Option<HeroRegistry>>> = Rc::new(RefCell::new(None));
    let reg_c = Rc::clone(&reg_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let reg = HeroRegistry::provide();
        *reg_c.borrow_mut() = Some(reg);
        Hero::new("card", Text("Dest"))
            .border_radius(0.0)
            .test_id("dest-hero")
    });
    let _ = surface.reconcile(FrameId(1));
    let reg = reg_slot.borrow().expect("registry");

    // Pre-seed departed source rect, trigger flight via mount + layout.
    surface.runtime().run(|| {
        reg.record_rect("card", HeroRect::new(0.0, 0.0, 100.0, 100.0, 16.0));
        reg.begin_flight("card", HeroRect::new(200.0, 0.0, 200.0, 200.0, 0.0), None);
    });
    let _ = surface.reconcile(FrameId(2));
    let dest_node = find_by_test_id(surface.store(), "dest-hero").expect("dest-hero");
    assert!(surface.runtime().run(|| reg.step(1.0 / 60.0)));
    let _ = surface.reconcile(FrameId(3));

    // P0 #3: Reverse mid-flight and step until settled -> node stays visually at source (no teleport!).
    assert!(surface.runtime().run(|| reg.reverse("card")));
    let mut fid = 4u64;
    while surface.runtime().run(|| reg.step(1.0 / 60.0)) {
        let _ = surface.reconcile(FrameId(fid));
        fid += 1;
    }
    let _ = surface.reconcile(FrameId(fid));
    assert!(!surface.runtime().run(|| reg.is_active()));
    let held_tf = read_transform(surface.store(), dest_node);
    assert_approx(held_tf.scale_x, 0.5, 1e-3, "settled reversed scale_x held");
    assert_approx(held_tf.translate_x, -250.0, 1e-3, "settled reversed translate_x held");

    // Explicit reset releases held reversed transform cleanly back to identity.
    assert!(surface.runtime().run(|| reg.reset_settled_transform("card")));
    let _ = surface.reconcile(FrameId(fid + 1));
    assert!(read_transform(surface.store(), dest_node).is_identity());

    // P1 #8: scrub_return(0.0) and scrub_return(NaN) at rest must NOT create a sticky active flight.
    send_layout(&mut surface, dest_node, 200.0, 0.0, 200.0, 200.0);
    let _ = surface.reconcile(FrameId(fid + 2));
    assert!(surface.runtime().run(|| reg.scrub_return("card", 0.0)).is_none());
    assert!(surface.runtime().run(|| reg.scrub_return("card", f32::NAN)).is_none());
    assert!(!surface.runtime().run(|| reg.scrub_return_all(0.0)));
    assert!(!surface.runtime().run(|| reg.scrub_return_all(f32::NAN)));
    assert!(!surface.runtime().run(|| reg.is_active()));
    assert_eq!(surface.runtime().run(|| reg.active_flight_count()), 0);

    // P1 #8: Bounded LRU eviction for ownerless departed entries.
    let mut bounded = HeroStore::new();
    bounded.set_max_departed_entries(4);
    for i in 0..10_u32 {
        bounded.record_rect(format!("item-{i}"), HeroRect::new(0.0, 0.0, 50.0, 50.0, 0.0));
    }
    assert_eq!(bounded.entry_count(), 4);
    assert!(bounded.last_rect("item-0").is_none());
    assert!(bounded.last_rect("item-9").is_some());
}

#[test]
fn hero_respects_reduced_motion_invalid_rects_and_standalone_fallback() {
    let mut store = HeroStore::new();
    let id1 = store.register_mount("avatar");
    // Degenerate 0x0 or NaN rects are ignored.
    assert!(store
        .on_layout("avatar", id1, HeroRect::new(0.0, 0.0, 0.0, 0.0, 0.0), None)
        .is_none());
    assert!(store
        .on_layout("avatar", id1, HeroRect::new(f32::NAN, 0.0, 50.0, 50.0, 0.0), None)
        .is_none());
    assert_eq!(store.last_rect("avatar"), None);

    // Valid rect recorded, then reduced motion snaps immediately.
    let _ = store.on_layout("avatar", id1, HeroRect::new(10.0, 10.0, 48.0, 48.0, 24.0), None);
    store.on_unmount("avatar", id1);
    store.set_reduced_motion(true);
    let id2 = store.register_mount("avatar");
    assert!(store
        .on_layout("avatar", id2, HeroRect::new(100.0, 100.0, 200.0, 200.0, 12.0), None)
        .is_none());
    assert_eq!(store.active_flight_count(), 0);
    assert!(store.scrub_return("avatar", 0.5).is_none());

    // Pure corner-radius morph (identical x/y/w/h, only border_radius changes) must still animate.
    let mut store_r = HeroStore::new();
    let r1 = store_r.register_mount("pill");
    let _ = store_r.on_layout("pill", r1, HeroRect::new(10.0, 10.0, 100.0, 100.0, 50.0), None);
    store_r.on_unmount("pill", r1);
    let r2 = store_r.register_mount("pill");
    let r_tf = store_r
        .on_layout("pill", r2, HeroRect::new(10.0, 10.0, 100.0, 100.0, 8.0), None)
        .expect("radius-only morph launches flight");
    assert!(r_tf.is_identity());
    assert_approx(r_tf.border_radius, 50.0, 1e-3, "initial morphed radius");
    // NaN back_progress safely clamps to 0.0 (progress = 1.0) instead of producing NaN.
    let nan_scrub = store_r.scrub_return("pill", f32::NAN).expect("nan scrub clamped");
    assert!(nan_scrub.border_radius.is_finite());
    assert_approx(nan_scrub.progress, 1.0, 1e-4, "nan scrub progress");

    // Standalone Hero mounted outside any RouterProvider/HeroRegistry renders cleanly without panic.
    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), || {
        Hero::new("standalone", Node::new().child(Text("Safe")))
            .border_radius(8.0)
            .style(TypedStyle::new().width_px(80.0).height_px(80.0))
            .test_id("standalone-hero")
    });
    let _ = surface.reconcile(FrameId(1));
    let node = find_by_test_id(surface.store(), "standalone-hero").expect("standalone hero node");
    let vis = surface.store().try_row::<Visual>(node).expect("visual");
    assert_approx(vis.border_radius(), 8.0, 1e-3, "standalone border_radius");
}

#[test]
fn hero_store_steady_state_lifecycle_is_zero_allocation() {
    let _guard = HERO_ALLOC_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Positive control: prove CountingAlloc observes real heap allocations.
    let (_, probe) = count_allocs(|| {
        let boxed = black_box(Box::new(123_u64));
        black_box(*boxed)
    });
    assert!(probe >= 1, "positive control must record >= 1 alloc");

    let mut store = HeroStore::new();
    let warm_id = store.register_mount("hero-card");
    let _ = store.on_layout(
        "hero-card",
        warm_id,
        HeroRect::new(16.0, 24.0, 120.0, 90.0, 12.0),
        None,
    );
    store.on_unmount("hero-card", warm_id);

    let (_, allocs) = count_allocs(|| {
        for i in 0..500_u32 {
            let m = store.register_mount("hero-card");
            let dst = if i % 2 == 0 {
                HeroRect::new(0.0, 0.0, 360.0, 240.0, 0.0)
            } else {
                HeroRect::new(16.0, 24.0, 120.0, 90.0, 12.0)
            };
            let _ = black_box(store.on_layout("hero-card", m, dst, None));
            for _ in 0..8 {
                let _ = black_box(store.step(1.0 / 60.0));
                let _ = black_box(store.transform("hero-card"));
            }
            let _ = black_box(store.scrub("hero-card", 0.4));
            let _ = black_box(store.release("hero-card", 1.2, true));
            let _ = black_box(store.reverse("hero-card"));
            store.on_unmount("hero-card", m);
        }
    });

    assert_eq!(
        allocs, 0,
        "steady-state HeroStore lifecycle allocated {allocs} times"
    );
}

#[test]
fn hero_emits_shared_transition_by_default_and_coordinates_native_zoom_and_client_flight() {
    use nativeview_abi::NV_HOST_CAP_NATIVE_ZOOM_TRANSITION;
    use nativeview_interop::traits::{
        provide_root_trait_store, ReactiveTraitStore, RealizedTables, TraitStore,
    };
    use nativeview_tables::tables::{SharedTransition, SharedTransitionMode, SharedTransitionRole};

    // 1. Standalone Hero attaches SharedTransition by default; cross_platform() opts out.
    let mut standalone = ReactiveSurface::new(SurfaceId::new(1, 0), || {
        Node::new()
            .child(Hero::new("cover/42", Text("Default")).test_id("h-default"))
            .child(Hero::new("cover/42", Text("OptOut")).cross_platform().test_id("h-optout"))
            .child(Hero::zoom_destination("cover/42", Text("Dest")).test_id("h-dest"))
    });
    let _ = standalone.reconcile(FrameId(1));
    let def_id = find_by_test_id(standalone.store(), "h-default").unwrap();
    let st_def = standalone.store().try_row::<SharedTransition>(def_id).expect("default SharedTransition");
    assert_eq!(st_def.tag(), "cover/42");
    assert_eq!(st_def.mode(), SharedTransitionMode::Native);
    assert_eq!(st_def.role(), SharedTransitionRole::Element);
    let optout_id = find_by_test_id(standalone.store(), "h-optout").unwrap();
    assert!(standalone.store().try_row::<SharedTransition>(optout_id).is_none());
    let dest_id = find_by_test_id(standalone.store(), "h-dest").unwrap();
    let st_dest = standalone.store().try_row::<SharedTransition>(dest_id).expect("dest SharedTransition");
    assert_eq!(st_dest.role(), SharedTransitionRole::ZoomDestination);

    // 2. On a host advertising NV_HOST_CAP_NATIVE_ZOOM_TRANSITION, pushing a route with a matching
    //    Hero automatically claims ZoomDestination on the active slot and suppresses client FLIP.
    let nav_slot: Rc<RefCell<Option<Navigator<HeroRoute>>>> = Rc::new(RefCell::new(None));
    let nav_cap = Rc::clone(&nav_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let mut ts = TraitStore::default();
        ts.set::<RealizedTables>(RealizedTables::from_keys([NV_HOST_CAP_NATIVE_ZOOM_TRANSITION.0]));
        provide_root_trait_store(ReactiveTraitStore::new(ts));
        let nav_c = Rc::clone(&nav_cap);
        RouterProvider::new(HeroRoute::List, move |route| {
            *nav_c.borrow_mut() = Some(use_router::<HeroRoute>());
            match route {
                HeroRoute::List => Hero::new("photo-1", Text("Thumb")).test_id("z-thumb"),
                HeroRoute::Detail { .. } => Hero::new("photo-1", Text("Banner")).test_id("z-detail"),
                HeroRoute::Settings => Hero::new("other", Text("Settings")).test_id("z-other"),
            }
        })
        .retention(nativeview_router::RetentionPolicy::KeepStack { max_alive: 4 })
    });
    let _ = surface.reconcile(FrameId(1));
    let nav = nav_slot.borrow().expect("navigator");
    let thumb_id = find_by_test_id(surface.store(), "z-thumb").unwrap();
    send_layout(&mut surface, thumb_id, 10.0, 20.0, 80.0, 80.0);
    let _ = surface.reconcile(FrameId(2));

    surface.runtime().run(|| nav.push(HeroRoute::Detail { id: 1 })).unwrap();
    let _ = surface.reconcile(FrameId(3));

    // Active route slot wrapper must carry SharedTransitionRole::ZoomDestination for "photo-1".
    let zoom_dest_count = surface
        .store()
        .table_storage(<SharedTransition as nativeview_store::NvTable>::slot())
        .map_or(0, |s| {
            s.owners
                .iter()
                .filter(|&&nid| {
                    surface.store().is_live(nid)
                        && surface.store().try_row::<SharedTransition>(nid).is_some_and(|st| {
                            st.tag() == "photo-1" && st.role() == SharedTransitionRole::ZoomDestination
                        })
                })
                .count()
        });
    assert_eq!(zoom_dest_count, 1, "active route slot must claim ZoomDestination");

    // Delivering destination layout does not apply competing Transform2D on native-zoom host.
    let detail_id = find_by_test_id(surface.store(), "z-detail").unwrap();
    send_layout(&mut surface, detail_id, 0.0, 0.0, 390.0, 300.0);
    let _ = surface.reconcile(FrameId(4));
    assert!(
        surface.store().try_row::<Transform>(detail_id).is_none(),
        "native zoom host suppresses competing client-side FLIP transform"
    );
}
