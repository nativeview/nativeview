//! Integration & zero-alloc tests for Tier 2 `mobile-navigation-polish`:
//! - Synchronous `can_pop_sync` (with guards, modals, and `TabRouterState`).
//! - End-to-end `SurfaceRuntime` `SceneFact::BackHandler` transitions (`0 -> 1 -> 0`) and
//!   `"GoBack"` dispatch + top-layer `Overlay` yield.
//! - Zero-alloc `InteractiveBackGesture` (edge band, vertical-scroll yield, RTL, reduced motion,
//!   velocity flick, multi-touch, external Android 14+ progress, `CountingAlloc == 0`).
//! - Live `Outlet` interactive edge-swipe preview with non-zero layout `origin_x` and underlay.

use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Mutex;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId as AbiNodeId, SceneFact,
    SurfaceId, TimestampUs, CLOSE_KEY_GO_BACK,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::Viewport;
use nativeview_reactive::Signal;
use nativeview_router::view_ui::prelude::*;
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_test_support::text::live_texts;
use nativeview_view::{table_effect, table_fn, Node, ReactiveSurface, Text};
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

static ALLOC_LOCK: Mutex<()> = Mutex::new(());

define_routes! {
    pub enum MobileRoute {
        #[route("/", title = "Home")]
        Home,
        #[route("/detail/:id", title = "Detail")]
        Detail { id: u32 },
        #[route("/locked", title = "Locked")]
        Locked,
        #[route("/sheet", title = "Sheet")]
        Sheet,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MobileTab {
    Feed,
    Profile,
}

pub(crate) fn read_back_handler(rt: &SurfaceRuntime) -> u32 {
    let g = rt.acquire_scene().expect("acquire_scene");
    let f = g.facts().expect("facts");
    let bytes = f.bytes(SceneFact::BackHandler);
    u32::from_le_bytes(bytes.try_into().expect("4 bytes"))
}

#[test]
fn can_pop_sync_evaluates_stack_guards_modals_and_tabs_without_mutating() {
    let mut router = RouterState::new(MobileRoute::Home);
    assert!(!router.can_pop_sync());
    assert_eq!(router.previous_route(), None);

    router.push(MobileRoute::Detail { id: 7 }).unwrap();
    assert!(router.can_pop_sync());
    assert_eq!(router.previous_route(), Some(&MobileRoute::Home));

    // Blocking leave guard on `Locked` causes `can_pop_sync()` to return `false` synchronously
    // without mutating the history stack.
    router.add_guard_fn(|ctx| {
        if ctx.action == NavigationAction::Pop && ctx.from == Some(&MobileRoute::Locked) {
            GuardDecision::Block
        } else {
            GuardDecision::Allow
        }
    });
    router.push(MobileRoute::Locked).unwrap();
    assert!(router.can_go_back());
    assert!(!router.can_pop_sync());
    assert_eq!(router.depth(), 3);
    assert_eq!(router.pop(), Err(NavigationError::Blocked));

    // Opening a modal above a blocked route makes `can_pop_sync()` true again (Back dismisses modal).
    router.open_modal(MobileRoute::Sheet).unwrap();
    assert!(router.can_pop_sync());
    let dismissed = router.pop_or_dismiss().unwrap();
    assert_eq!(dismissed.action, NavigationAction::DismissModal);
    assert!(!router.has_modal());
    assert!(!router.can_pop_sync());

    // TabRouterState tracks per-tab stack depth and shared modals.
    let mut tabs = TabRouterState::new(
        vec![
            (MobileTab::Feed, MobileRoute::Home),
            (MobileTab::Profile, MobileRoute::Detail { id: 1 }),
        ],
        MobileTab::Feed,
    )
    .unwrap();
    assert!(!tabs.can_pop_sync());
    tabs.push(MobileRoute::Detail { id: 9 }).unwrap();
    assert!(tabs.can_pop_sync());
    assert_eq!(tabs.previous_route(), Some(&MobileRoute::Home));

    tabs.select_tab(MobileTab::Profile).unwrap();
    assert!(!tabs.can_pop_sync(), "Profile tab is at its root");
    tabs.open_modal(MobileRoute::Sheet).unwrap();
    assert!(tabs.can_pop_sync(), "shared modal makes Back available on any tab");
    tabs.pop_or_dismiss().unwrap();
    assert!(!tabs.can_pop_sync());

    tabs.select_tab(MobileTab::Feed).unwrap();
    assert!(tabs.can_pop_sync(), "Feed tab preserved depth 2");
    tabs.pop_or_dismiss().unwrap();
    assert!(!tabs.can_pop_sync());
}

#[test]
fn system_back_bridge_drives_scene_fact_and_yields_to_top_layer_overlays() {
    let last_route: Rc<RefCell<Option<MobileRoute>>> = Rc::new(RefCell::new(None));
    let route_c = Rc::clone(&last_route);
    let modal_open_flag: Rc<Cell<bool>> = Rc::new(Cell::new(false));
    let modal_c = Rc::clone(&modal_open_flag);
    let go_detail_id: Rc<Cell<Option<NodeId>>> = Rc::new(Cell::new(None));
    let open_modal_id: Rc<Cell<Option<NodeId>>> = Rc::new(Cell::new(None));
    let toggle_overlay_id: Rc<Cell<Option<NodeId>>> = Rc::new(Cell::new(None));
    let gd_c = Rc::clone(&go_detail_id);
    let om_c = Rc::clone(&open_modal_id);
    let to_c = Rc::clone(&toggle_overlay_id);

    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let overlay_open = Signal::new(false);
        let rc = Rc::clone(&route_c);
        let mc = Rc::clone(&modal_c);
        let gd = Rc::clone(&gd_c);
        let om = Rc::clone(&om_c);
        let to = Rc::clone(&to_c);
        RouterProvider::new(MobileRoute::Home, move |route| {
            let label = match route {
                MobileRoute::Home => "Home".to_owned(),
                MobileRoute::Detail { id } => format!("Detail:{id}"),
                MobileRoute::Locked => "Locked".to_owned(),
                MobileRoute::Sheet => "Sheet".to_owned(),
            };
            let nav = use_router::<MobileRoute>();
            let gd_n = Rc::clone(&gd);
            let om_n = Rc::clone(&om);
            let home = *route == MobileRoute::Home;
            let to_n = Rc::clone(&to);
            Node::new()
                .child(Text(label))
                .child(
                    Node::new()
                        .with(table_fn(move |_, id| gd_n.set(Some(id))))
                        .on_press(move |_| {
                            let _ = nav.push(MobileRoute::Detail { id: 42 });
                        }),
                )
                .child(
                    Node::new()
                        .with(table_fn(move |_, id| if home { om_n.set(Some(id)); }))
                        .on_press(move |_| {
                            let _ = nav.open_modal(MobileRoute::Sheet);
                        }),
                )
                .child(
                    Node::new()
                        .with(table_fn(move |_, id| to_n.set(Some(id))))
                        .on_press(move |_| overlay_open.set(!overlay_open.peek())),
                )
                .child(Node::new().with(table_effect(
                    overlay_open,
                    |tx, node, &open| {
                        tx.set(node, Overlay::LAYER, OverlayLayer::Modal);
                        let flags = if open {
                            OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE
                        } else {
                            OverlayFlags::CLOSE_ON_ESCAPE
                        };
                        tx.set(node, Overlay::OPTIONS, flags);
                    },
                )))
        })
        .retention(nativeview_router::RetentionPolicy::Unmount)
        .with_modal(move |m| {
            mc.set(true);
            Text(format!("Modal:{m:?}"))
        })
        .child(nativeview_view::LazyChildren::new(move || {
            // A navigation can reverse while both screens are still mounted.
            let route = use_route::<MobileRoute>();
            let observed = rc.clone();
            nativeview_reactive::create_effect(move || *observed.borrow_mut() = Some(route.get()));
            (Outlet::new(), ModalHost::new())
        }))
    });

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 390.0,
            height: 844.0,
            scale_factor: 1.0,
        })
        .app(Box::new(ReactiveRuntimeApp::new(surface)))
        .build();

    let press_node = |rt: &mut SurfaceRuntime, slot: &Rc<Cell<Option<NodeId>>>, ts: u64| {
        let id = slot.get().expect("node mounted");
        let mut ev = EventBatchBuf::new();
        ev.push_press(
            SurfaceId::ROOT,
            AbiNodeId::from_raw_or_null(id.raw()),
            TimestampUs(ts),
            1.0,
            1.0,
        );
        let _ = rt.dispatch_events(ev.as_validated()).expect("dispatch press");
        let _ = rt.tick(0.0).expect("post-press tick");
    };

    let send_go_back = |rt: &mut SurfaceRuntime, ts: u64| {
        let mut ev = EventBatchBuf::new();
        ev.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: AbiNodeId::ROOT, timestamp: TimestampUs(ts), key: CLOSE_KEY_GO_BACK, code: "BrowserBack", flags: EventFlags::EMPTY, key_code: 0 });
        let _ = rt.dispatch_events(ev.as_validated()).expect("dispatch GoBack");
        let _ = rt.tick(0.0).expect("post-back tick");
    };

    let _ = rt.tick(0.0).expect("initial tick");

    // 1. At stack root with no modal -> SceneFact::BackHandler == 0 (Predictive Back-to-Home!).
    assert_eq!(*last_route.borrow(), Some(MobileRoute::Home));
    assert_eq!(read_back_handler(&rt), 0, "root must not register BackHandler");

    // 2. Push Detail via press -> SceneFact::BackHandler flips to 1.
    press_node(&mut rt, &go_detail_id, 5);
    assert_eq!(*last_route.borrow(), Some(MobileRoute::Detail { id: 42 }));
    assert_eq!(read_back_handler(&rt), 1, "depth > 1 must register BackHandler");

    // 3. Open top-layer Overlay above pushed Detail -> GoBack must yield to overlay close first!
    press_node(&mut rt, &toggle_overlay_id, 10);
    send_go_back(&mut rt, 15);
    assert_eq!(
        *last_route.borrow(),
        Some(MobileRoute::Detail { id: 42 }),
        "router must NOT pop Detail while a close-owning top-layer overlay is open"
    );

    // 4. Close overlay; now GoBack pops Detail back to Home and clears SceneFact::BackHandler to 0!
    press_node(&mut rt, &toggle_overlay_id, 20);
    send_go_back(&mut rt, 25);
    assert_eq!(*last_route.borrow(), Some(MobileRoute::Home));
    assert_eq!(
        read_back_handler(&rt),
        0,
        "returning to stack root must clear SceneFact::BackHandler back to 0"
    );

    // 5. Router modal on root registers BackHandler = 1 and dismisses on GoBack -> 0.
    press_node(&mut rt, &open_modal_id, 30);
    assert!(modal_open_flag.get());
    assert_eq!(read_back_handler(&rt), 1);
    send_go_back(&mut rt, 35);
    assert_eq!(read_back_handler(&rt), 0);
}

#[test]
fn interactive_back_gesture_covers_edge_slop_vertical_yield_velocity_rtl_and_reduced_motion() {
    let mut g = InteractiveBackGesture::default();

    // Outside edge band or cannot pop -> Ignored.
    assert_eq!(
        g.pointer_down(1, 40.0, 200.0, 400.0, 0, true),
        EdgeSwipeOutcome::Ignored
    );
    assert_eq!(
        g.pointer_down(1, 10.0, 200.0, 400.0, 0, false),
        EdgeSwipeOutcome::Ignored
    );

    // Vertical scroll inside edge band yields immediately without hijacking scroll view.
    assert_eq!(
        g.pointer_down(1, 10.0, 200.0, 400.0, 0, true),
        EdgeSwipeOutcome::Pending
    );
    assert_eq!(
        g.pointer_move(1, 12.0, 212.0, 16_000),
        EdgeSwipeOutcome::Ignored
    );
    assert_eq!(g.phase(), EdgeSwipePhase::Idle);

    // Horizontal drag past slop locks, ignores other pointers, updates visual math, cancels below threshold.
    assert_eq!(
        g.pointer_down(1, 10.0, 200.0, 400.0, 0, true),
        EdgeSwipeOutcome::Pending
    );
    let EdgeSwipeOutcome::Updated(vis) = g.pointer_move(1, 110.0, 202.0, 200_000) else {
        panic!("expected Updated");
    };
    assert!((vis.progress - 0.25).abs() < 1e-4);
    assert!((vis.active_translate_x - 100.0).abs() < 1e-3);
    assert!((vis.underlay_translate_x - (-90.0)).abs() < 1e-3); // -(1 - 0.25) * 0.30 * 400
    assert!((vis.scrim_alpha - 0.1875).abs() < 1e-4);
    // Multi-touch second pointer is ignored.
    assert_eq!(
        g.pointer_move(2, 300.0, 200.0, 210_000),
        EdgeSwipeOutcome::Ignored
    );
    assert_eq!(
        g.pointer_up(1, 110.0, 202.0, 500_000),
        EdgeSwipeOutcome::Cancelled
    );
    assert_eq!(g.phase(), EdgeSwipePhase::Idle);

    // Distance commit (>= 35%).
    assert_eq!(
        g.pointer_down(3, 8.0, 100.0, 400.0, 0, true),
        EdgeSwipeOutcome::Pending
    );
    assert!(matches!(
        g.pointer_move(3, 168.0, 100.0, 500_000),
        EdgeSwipeOutcome::Updated(_)
    ));
    assert_eq!(
        g.pointer_up(3, 168.0, 100.0, 900_000),
        EdgeSwipeOutcome::Committed
    );

    // Fast flick commit (< 35% distance, >= 500 dp/s velocity).
    assert_eq!(
        g.pointer_down(4, 4.0, 100.0, 400.0, 0, true),
        EdgeSwipeOutcome::Pending
    );
    assert!(matches!(
        g.pointer_move(4, 44.0, 100.0, 40_000), // 40dp / 0.04s = 1000 dp/s
        EdgeSwipeOutcome::Updated(_)
    ));
    assert_eq!(
        g.pointer_up(4, 64.0, 100.0, 60_000),
        EdgeSwipeOutcome::Committed
    );

    // RTL mode: right edge activation + leftward swipe + mirrored translations.
    let mut rtl = InteractiveBackGesture::new(EdgeSwipeConfig::new().rtl(true));
    assert_eq!(
        rtl.pointer_down(5, 10.0, 100.0, 400.0, 0, true),
        EdgeSwipeOutcome::Ignored
    );
    assert_eq!(
        rtl.pointer_down(5, 390.0, 100.0, 400.0, 0, true),
        EdgeSwipeOutcome::Pending
    );
    let EdgeSwipeOutcome::Updated(rvis) = rtl.pointer_move(5, 190.0, 100.0, 100_000) else {
        panic!("expected RTL Updated");
    };
    assert!((rvis.progress - 0.5).abs() < 1e-4);
    assert!((rvis.active_translate_x - (-200.0)).abs() < 1e-3);
    assert!((rvis.underlay_translate_x - 60.0).abs() < 1e-3);
    assert_eq!(rtl.pointer_cancel(5), EdgeSwipeOutcome::Cancelled);

    // Reduced motion suppresses translation/parallax/scrim while preserving progress & commit.
    let mut rm = InteractiveBackGesture::new(EdgeSwipeConfig::new().reduced_motion(true));
    let EdgeSwipeOutcome::Updated(rm_vis) = rm.set_external_progress(0.5, 400.0, true) else {
        panic!("expected reduced-motion external progress");
    };
    assert!((rm_vis.progress - 0.5).abs() < 1e-4);
    assert_eq!(rm_vis.active_translate_x, 0.0);
    assert_eq!(rm_vis.underlay_translate_x, 0.0);
    assert_eq!(rm_vis.scrim_alpha, 0.0);
    assert_eq!(
        rm.set_external_progress(0.5, 400.0, false),
        EdgeSwipeOutcome::Cancelled
    );
}

#[test]
fn edge_flick_keeps_the_last_moving_sample_until_a_pause_or_reversal() {
    for rtl in [false, true] {
        let x = |dx: f32| if rtl { 396. - dx } else { 4. + dx };
        let mut g = InteractiveBackGesture::new(EdgeSwipeConfig::new().rtl(rtl));
        let mut flick = |dx, up| {
            g.pointer_down(1, x(0.), 20., 400., 0, true);
            g.pointer_move(1, x(dx), 20., 40_000);
            g.pointer_up(1, x(dx), 20., up)
        };
        assert_eq!(flick(20., 48_000), EdgeSwipeOutcome::Committed);
        assert_eq!(flick(19., 48_000), EdgeSwipeOutcome::Cancelled);
        assert_eq!(flick(80., 500_000), EdgeSwipeOutcome::Cancelled);
        g.pointer_down(1, x(0.), 20., 400., 0, true);
        g.pointer_move(1, x(190.), 20., 40_000);
        g.pointer_move(1, x(85.), 20., 56_000);
        assert_eq!(g.pointer_up(1, x(85.), 20., 64_000), EdgeSwipeOutcome::Cancelled);
    }
}

#[test]
fn interactive_back_gesture_is_zero_alloc_under_counting_alloc() {
    let _guard = ALLOC_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Positive control: prove CountingAlloc is active.
    let (probe, probe_allocs) = count_allocs(|| black_box(vec![1u8; 64]));
    drop(probe);
    assert!(probe_allocs >= 1, "CountingAlloc positive control failed");

    let mut g = InteractiveBackGesture::default();
    let (commits, allocs) = count_allocs(|| {
        let mut commits = 0u32;
        for i in 0..500u32 {
            let _ = g.pointer_down(black_box(i), 8.0, 100.0, 400.0, 0, true);
            let _ = g.pointer_move(black_box(i), 80.0, 101.0, 16_000);
            let _ = g.pointer_move(black_box(i), 200.0, 101.0, 32_000);
            if matches!(
                g.pointer_up(black_box(i), 220.0, 101.0, 48_000),
                EdgeSwipeOutcome::Committed
            ) {
                commits += 1;
            }
            let _ = g.pointer_down(black_box(i + 1000), 8.0, 100.0, 400.0, 0, true);
            let _ = g.pointer_move(black_box(i + 1000), 40.0, 100.0, 200_000);
            let _ = g.pointer_cancel(black_box(i + 1000));
        }
        commits
    });
    assert_eq!(allocs, 0, "InteractiveBackGesture must perform 0 heap allocs");
    assert_eq!(commits, 500);
}

#[test]
fn outlet_edge_swipe_renders_underlay_with_offset_origin_and_commits_pop() {
    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        RouterProvider::new(MobileRoute::Home, move |route| {
            let label = match route {
                MobileRoute::Home => "SCREEN:Home".to_owned(),
                MobileRoute::Detail { id } => format!("SCREEN:Detail:{id}"),
                MobileRoute::Locked => "SCREEN:Locked".to_owned(),
                MobileRoute::Sheet => "SCREEN:Sheet".to_owned(),
            };
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
                .child(Text(label))
                .child(
                    Link::new(MobileRoute::Detail { id: 99 }, Text("Push 99"))
                        .test_id("push-99"),
                )
        })
        .retention(nativeview_router::RetentionPolicy::Unmount)
        .with_edge_swipe_back(EdgeSwipeConfig::default())
        .child(nativeview_view::LazyChildren::new(|| {
            let gesture = use_back_gesture();
            Node::new()
                .child(Text(move || {
                    format!("GESTURE:{}|{:.3}", gesture.is_active(), gesture.progress())
                }))
                .child(Outlet::new())
        }))
    });

    let _ = surface.reconcile(FrameId(1));

    // Push Detail 99 via Link press.
    let link_id = surface.store().find_by_test_id("push-99").expect("push-99");
    let mut push_ev = EventBatchBuf::new();
    push_ev.push_press(
        SurfaceId::new(1, 0),
        AbiNodeId::from_raw_or_null(link_id.raw()),
        TimestampUs(0),
        1.0,
        1.0,
    );
    surface.dispatch_events(push_ev.as_validated());
    let _ = surface.reconcile(FrameId(2));
    let texts = live_texts(surface.store());
    assert!(
        texts.contains(&"SCREEN:Detail:99".to_owned()) && !texts.contains(&"SCREEN:Home".to_owned()),
        "underlay must not mount while idle, got {texts:?}"
    );
    assert!(texts.contains(&"GESTURE:false|0.000".to_owned()), "{texts:?}");

    // Locate the outlet container node (has PointerDown listener).
    let outlet_node = (1..surface.store().node_rows().len())
        .filter_map(|idx| {
            let row = &surface.store().node_rows()[idx];
            if !row.is_live() {
                return None;
            }
            let id = NodeId::new(idx as u32, row.generation);
            surface
                .store()
                .try_row::<nativeview_tables::tables::Interaction>(id)
                .filter(|i| i.listeners().contains(InteractionEvent::PointerDown))
                .map(|_| id)
        })
        .next()
        .expect("outlet pointer container node");

    // Deliver LayoutEvent with shifted origin_x = 100, width = 400 (e.g. beside a sidebar).
    let mut layout_ev = EventBatchBuf::new();
    layout_ev.push_layout(nativeview_abi::LayoutEventInput { surface: SurfaceId::new(1, 0), node: outlet_node, timestamp: TimestampUs(1), x: 100.0, y: 0.0, width: 400.0, height: 800.0 });
    surface.dispatch_events(layout_ev.as_validated());

    // Swipe starting at x = 110 (local_x = 10 <= 28dp edge) to x = 280 (local_x = 180, progress = 0.425).
    let mut down_move = EventBatchBuf::new();
    down_move.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), outlet_node, TimestampUs(10_000), InteractionEvent::PointerDown, 110.0, 300.0) });
    down_move.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), outlet_node, TimestampUs(40_000), InteractionEvent::PointerMove, 280.0, 302.0) });
    surface.dispatch_events(down_move.as_validated());
    let _ = surface.reconcile(FrameId(3));

    let dragging_texts = live_texts(surface.store());
    assert!(
        dragging_texts.contains(&"GESTURE:true|0.425".to_owned()),
        "gesture state should report active=true, progress=0.425, got {dragging_texts:?}"
    );
    assert!(
        dragging_texts.contains(&"SCREEN:Home".to_owned())
            && dragging_texts.contains(&"SCREEN:Detail:99".to_owned()),
        "both previous underlay and active route must be mounted during drag, got {dragging_texts:?}"
    );

    // Release -> commits pop, unmounts underlay, clears active state.
    let mut up = EventBatchBuf::new();
    up.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), outlet_node, TimestampUs(80_000), InteractionEvent::PointerUp, 280.0, 302.0) });
    surface.dispatch_events(up.as_validated());
    let _ = surface.reconcile(FrameId(4));

    // The outgoing page completes its travel from the finger before disposal.
    for frame in 5..80 {
        surface.tick(frame * 16);
        surface.reconcile(FrameId(frame));
    }
    let final_texts = live_texts(surface.store());
    assert!(
        final_texts.contains(&"GESTURE:false|0.000".to_owned()),
        "gesture should reset to idle after commit, got {final_texts:?}"
    );
    assert!(
        final_texts.contains(&"SCREEN:Home".to_owned())
            && !final_texts.contains(&"SCREEN:Detail:99".to_owned()),
        "pop must return to Home and unmount Detail, got {final_texts:?}"
    );
}

#[test]
fn drawer_owns_the_host_back_fact_only_for_a_transient_open_panel() {
    for permanent in [false, true] {
        let handle = Rc::new(Cell::new(NodeId::NULL));
        let out = handle.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            DrawerNavigator::new(Text("Panel"), nativeview_view::LazyChildren::new(move || {
                let drawer = try_use_drawer().expect("drawer content");
                Node::new().with(table_fn(move |_, node| out.set(node)))
                    .on_press(move |_| { drawer.open(); })
            })).drawer_type(if permanent { DrawerType::Permanent } else { DrawerType::Front })
                .reduced_motion(true)
        });
        let mut rt = RuntimeBuilder::new()
            .viewport(Viewport { width: 390., height: 844., scale_factor: 1. })
            .app(Box::new(ReactiveRuntimeApp::new(surface))).build();
        rt.tick(0.).unwrap();
        assert_eq!(read_back_handler(&rt), 0);
        let mut press = EventBatchBuf::new();
        press.push_press(SurfaceId::ROOT, handle.get(), TimestampUs(5), 1., 1.);
        rt.dispatch_events(press.as_validated()).unwrap();
        rt.tick(0.).unwrap();
        assert_eq!(read_back_handler(&rt), u32::from(!permanent));
        if !permanent {
            let mut back = EventBatchBuf::new();
            back.push_key_down(nativeview_abi::KeyEventInput::new(
                SurfaceId::ROOT, AbiNodeId::ROOT, TimestampUs(10), CLOSE_KEY_GO_BACK,
            ));
            rt.dispatch_events(back.as_validated()).unwrap();
            rt.tick(0.).unwrap();
            assert_eq!(read_back_handler(&rt), 0);
        }
    }
}

#[test]
fn a_small_reversal_discards_the_incoming_flick_velocity() {
    for rtl in [false, true] {
        let x = |dx: f32| if rtl { 396. - dx } else { 4. + dx };
        for speed in [2000., 3000., 4000.] {
            for reverse in [1., 4., 8.] {
                let mut g = InteractiveBackGesture::new(EdgeSwipeConfig::new().rtl(rtl));
                let at = speed * 0.02;
                g.pointer_down(1, x(0.), 50., 400., 0, true);
                g.pointer_move(1, x(at), 50., 20_000);
                g.pointer_move(1, x(at - reverse), 50., 28_000);
                assert_eq!(
                    g.pointer_up(1, x(at - reverse), 50., 32_000),
                    EdgeSwipeOutcome::Cancelled,
                    "rtl={rtl} speed={speed} reverse={reverse}"
                );
            }
        }
    }
}
