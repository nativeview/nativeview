//! Deliverables 1 & 2 TDD tests: direction-aware transitions, per-route `RouteTransition` presets,
//! mid-flight reversal & edge-swipe velocity handoff, reduced motion, complete stack actions
//! (`pop_to`, `pop_n`, `replace_stack`/`reset`), per-instance `get_id`, versioned bounded
//! `NavigationPath` codec & cold-restart persistence, and offscreen `preload`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEventInput, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_physics::SpringSpec;
use nativeview_reactive::{on_cleanup, Signal};
use nativeview_router::prelude::*;
use nativeview_router::{
    decode_navigation_path_with_limits, decode_path_hex, encode_navigation_path_with_limits,
    encode_path_hex, PathLimits,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Interaction, Transform, Visual};
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, ReactiveSurface, Text};

const SID: SurfaceId = SurfaceId::new(81, 0);

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParityRoute {
    Home,
    List,
    User(u64),
    Editor { doc: String },
    SlideSheet,
    FadePage,
    FlipCard,
    InstantPage,
    SpringPage,
    Modal(u64),
}

impl Routable for ParityRoute {
    fn parse_path(path: &str, query: &QueryParams) -> Option<Self> {
        match path {
            "/" => Some(Self::Home),
            "/list" => Some(Self::List),
            "/editor" => Some(Self::Editor {
                doc: query.get("doc").unwrap_or("default").to_owned(),
            }),
            "/sheet" => Some(Self::SlideSheet),
            "/fade" => Some(Self::FadePage),
            "/flip" => Some(Self::FlipCard),
            "/instant" => Some(Self::InstantPage),
            "/spring" => Some(Self::SpringPage),
            _ => {
                if let Some(id) = path.strip_prefix("/user/") {
                    Some(Self::User(id.parse().ok()?))
                } else if let Some(id) = path.strip_prefix("/modal/") {
                    Some(Self::Modal(id.parse().ok()?))
                } else {
                    None
                }
            }
        }
    }

    fn to_path(&self) -> String {
        match self {
            Self::Home => "/".into(),
            Self::List => "/list".into(),
            Self::User(id) => format!("/user/{id}"),
            Self::Editor { doc } => format!("/editor?doc={doc}"),
            Self::SlideSheet => "/sheet".into(),
            Self::FadePage => "/fade".into(),
            Self::FlipCard => "/flip".into(),
            Self::InstantPage => "/instant".into(),
            Self::SpringPage => "/spring".into(),
            Self::Modal(id) => format!("/modal/{id}"),
        }
    }

    fn document_title(&self) -> Option<std::borrow::Cow<'static, str>> {
        match self {
            Self::Home => Some(std::borrow::Cow::Borrowed("Home")),
            Self::List => Some(std::borrow::Cow::Borrowed("List")),
            _ => None,
        }
    }

    fn transition(&self) -> RouteTransition {
        match self {
            Self::SlideSheet => RouteTransition::SlideFromBottom,
            Self::FadePage => RouteTransition::Fade,
            Self::FlipCard => RouteTransition::Flip,
            Self::InstantPage => RouteTransition::None,
            Self::SpringPage => RouteTransition::Spring(SpringSpec::stiff()),
            _ => RouteTransition::Default,
        }
    }
}

fn wrapper_transform(surface: &ReactiveSurface, test_id: &str) -> Option<(f32, f32, f32)> {
    let store = surface.store();
    let node = store.find_by_test_id(test_id)?;
    let wrapper = store.parent(node)?;
    let tf = store.try_row::<Transform>(wrapper)?;
    Some((tf.translate_x(), tf.translate_y(), tf.rotate_y()))
}

fn wrapper_opacity(surface: &ReactiveSurface, test_id: &str) -> f32 {
    let store = surface.store();
    let Some(node) = store.find_by_test_id(test_id) else {
        return 0.0;
    };
    let Some(wrapper) = store.parent(node) else {
        return 1.0;
    };
    store.try_row::<Visual>(wrapper).map_or(1.0, |v| v.opacity())
}

fn first_pointer_down_node(store: &NodeStore) -> Option<nativeview_store::NodeId> {
    (1..store.node_rows().len()).find_map(|idx| {
        let row = &store.node_rows()[idx];
        if !row.is_live() {
            return None;
        }
        let id = nativeview_store::NodeId::new(idx as u32, row.generation);
        store
            .try_row::<Interaction>(id)
            .filter(|i| i.listeners().contains(InteractionEvent::PointerDown))
            .map(|_| id)
    })
}

fn layout_outlet(surface: &mut ReactiveSurface, w: f32, h: f32) {
    let pane = first_pointer_down_node(surface.store())
        .or_else(|| {
            let node = surface.store().find_by_test_id("screen:/")?;
            let wrapper = surface.store().parent(node)?;
            surface.store().parent(wrapper)
        })
        .expect("outlet container node");
    let mut batch = EventBatchBuf::new();
    batch.push_layout(LayoutEventInput {
        surface: SID,
        node: pane,
        timestamp: TimestampUs(1),
        x: 0.0,
        y: 0.0,
        width: w,
        height: h,
    });
    surface.dispatch_events(batch.as_validated());
}

#[test]
fn nav_direction_and_all_route_transition_presets_rtl_midflight_and_reduced_motion() {
    // 1. Authoritative NavDirection across stack operations.
    let mut router = RouterState::new(ParityRoute::Home);
    assert_eq!(router.snapshot().direction, NavDirection::Replace);
    assert_eq!(router.push(ParityRoute::List).unwrap().direction, NavDirection::Forward);
    assert_eq!(router.push(ParityRoute::User(1)).unwrap().direction, NavDirection::Forward);
    assert_eq!(router.replace(ParityRoute::User(2)).unwrap().direction, NavDirection::Replace);
    assert_eq!(router.pop().unwrap().direction, NavDirection::Backward);
    assert_eq!(router.go(0).unwrap().direction, NavDirection::Replace);
    assert_eq!(router.push(ParityRoute::FadePage).unwrap().direction, NavDirection::Forward);
    assert_eq!(router.go(-1).unwrap().direction, NavDirection::Backward);
    assert_eq!(router.go(1).unwrap().direction, NavDirection::Forward);
    assert_eq!(router.open_modal(ParityRoute::Modal(1)).unwrap().direction, NavDirection::Forward);
    assert_eq!(router.dismiss_modal().unwrap().direction, NavDirection::Backward);
    assert_eq!(router.pop_to_root().unwrap().direction, NavDirection::Backward);

    // 2. Per-route presets in live Outlet (LTR + RTL + Fade + SlideFromBottom + Flip + None +
    //    Spring + Replace cross-fade + mid-flight reversal + edge-swipe grab + reduced motion).
    for rtl in [false, true] {
        let dir = if rtl { -1.0 } else { 1.0 };
        let nav_slot = Rc::new(Cell::new(None));
        let gest_slot = Rc::new(Cell::new(None));
        let nc = Rc::clone(&nav_slot);
        let gc = Rc::clone(&gest_slot);

        let mut surface = ReactiveSurface::new(SID, move || {
            let nc = Rc::clone(&nc);
            let gc = Rc::clone(&gc);
            RouterProvider::new(ParityRoute::Home, move |route| {
                nc.set(Some(use_router::<ParityRoute>()));
                gc.set(Some(use_back_gesture_state()));
                Node::new()
                    .test_id(format!("screen:{}", route.to_path()))
                    .child(Text(route.to_path()))
            })
            .retention(RetentionPolicy::KeepStack { max_alive: 6 })
            .with_edge_swipe_back(EdgeSwipeConfig::new().rtl(rtl))
        });
        surface.reconcile(FrameId(1));
        layout_outlet(&mut surface, 400.0, 800.0);
        let nav = nav_slot.get().unwrap();
        let gesture = gest_slot.get().unwrap();

        // Forward SlideHorizontal (Default): starts at +400 (LTR) / -400 (RTL).
        surface.run_in_runtime(|| nav.push(ParityRoute::List).unwrap());
        surface.reconcile(FrameId(2));
        assert_eq!(surface.run_in_runtime(|| nav.last_direction()), NavDirection::Forward);
        let (tx, _, _) = wrapper_transform(&surface, "screen:/list").unwrap_or((0.0, 0.0, 0.0));
        assert!((tx - dir * 400.0).abs() < 0.01, "expected {}, got {tx}", dir * 400.0);

        // Mid-flight after a few ticks: grab with edge-swipe -> no snap-to-zero!
        surface.tick(32);
        surface.reconcile(FrameId(3));
        surface.tick(48);
        surface.reconcile(FrameId(4));
        let (mid_x, _, _) = wrapper_transform(&surface, "screen:/list").unwrap_or((0.0, 0.0, 0.0));
        assert!(mid_x.abs() > 10.0 && mid_x.abs() < 395.0, "expected mid-flight x, got {mid_x}");

        // Mid-flight reversal: rapid Pop reverses without snapping!
        surface.run_in_runtime(|| nav.pop().unwrap());
        surface.reconcile(FrameId(5));
        assert_eq!(surface.run_in_runtime(|| nav.last_direction()), NavDirection::Backward);
        let (rev_x, _, _) = wrapper_transform(&surface, "screen:/list").unwrap_or((0.0, 0.0, 0.0));
        assert!(
            (rev_x - mid_x).abs() < 25.0,
            "mid-flight reversal must preserve live position: mid={mid_x}, rev={rev_x}"
        );
        for f in 6..70 {
            surface.tick(48 + f * 16);
            surface.reconcile(FrameId(f));
        }

        // SlideFromBottom preset translates vertically on Y axis.
        surface.run_in_runtime(|| nav.push(ParityRoute::SlideSheet).unwrap());
        surface.reconcile(FrameId(71));
        let (sx, sy, _) = wrapper_transform(&surface, "screen:/sheet").unwrap_or((0.0, 0.0, 0.0));
        assert_eq!(sx, 0.0);
        assert!((sy - 800.0).abs() < 0.01, "SlideFromBottom starts at +H, got {sy}");
        for f in 72..140 {
            surface.tick(1200 + f * 16);
            surface.reconcile(FrameId(f));
        }

        // Fade preset: zero transform, opacity cross-fade!
        surface.run_in_runtime(|| nav.push(ParityRoute::FadePage).unwrap());
        surface.reconcile(FrameId(141));
        assert!(wrapper_transform(&surface, "screen:/fade").is_none());
        assert!(wrapper_opacity(&surface, "screen:/fade") < 0.1);
        surface.tick(3500);
        surface.reconcile(FrameId(142));
        for f in 143..190 {
            surface.tick(3500 + f * 16);
            surface.reconcile(FrameId(f));
        }
        assert!((wrapper_opacity(&surface, "screen:/fade") - 1.0).abs() < 0.01);

        // Flip preset: 3D rotate_y mirrored in RTL.
        surface.run_in_runtime(|| nav.push(ParityRoute::FlipCard).unwrap());
        surface.reconcile(FrameId(191));
        let (_, _, ry) = wrapper_transform(&surface, "screen:/flip").unwrap_or((0.0, 0.0, 0.0));
        assert!((ry - dir * 180.0).abs() < 0.5, "expected flip rotate_y={}, got {ry}", dir * 180.0);
        for f in 192..260 {
            surface.tick(7000 + f * 16);
            surface.reconcile(FrameId(f));
        }

        // None preset: instant cut with zero transform.
        surface.run_in_runtime(|| nav.push(ParityRoute::InstantPage).unwrap());
        surface.reconcile(FrameId(261));
        assert!(wrapper_transform(&surface, "screen:/instant").is_none());

        // Custom Spring preset.
        surface.run_in_runtime(|| nav.push(ParityRoute::SpringPage).unwrap());
        surface.reconcile(FrameId(262));
        let (spx, _, _) = wrapper_transform(&surface, "screen:/spring").unwrap_or((0.0, 0.0, 0.0));
        assert!((spx - dir * 400.0).abs() < 0.01);
        for f in 263..330 {
            surface.tick(12000 + f * 16);
            surface.reconcile(FrameId(f));
        }

        // Replace cross-fade: zero horizontal jump, opacity starts low and settles to 1.0.
        surface.run_in_runtime(|| nav.replace(ParityRoute::User(99)).unwrap());
        surface.reconcile(FrameId(331));
        assert_eq!(surface.run_in_runtime(|| nav.last_direction()), NavDirection::Replace);
        assert!(wrapper_transform(&surface, "screen:/user/99").is_none());
        assert!(wrapper_opacity(&surface, "screen:/user/99") < 0.1);
        for f in 332..380 {
            surface.tick(18000 + f * 16);
            surface.reconcile(FrameId(f));
        }

        // Reduced motion collapses spatial/flip presets to instant zero displacement.
        surface.run_in_runtime(|| {
            gesture.set_config(EdgeSwipeConfig::new().rtl(rtl).reduced_motion(true));
            nav.push(ParityRoute::FlipCard).unwrap();
        });
        surface.reconcile(FrameId(381));
        assert!(wrapper_transform(&surface, "screen:/flip").is_none());
    }
}

#[test]
fn midflight_edge_swipe_grab_preserves_progress_without_jumping() {
    let nav_slot = Rc::new(Cell::new(None));
    let nc = Rc::clone(&nav_slot);
    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        RouterProvider::new(ParityRoute::Home, move |route| {
            nc.set(Some(use_router::<ParityRoute>()));
            Node::new().test_id(format!("screen:{}", route.to_path()))
        })
        .with_edge_swipe_back(EdgeSwipeConfig::new())
    });
    surface.reconcile(FrameId(1));
    layout_outlet(&mut surface, 400.0, 800.0);
    let pane = first_pointer_down_node(surface.store()).unwrap();
    let nav = nav_slot.get().unwrap();

    surface.run_in_runtime(|| nav.push(ParityRoute::List).unwrap());
    surface.reconcile(FrameId(2));
    surface.tick(32);
    surface.reconcile(FrameId(3));
    surface.tick(64);
    surface.reconcile(FrameId(4));
    let (mid_x, _, _) = wrapper_transform(&surface, "screen:/list").unwrap();
    assert!(mid_x > 20.0 && mid_x < 395.0, "expected mid-flight x in (20, 395), got {mid_x}");

    // Grab mid-flight and drag 40px rightward: position must continue monotonically past mid_x,
    // never snapping back to 0!
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(PointerEventInput {
        pointer_id: 7,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(SID, pane, TimestampUs(80_000), InteractionEvent::PointerDown, 120.0, 200.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 7,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(SID, pane, TimestampUs(96_000), InteractionEvent::PointerMove, 160.0, 200.0)
    });
    surface.dispatch_events(drag.as_validated());
    surface.reconcile(FrameId(5));
    let (grabbed_x, _, _) = wrapper_transform(&surface, "screen:/list").unwrap();
    assert!(
        grabbed_x >= mid_x + 30.0,
        "mid-flight edge grab must add to live progress instead of snapping to 0: mid={mid_x}, grabbed={grabbed_x}"
    );
}

#[test]
fn complete_stack_actions_pop_to_pop_n_replace_stack_and_leave_guards() {
    // Pure state machine checks.
    let mut r = RouterState::new(ParityRoute::Home);
    r.push(ParityRoute::List).unwrap();
    r.push(ParityRoute::User(1)).unwrap();
    r.push(ParityRoute::User(2)).unwrap();
    assert_eq!(r.depth(), 4);

    // pop_to absent route returns RouteNotFound without mutating stack.
    assert_eq!(r.pop_to(|rt| *rt == ParityRoute::FadePage), Err(NavigationError::RouteNotFound));
    assert_eq!(r.depth(), 4);

    // pop_to existing target pops down cleanly.
    let tr = r.pop_to(|rt| *rt == ParityRoute::List).unwrap();
    assert_eq!(tr.direction, NavDirection::Backward);
    assert_eq!(r.current_route(), &ParityRoute::List);
    assert_eq!(r.depth(), 2);

    // pop_to already-active route is a clean no-op.
    assert_eq!(r.pop_to_route(&ParityRoute::List).unwrap().route, ParityRoute::List);

    // pop_n clamped to root never empties stack below root.
    r.push(ParityRoute::User(10)).unwrap();
    r.push(ParityRoute::User(20)).unwrap();
    let tr = r.pop_n(99).unwrap();
    assert_eq!(tr.direction, NavDirection::Backward);
    assert_eq!(r.current_route(), &ParityRoute::Home);
    assert_eq!(r.depth(), 1);
    assert_eq!(r.pop_n(5).unwrap().route, ParityRoute::Home);
    assert_eq!(r.depth(), 1);

    // replace_stack / reset atomic & rejects empty.
    assert_eq!(r.replace_stack(vec![]), Err(NavigationError::EmptyStack));
    let tr = r
        .replace_stack(vec![ParityRoute::List, ParityRoute::User(7), ParityRoute::User(8)])
        .unwrap();
    assert_eq!(tr.direction, NavDirection::Replace);
    assert_eq!(r.depth(), 3);
    assert_eq!(r.current_route(), &ParityRoute::User(8));
    assert_eq!(r.previous_route(), Some(&ParityRoute::User(7)));

    // Reactive Navigator: pop_to, pop_n, replace_stack MUST respect use_leave_guard!
    let nav_slot = Rc::new(Cell::new(None));
    let dirty_slot = Rc::new(Cell::new(None));
    let held_attempt: Rc<RefCell<Option<LeaveAttempt>>> = Rc::new(RefCell::new(None));
    let nc = Rc::clone(&nav_slot);
    let dc = Rc::clone(&dirty_slot);
    let hc = Rc::clone(&held_attempt);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let dc = Rc::clone(&dc);
        let hc = Rc::clone(&hc);
        RouterProvider::new(ParityRoute::Home, move |route| {
            nc.set(Some(use_router::<ParityRoute>()));
            if *route == ParityRoute::User(2) {
                let dirty = Signal::new(true);
                dc.set(Some(dirty));
                let hc2 = Rc::clone(&hc);
                use_leave_guard(
                    move || dirty.get(),
                    move |attempt| {
                        *hc2.borrow_mut() = Some(attempt);
                    },
                );
            }
            Text(route.to_path())
        })
    });
    surface.reconcile(FrameId(1));
    let nav = nav_slot.get().unwrap();
    surface.run_in_runtime(|| {
        nav.push(ParityRoute::List).unwrap();
        nav.push(ParityRoute::User(1)).unwrap();
        nav.push(ParityRoute::User(2)).unwrap();
    });
    surface.reconcile(FrameId(2));

    surface.run_in_runtime(|| {
        // Held by leave guard on User(2).
        assert_eq!(nav.pop_to_route(&ParityRoute::List), Err(NavigationError::Held));
        assert_eq!(nav.current_route(), ParityRoute::User(2));
        // Proceeding completes the exact pop_to!
        assert!(held_attempt.borrow_mut().take().unwrap().proceed());
        assert_eq!(nav.current_route(), ParityRoute::List);

        // Re-push User(2) and test pop_n + replace_stack leave-guard protection.
        nav.push(ParityRoute::User(2)).unwrap();
    });
    surface.reconcile(FrameId(3));

    surface.run_in_runtime(|| {
        assert_eq!(nav.pop_n(2), Err(NavigationError::Held));
        assert!(held_attempt.borrow_mut().take().unwrap().proceed());
        assert_eq!(nav.current_route(), ParityRoute::Home);

        nav.push(ParityRoute::User(2)).unwrap();
    });
    surface.reconcile(FrameId(4));

    surface.run_in_runtime(|| {
        assert_eq!(nav.reset(vec![ParityRoute::FadePage]), Err(NavigationError::Held));
        assert!(held_attempt.borrow_mut().take().unwrap().proceed());
        assert_eq!(nav.current_route(), ParityRoute::FadePage);
        assert_eq!(nav.depth(), 1);
    });
}

#[test]
fn per_instance_get_id_isolates_stack_entries_and_retention_state() {
    type CounterList = Rc<RefCell<Vec<(String, Signal<i32>)>>>;
    let nav_slot = Rc::new(Cell::new(None));
    let counters: CounterList = Rc::new(RefCell::new(Vec::new()));
    let nc = Rc::clone(&nav_slot);
    let cc = Rc::clone(&counters);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let cc = Rc::clone(&cc);
        RouterProvider::new(ParityRoute::Home, move |route| {
            nc.set(Some(use_router::<ParityRoute>()));
            let inst_id = use_route_instance_id::<ParityRoute>();
            let count = Signal::new(0i32);
            let label = format!("{}#{}", route.to_path(), inst_id.get().unwrap_or_default());
            cc.borrow_mut().push((label.clone(), count));
            Node::new().child(Text(move || format!("{label}:{}", count.get())))
        })
        .with_get_id(|r| match r {
            ParityRoute::Editor { doc } => Some(format!("doc:{doc}")),
            ParityRoute::User(id) => Some(format!("user:{id}")),
            _ => None,
        })
        .retention(RetentionPolicy::KeepStack { max_alive: 6 })
    });
    surface.reconcile(FrameId(1));
    let nav = nav_slot.get().unwrap();

    // Pushing /editor?doc=a then /editor?doc=b shares path "/editor" yet creates 2 distinct
    // stack entries and isolated retention state!
    surface.run_in_runtime(|| {
        nav.push(ParityRoute::Editor { doc: "a".into() }).unwrap();
    });
    surface.reconcile(FrameId(2));
    surface.run_in_runtime(|| {
        counters.borrow().last().unwrap().1.set(111);
        nav.push(ParityRoute::Editor { doc: "b".into() }).unwrap();
    });
    surface.reconcile(FrameId(3));
    assert_eq!(surface.run_in_runtime(|| nav.depth()), 3);
    surface.run_in_runtime(|| {
        counters.borrow().last().unwrap().1.set(222);
        // Pushing the exact same route with a DIFFERENT explicit push_with_id creates a 3rd distinct slot!
        nav.push_with_id(ParityRoute::Editor { doc: "b".into() }, "draft-copy")
            .unwrap();
    });
    surface.reconcile(FrameId(4));
    assert_eq!(surface.run_in_runtime(|| nav.depth()), 4);
    assert_eq!(
        surface.run_in_runtime(|| nav.current_entry().route_instance_id().map(str::to_owned)),
        Some("draft-copy".into())
    );

    // Popping back restores doc:b (222) and then doc:a (111) without any state collision!
    surface.run_in_runtime(|| {
        nav.pop().unwrap();
    });
    surface.reconcile(FrameId(5));
    let doc_b_val = surface.run_in_runtime(|| {
        counters
            .borrow()
            .iter()
            .find(|(k, _)| k == "/editor?doc=b#doc:b")
            .unwrap()
            .1
            .get()
    });
    assert_eq!(doc_b_val, 222);

    surface.run_in_runtime(|| {
        nav.pop().unwrap();
    });
    surface.reconcile(FrameId(6));
    let doc_a_val = surface.run_in_runtime(|| {
        counters
            .borrow()
            .iter()
            .find(|(k, _)| k == "/editor?doc=a#doc:a")
            .unwrap()
            .1
            .get()
    });
    assert_eq!(doc_a_val, 111);
}

#[test]
fn navigation_path_codec_cold_restart_persistence_and_adversarial_corruption_zero_panic() {
    // 1. Round-trip with stack, cursor, modals, instance IDs, and tab ID.
    let path = NavigationPath::new(
        vec![
            NavigationPathEntry::new(ParityRoute::Home),
            NavigationPathEntry::with_id(ParityRoute::User(1), "u1"),
            NavigationPathEntry::with_id(ParityRoute::User(2), "u2"),
        ],
        1,
    )
    .with_schema_version(7)
    .with_modals(vec![NavigationPathEntry::new(ParityRoute::Modal(42))])
    .with_active_tab_id("profile");

    let bytes = encode_navigation_path(&path).unwrap();
    let decoded = decode_navigation_path::<ParityRoute>(&bytes, 7).unwrap();
    assert_eq!(decoded, path);

    // Hex round-trip & malformed hex rejection.
    let hex = encode_path_hex(&bytes);
    assert_eq!(decode_path_hex(&hex, 4096), Some(bytes.clone()));
    assert_eq!(decode_path_hex("abc", 4096), None);
    assert_eq!(decode_path_hex("zzzz", 4096), None);
    assert_eq!(decode_path_hex(&hex, 4), None);

    // 2. Schema version mismatch rejected cleanly.
    assert!(matches!(
        decode_navigation_path::<ParityRoute>(&bytes, 8),
        Err(PathDecodeError::SchemaVersionMismatch { expected: 8, found: 7 })
    ));

    // 3. Bit-flip / checksum mismatch rejected cleanly.
    let mut flipped = bytes.clone();
    flipped[10] ^= 0x01;
    assert_eq!(
        decode_navigation_path::<ParityRoute>(&flipped, 7),
        Err(PathDecodeError::ChecksumMismatch)
    );

    // 4. Truncated & adversarial inputs never panic.
    for len in 0..bytes.len() {
        let _ = decode_navigation_path::<ParityRoute>(&bytes[..len], 7);
    }
    let mut with_trailing = bytes.clone();
    with_trailing.push(0xAA);
    assert!(decode_navigation_path::<ParityRoute>(&with_trailing, 7).is_err());

    // Depth & byte caps enforced on both encode and decode.
    let tiny_limits = PathLimits {
        max_depth: 2,
        ..PathLimits::default()
    };
    assert!(matches!(
        encode_navigation_path_with_limits(&path, tiny_limits),
        Err(PathEncodeError::DepthLimitExceeded { len: 3, max: 2 })
    ));
    assert!(matches!(
        decode_navigation_path_with_limits::<ParityRoute>(&bytes, 7, tiny_limits),
        Err(PathDecodeError::InvalidDepth { count: 3, max: 2 })
    ));
    let tiny_bytes = PathLimits {
        max_bytes: 16,
        ..PathLimits::default()
    };
    assert!(matches!(
        decode_navigation_path_with_limits::<ParityRoute>(&bytes, 7, tiny_bytes),
        Err(PathDecodeError::PayloadTooLarge { .. })
    ));

    // 5. Cold-restart restoration via MemoryPathStorage + RouterProvider::with_path_storage.
    let storage = MemoryPathStorage::new();
    {
        let nav_slot = Rc::new(Cell::new(None));
        let nc = Rc::clone(&nav_slot);
        let st = storage.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            let nc = Rc::clone(&nc);
            RouterProvider::new(ParityRoute::Home, move |r| {
                nc.set(Some(use_router::<ParityRoute>()));
                Text(r.to_path())
            })
            .with_path_storage("app.nav", 3, st.clone())
        });
        surface.reconcile(FrameId(1));
        let nav = nav_slot.get().unwrap();
        surface.run_in_runtime(|| {
            nav.push(ParityRoute::List).unwrap();
            nav.push_with_id(ParityRoute::User(55), "u55").unwrap();
            nav.open_modal(ParityRoute::Modal(9)).unwrap();
        });
        surface.reconcile(FrameId(2));
    }

    // Cold restart with matching schema version restores full stack, instance ID, and modal!
    {
        let nav_slot = Rc::new(Cell::new(None));
        let nc = Rc::clone(&nav_slot);
        let st = storage.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            let nc = Rc::clone(&nc);
            RouterProvider::new(ParityRoute::Home, move |r| {
                nc.set(Some(use_router::<ParityRoute>()));
                Text(r.to_path())
            })
            .with_path_storage("app.nav", 3, st.clone())
        });
        surface.reconcile(FrameId(1));
        let nav = nav_slot.get().unwrap();
        assert_eq!(surface.run_in_runtime(|| nav.depth()), 3);
        assert_eq!(surface.run_in_runtime(|| nav.current_route()), ParityRoute::User(55));
        assert_eq!(
            surface.run_in_runtime(|| nav.current_entry().route_instance_id().map(str::to_owned)),
            Some("u55".into())
        );
        assert_eq!(surface.run_in_runtime(|| nav.active_modal()), Some(ParityRoute::Modal(9)));
    }

    // Corrupt storage or schema mismatch gracefully falls back to initial route without panicking!
    storage.save("app.nav", b"corrupt-garbage-payload-12345678901234567890");
    {
        let nav_slot = Rc::new(Cell::new(None));
        let nc = Rc::clone(&nav_slot);
        let st = storage.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            let nc = Rc::clone(&nc);
            RouterProvider::new(ParityRoute::Home, move |r| {
                nc.set(Some(use_router::<ParityRoute>()));
                Text(r.to_path())
            })
            .with_path_storage("app.nav", 3, st.clone())
        });
        surface.reconcile(FrameId(1));
        let nav = nav_slot.get().unwrap();
        assert_eq!(surface.run_in_runtime(|| nav.current_route()), ParityRoute::Home);
        assert_eq!(surface.run_in_runtime(|| nav.depth()), 1);
    }
}

#[test]
fn offscreen_preload_warms_promotes_without_remount_and_respects_retention_budget() {
    let nav_slot = Rc::new(Cell::new(None));
    let chrome_slot: Rc<RefCell<Option<nativeview_reactive::Memo<ResolvedScreenChrome>>>> =
        Rc::new(RefCell::new(None));
    let mounts: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let disposes = Rc::new(Cell::new(0u32));
    let focus_runs = Rc::new(Cell::new(0u32));
    let dirty_42 = Rc::new(Cell::new(false));
    let leave_asked = Rc::new(Cell::new(0u32));
    let nc = Rc::clone(&nav_slot);
    let cc = Rc::clone(&chrome_slot);
    let mc = Rc::clone(&mounts);
    let dc = Rc::clone(&disposes);
    let fc = Rc::clone(&focus_runs);
    let d42 = Rc::clone(&dirty_42);
    let la = Rc::clone(&leave_asked);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let cc = Rc::clone(&cc);
        let mc = Rc::clone(&mc);
        let dc = Rc::clone(&dc);
        let fc = Rc::clone(&fc);
        let d42 = Rc::clone(&d42);
        let la = Rc::clone(&la);
        RouterProvider::new(ParityRoute::Home, move |route| {
            nc.set(Some(use_router::<ParityRoute>()));
            if cc.borrow().is_none() {
                *cc.borrow_mut() = Some(use_active_screen_chrome::<ParityRoute>());
            }
            mc.borrow_mut().push(route.to_path());
            if *route == ParityRoute::User(42) {
                use_screen_chrome_static(ScreenChrome::new().title("Preloaded #42"));
                let f = Rc::clone(&fc);
                use_focus_effect(move || {
                    f.set(f.get() + 1);
                    || {}
                });
                let d_when = Rc::clone(&d42);
                let l_ask = Rc::clone(&la);
                use_leave_guard(
                    move || d_when.get(),
                    move |attempt| {
                        l_ask.set(l_ask.get() + 1);
                        drop(attempt);
                    },
                );
            }
            let d = Rc::clone(&dc);
            on_cleanup(move || d.set(d.get() + 1));
            Text(route.to_path())
        })
        // max_alive = 3 -> at most 2 hidden slots retained.
        .retention(RetentionPolicy::KeepStack { max_alive: 3 })
    });
    surface.reconcile(FrameId(1));
    let nav = nav_slot.get().unwrap();
    let chrome = (*chrome_slot.borrow()).unwrap();
    assert_eq!(mounts.borrow().as_slice(), &["/"]);

    // 1. Preload /user/42 offscreen: mounts offscreen, focus effect MUST NOT run yet, and
    //    offscreen ScreenChrome MUST NOT leak into the active header!
    surface.run_in_runtime(|| nav.preload(ParityRoute::User(42)));
    surface.reconcile(FrameId(2));
    assert_eq!(mounts.borrow().as_slice(), &["/", "/user/42"]);
    assert!(surface.run_in_runtime(|| nav.is_preloaded(&ParityRoute::User(42))));
    assert_eq!(focus_runs.get(), 0, "preloaded offscreen screen must not run focus effects yet");
    assert_eq!(
        surface.run_in_runtime(|| chrome.get().title),
        "Home",
        "preloaded offscreen chrome must not leak into active header"
    );

    // 2. Push /user/42: promotes warm slot instantaneously with ZERO remounts, fires focus effect,
    //    activates its ScreenChrome, and binds its leave guard to the promoted ViewId!
    surface.run_in_runtime(|| nav.push(ParityRoute::User(42)).unwrap());
    surface.reconcile(FrameId(3));
    assert_eq!(mounts.borrow().as_slice(), &["/", "/user/42"]);
    assert_eq!(focus_runs.get(), 1, "promoting preloaded screen must fire focus effect");
    assert_eq!(
        surface.run_in_runtime(|| chrome.get().title),
        "Preloaded #42",
        "promoted preloaded screen chrome must bind to live ViewId"
    );
    dirty_42.set(true);
    assert_eq!(
        surface.run_in_runtime(|| nav.pop()),
        Err(NavigationError::Held),
        "promoted preloaded screen leave guard must match rebound ViewId"
    );
    assert_eq!(leave_asked.get(), 1);
    dirty_42.set(false);

    // 3. Budget enforcement: preloading 4 routes under max_hidden=2 evicts oldest cleanly.
    surface.run_in_runtime(|| {
        nav.preload(ParityRoute::User(1));
        nav.preload(ParityRoute::User(2));
        nav.preload(ParityRoute::User(3));
        nav.preload(ParityRoute::User(4));
    });
    surface.reconcile(FrameId(4));
    assert!(
        surface.run_in_runtime(|| nav.preload_count()) <= 2,
        "preload must honor RetentionPolicy max_hidden budget"
    );
    assert!(disposes.get() >= 2, "excess preloaded slots must be evicted");
}
