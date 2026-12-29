//! Pass 1 adversarial review regression tests covering all 5 P0, 10 P1, and 6 P2 findings.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEventInput, PointerEventInput,
    SurfaceId, TableEventInput, TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
    NV_TABLE_INTERACTION,
};
use nativeview_physics::SpringSpec;
use nativeview_reactive::{current_scope_id, FlatStr, Signal};
use nativeview_router::prelude::*;
use nativeview_router::{
    decode_navigation_path_with_limits, encode_navigation_path, DeepLinkHydrationError,
    DeepLinkHydrationLimits, DeepLinkPlan, DeepLinkSegment, PathDecodeError, PathLimits,
    TabHistoryMode,
};
use nativeview_store::{Length, NodeStore};
use nativeview_tables::tables::{Interaction, Layout, Transform};
use nativeview_tables::TestIdExt;
use nativeview_view::{LazyChildren, Node, ReactiveSurface, Show, Text};

use super::SharedMem;

const SID: SurfaceId = SurfaceId::new(89, 0);

#[derive(Debug, Clone, PartialEq, Eq)]
enum RegRoute {
    Home,
    Editor { doc: String },
    Details(u64),
    Bouncy,
    Sheet,
    Modal,
    Guarded,
}

impl Routable for RegRoute {
    fn parse_path(path: &str, query: &QueryParams) -> Option<Self> {
        match path {
            "/" => Some(Self::Home),
            "/editor" => Some(Self::Editor {
                doc: query.get("doc").unwrap_or("main").to_owned(),
            }),
            "/bouncy" => Some(Self::Bouncy),
            "/sheet" => Some(Self::Sheet),
            "/modal" => Some(Self::Modal),
            "/guarded" => Some(Self::Guarded),
            _ => path
                .strip_prefix("/details/")
                .and_then(|s| s.parse().ok())
                .map(Self::Details),
        }
    }

    fn to_path(&self) -> String {
        match self {
            Self::Home => "/".into(),
            Self::Editor { doc } => format!("/editor?doc={doc}"),
            Self::Details(id) => format!("/details/{id}"),
            Self::Bouncy => "/bouncy".into(),
            Self::Sheet => "/sheet".into(),
            Self::Modal => "/modal".into(),
            Self::Guarded => "/guarded".into(),
        }
    }

    fn document_title(&self) -> Option<Cow<'static, str>> {
        match self {
            Self::Home => Some(Cow::Borrowed("Home")),
            Self::Details(_) => Some(Cow::Borrowed("Details")),
            Self::Modal => Some(Cow::Borrowed("Modal")),
            _ => None,
        }
    }

    fn presentation(&self) -> RoutePresentation {
        match self {
            Self::Sheet => RoutePresentation::Sheet,
            _ => RoutePresentation::Push,
        }
    }

    fn transition(&self) -> RouteTransition {
        match self {
            Self::Bouncy => RouteTransition::Spring(SpringSpec::from_damping_ratio(0.35, 0.35)),
            _ => RouteTransition::Default,
        }
    }

    fn route_instance_id(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Home => Some(Cow::Borrowed("route-default-root")),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum RegTab {
    One,
    Two,
}

fn reg_tab_for(r: &RegRoute) -> RegTab {
    match r {
        RegRoute::Details(id) if *id >= 100 => RegTab::Two,
        _ => RegTab::One,
    }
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

fn layout_pane(surface: &mut ReactiveSurface, pane: nativeview_store::NodeId, w: f32, h: f32) {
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

fn wrapper_translate_x(surface: &ReactiveSurface, test_id: &str) -> Option<f32> {
    let store = surface.store();
    let node = store.find_by_test_id(test_id)?;
    let wrapper = store.parent(node)?;
    store.try_row::<Transform>(wrapper).map(|t| t.translate_x())
}

// ---------------------------------------------------------------------------
// P0-1: Retained intermediate screen leave guards on pop_n / pop_to / reset
// ---------------------------------------------------------------------------

#[test]
fn p0_1_retained_intermediate_leave_guard_blocks_pop_n_pop_to_and_replace_stack() {
    let nav_slot = Rc::new(Cell::new(None));
    let held: Rc<RefCell<Option<LeaveAttempt>>> = Rc::new(RefCell::new(None));
    let dirty_sig = Rc::new(Cell::new(None));
    let nc = Rc::clone(&nav_slot);
    let hc = Rc::clone(&held);
    let dc = Rc::clone(&dirty_sig);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let hc = Rc::clone(&hc);
        let dc = Rc::clone(&dc);
        RouterProvider::new(RegRoute::Home, move |route| {
            nc.set(Some(use_router::<RegRoute>()));
            if matches!(route, RegRoute::Editor { .. }) {
                let dirty = Signal::new(false);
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
        .retention(RetentionPolicy::KeepStack { max_alive: 6 })
    });
    surface.reconcile(FrameId(1));
    let nav = nav_slot.get().unwrap();

    // Stack: [Home, Editor(dirty, retained), Details(clean, active)]
    surface.run_in_runtime(|| {
        nav.push(RegRoute::Editor { doc: "a".into() }).unwrap();
    });
    surface.reconcile(FrameId(2));
    surface.run_in_runtime(|| {
        nav.push(RegRoute::Details(1)).unwrap();
    });
    surface.reconcile(FrameId(3));
    surface.run_in_runtime(|| dirty_sig.get().unwrap().set(true));

    // 1. pop_n(2) discards Editor(dirty) + Details -> MUST be held by Editor's leave guard!
    surface.run_in_runtime(|| {
        assert_eq!(nav.pop_n(2), Err(NavigationError::Held));
        assert_eq!(nav.current_route(), RegRoute::Details(1));
        assert!(held.borrow_mut().take().unwrap().proceed());
        assert_eq!(nav.current_route(), RegRoute::Home);
    });
    surface.reconcile(FrameId(4));

    // Rebuild [Home, Editor(dirty), Details] and test pop_to_route(&Home).
    surface.run_in_runtime(|| {
        nav.push(RegRoute::Editor { doc: "b".into() }).unwrap();
    });
    surface.reconcile(FrameId(5));
    surface.run_in_runtime(|| {
        nav.push(RegRoute::Details(2)).unwrap();
    });
    surface.reconcile(FrameId(6));
    surface.run_in_runtime(|| dirty_sig.get().unwrap().set(true));
    surface.run_in_runtime(|| {
        assert_eq!(nav.pop_to_route(&RegRoute::Home), Err(NavigationError::Held));
        assert!(held.borrow_mut().take().unwrap().proceed());
        assert_eq!(nav.current_route(), RegRoute::Home);
    });
    surface.reconcile(FrameId(7));

    // Rebuild [Home, Editor(dirty), Details] and test replace_stack.
    surface.run_in_runtime(|| {
        nav.push(RegRoute::Editor { doc: "c".into() }).unwrap();
    });
    surface.reconcile(FrameId(8));
    surface.run_in_runtime(|| {
        nav.push(RegRoute::Details(3)).unwrap();
    });
    surface.reconcile(FrameId(9));
    surface.run_in_runtime(|| dirty_sig.get().unwrap().set(true));
    surface.run_in_runtime(|| {
        assert_eq!(
            nav.replace_stack(vec![RegRoute::Details(99)]),
            Err(NavigationError::Held)
        );
        assert!(held.borrow_mut().take().unwrap().proceed());
        assert_eq!(nav.current_route(), RegRoute::Details(99));
    });
}

// ---------------------------------------------------------------------------
// P0-2 & P0-3: Disposed NavigationSplitView + LeaveGuards cleanup zero-panic
// ---------------------------------------------------------------------------

#[test]
fn p0_2_and_p0_3_disposed_split_view_and_leave_guard_cleanup_never_panic() {
    let show_slot = Rc::new(Cell::new(None));
    let ctrl_slot = Rc::new(Cell::new(None));
    let bubble_slot: Rc<RefCell<Option<BubbleNavigator>>> = Rc::new(RefCell::new(None));
    let sc = Rc::clone(&show_slot);
    let cc = Rc::clone(&ctrl_slot);
    let bc = Rc::clone(&bubble_slot);

    let mut surface = ReactiveSurface::new(SID, move || {
        let show = Signal::new(true);
        sc.set(Some(show));
        let cc = Rc::clone(&cc);
        let bc = Rc::clone(&bc);
        Show::new(
            move || show.get(),
            move || {
                let cc = Rc::clone(&cc);
                let bc = Rc::clone(&bc);
                NavigationSplitView::three_column(
                    Text("Sidebar"),
                    Text("Content"),
                    RouterProvider::new(RegRoute::Home, move |_| {
                        cc.set(Some(use_split_view()));
                        *bc.borrow_mut() = Some(use_navigation_bubbling());
                        use_leave_guard(|| true, |_| {});
                        Text("Detail")
                    }),
                )
                .inspector(Text("Inspector"))
                .inspector_open(true)
            },
        )
    });
    surface.reconcile(FrameId(1));

    let show = show_slot.get().unwrap();
    let ctrl = ctrl_slot.get().unwrap();
    let bubble = bubble_slot.borrow().clone().unwrap();

    // Dispose the entire NavigationSplitView + RouterProvider + LeaveGuard subtree cleanly.
    surface.run_in_runtime(|| show.set(false));
    surface.reconcile(FrameId(2));

    // P0-2: disposed BubbleNavigator & SplitViewController must return safe defaults, never panic!
    assert!(!surface.run_in_runtime(|| bubble.can_go_back()));
    assert_eq!(surface.run_in_runtime(|| bubble.go_back()), BubbleResult::Unhandled);
    assert!(!surface.run_in_runtime(|| ctrl.pop_compact_column()));
}

// ---------------------------------------------------------------------------
// P0-4: Multi-touch & NaN safety on Sheet/Drawer PresentationDrag
// ---------------------------------------------------------------------------

#[test]
fn p0_4_sheet_presentation_drag_ignores_second_finger_and_non_finite_coords() {
    let nav_slot = Rc::new(Cell::new(None));
    let nc = Rc::clone(&nav_slot);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        RouterProvider::new(RegRoute::Home, move |r| {
            nc.set(Some(use_router::<RegRoute>()));
            Node::new().test_id(format!("s:{}", r.to_path()))
        })
        .with_edge_swipe_back(EdgeSwipeConfig::new())
    });
    surface.reconcile(FrameId(1));
    let pane = first_pointer_down_node(surface.store()).unwrap();
    layout_pane(&mut surface, pane, 400.0, 800.0);
    let nav = nav_slot.get().unwrap();

    surface.run_in_runtime(|| nav.push(RegRoute::Sheet).unwrap());
    surface.reconcile(FrameId(2));
    for f in 3..70 {
        surface.tick(f * 16);
        surface.reconcile(FrameId(f));
    }

    // Finger 1 starts downward sheet drag; NaN move + Finger 2 PointerDown MUST NOT freeze/reset
    // Finger 1; Finger 1 finishes past commit_progress and dismisses the Sheet!
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, pane, TimestampUs(2000), InteractionEvent::PointerDown, 100.0, 100.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, pane, TimestampUs(18_000), InteractionEvent::PointerMove, 100.0, 260.0)
    });
    // Stray NaN move on finger 1 must be ignored without corrupting state.
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, pane, TimestampUs(20_000), InteractionEvent::PointerMove, f32::NAN, f32::INFINITY)
    });
    // Second finger PointerDown must NOT reset/freeze finger 1!
    drag.push_pointer(PointerEventInput {
        pointer_id: 2,
        ..PointerEventInput::at(SID, pane, TimestampUs(22_000), InteractionEvent::PointerDown, 200.0, 200.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, pane, TimestampUs(36_000), InteractionEvent::PointerMove, 100.0, 500.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, pane, TimestampUs(50_000), InteractionEvent::PointerUp, 100.0, 520.0)
    });
    surface.dispatch_events(drag.as_validated());
    surface.reconcile(FrameId(71));

    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        RegRoute::Home,
        "multi-touch second finger and NaN samples must not freeze Sheet drag dismissal"
    );
}

// ---------------------------------------------------------------------------
// P0-5: Nested bubbling halts on child Blocked/Forbidden guard
// ---------------------------------------------------------------------------

#[test]
fn p0_5_nested_bubbling_does_not_bypass_child_blocked_or_forbidden_guards() {
    let parent_slot = Rc::new(Cell::new(None));
    let child_slot = Rc::new(Cell::new(None));
    let pc = Rc::clone(&parent_slot);
    let cc = Rc::clone(&child_slot);

    let mut surface = ReactiveSurface::new(SID, move || {
        let pc = Rc::clone(&pc);
        let cc = Rc::clone(&cc);
        RouterProvider::new(RegRoute::Home, move |_| {
            pc.set(Some(use_router::<RegRoute>()));
            let cc = Rc::clone(&cc);
            RouterProvider::new(RegRoute::Home, move |cr| {
                cc.set(Some(use_router::<RegRoute>()));
                Text(cr.to_path())
            })
            .with_guard_fn(|ctx| match (ctx.action, &ctx.to) {
                (NavigationAction::Pop, _) => GuardDecision::Block,
                (_, RegRoute::Guarded) => GuardDecision::Forbidden,
                _ => GuardDecision::Allow,
            })
        })
    });
    surface.reconcile(FrameId(1));
    let parent = parent_slot.get().unwrap();

    surface.run_in_runtime(|| {
        parent.push(RegRoute::Details(1)).unwrap();
    });
    surface.reconcile(FrameId(2));
    // Re-capture active child after parent navigated to Details(1).
    let child = child_slot.get().unwrap();
    surface.run_in_runtime(|| {
        child.push(RegRoute::Details(2)).unwrap();
    });
    surface.reconcile(FrameId(3));

    // Child pop is Blocked by child guard -> MUST return BubbleResult::Blocked and NOT pop parent!
    assert_eq!(
        surface.run_in_runtime(|| child.go_back_or_bubble()),
        BubbleResult::Blocked
    );
    assert_eq!(surface.run_in_runtime(|| parent.current_route()), RegRoute::Details(1));
    assert_eq!(surface.run_in_runtime(|| child.current_route()), RegRoute::Details(2));

    // Child URI matches RegRoute::Guarded and is Forbidden -> MUST NOT bubble to parent!
    assert_eq!(
        surface.run_in_runtime(|| child.navigate_uri_or_bubble("/guarded")),
        BubbleResult::Blocked
    );
    assert_eq!(surface.run_in_runtime(|| parent.current_route()), RegRoute::Details(1));
}

// ---------------------------------------------------------------------------
// P1-1 & P1-2: Unmount transition hooks, edge-swipe commit/cancel, backward
// pop grab safety, and underdamped bouncy Spring overshoot
// ---------------------------------------------------------------------------

#[test]
fn p1_1_and_p1_2_unmount_hooks_edge_swipe_lifecycle_and_bouncy_spring_overshoot() {
    type Log = Rc<RefCell<Vec<(String, TransitionKind, bool, &'static str)>>>;
    let nav_slot = Rc::new(Cell::new(None));
    let gest_slot = Rc::new(Cell::new(None));
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let nc = Rc::clone(&nav_slot);
    let gc = Rc::clone(&gest_slot);
    let lc = Rc::clone(&log);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let gc = Rc::clone(&gc);
        let lc = Rc::clone(&lc);
        RouterProvider::new(RegRoute::Home, move |r| {
            nc.set(Some(use_router::<RegRoute>()));
            gc.set(Some(use_back_gesture_state()));
            let p1 = r.to_path();
            let p2 = p1.clone();
            let l1 = Rc::clone(&lc);
            let l2 = Rc::clone(&lc);
            on_transition_start(move |ev| {
                l1.borrow_mut().push((p1.clone(), ev.kind, ev.interrupted, "start"));
            });
            on_transition_end(move |ev| {
                l2.borrow_mut().push((p2.clone(), ev.kind, ev.interrupted, "end"));
            });
            Node::new().test_id(format!("u:{}", r.to_path()))
        })
        .retention(RetentionPolicy::Unmount)
        .with_edge_swipe_back(EdgeSwipeConfig::new())
    });
    surface.reconcile(FrameId(1));
    let pane = first_pointer_down_node(surface.store()).unwrap();
    layout_pane(&mut surface, pane, 400.0, 800.0);
    let nav = nav_slot.get().unwrap();
    let gesture = gest_slot.get().unwrap();

    // 1. P1-2: Underdamped bouncy Spring visibly overshoots past 0.0 (< 0.0 in LTR)!
    surface.run_in_runtime(|| nav.push(RegRoute::Bouncy).unwrap());
    surface.reconcile(FrameId(2));
    let mut min_x = f32::INFINITY;
    for f in 3..90 {
        surface.tick(f * 16);
        surface.reconcile(FrameId(f));
        if let Some(tx) = wrapper_translate_x(&surface, "u:/bouncy") {
            min_x = min_x.min(tx);
        }
    }
    assert!(
        min_x < -1.0,
        "underdamped Spring transition must overshoot past 0.0 before settling, min_x={min_x}"
    );
    // P1-1: Under Unmount, exiting "/" received start AND end before disposal!
    assert!(
        log.borrow()
            .iter()
            .any(|e| e.0 == "/" && e.1 == TransitionKind::Exit && e.3 == "start"),
        "Unmount exiting screen must receive start: {:?}",
        *log.borrow()
    );
    assert!(
        log.borrow()
            .iter()
            .any(|e| e.0 == "/" && e.1 == TransitionKind::Exit && !e.2 && e.3 == "end"),
        "Unmount exiting screen must receive end(interrupted=false): {:?}",
        *log.borrow()
    );

    // 2. P1-1: Edge-swipe CANCEL (slow drag below both progress=0.35 and velocity=500dp/s)
    //    stays on /bouncy and settles with interrupted=true!
    log.borrow_mut().clear();
    let mut cancel_drag = EventBatchBuf::new();
    cancel_drag.push_pointer(PointerEventInput {
        pointer_id: 10,
        ..PointerEventInput::at(SID, pane, TimestampUs(2_000), InteractionEvent::PointerDown, 10.0, 200.0)
    });
    cancel_drag.push_pointer(PointerEventInput {
        pointer_id: 10,
        ..PointerEventInput::at(SID, pane, TimestampUs(502_000), InteractionEvent::PointerMove, 70.0, 200.0)
    });
    surface.dispatch_events(cancel_drag.as_validated());
    surface.reconcile(FrameId(91));
    let mut release_cancel = EventBatchBuf::new();
    release_cancel.push_pointer(PointerEventInput {
        pointer_id: 10,
        ..PointerEventInput::at(SID, pane, TimestampUs(702_000), InteractionEvent::PointerUp, 70.0, 200.0)
    });
    surface.dispatch_events(release_cancel.as_validated());
    surface.reconcile(FrameId(92));
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        RegRoute::Bouncy,
        "slow short edge-swipe must cancel rather than commit"
    );
    for f in 93..150 {
        surface.tick(2000 + f * 16);
        surface.reconcile(FrameId(f));
    }
    assert!(
        log.borrow()
            .iter()
            .any(|e| e.0 == "/bouncy" && e.1 == TransitionKind::Exit && e.2 && e.3 == "end"),
        "cancelled edge-swipe must settle with interrupted=true: {:?}",
        *log.borrow()
    );

    // 3. P1-1: Edge-swipe COMMIT fires start ONCE, no false interrupted=true, end(interrupted=false) ONCE!
    log.borrow_mut().clear();
    let mut commit_drag = EventBatchBuf::new();
    commit_drag.push_pointer(PointerEventInput {
        pointer_id: 11,
        ..PointerEventInput::at(SID, pane, TimestampUs(5000), InteractionEvent::PointerDown, 10.0, 200.0)
    });
    commit_drag.push_pointer(PointerEventInput {
        pointer_id: 11,
        ..PointerEventInput::at(SID, pane, TimestampUs(21_000), InteractionEvent::PointerMove, 220.0, 200.0)
    });
    surface.dispatch_events(commit_drag.as_validated());
    surface.reconcile(FrameId(151));
    let mut release_commit = EventBatchBuf::new();
    release_commit.push_pointer(PointerEventInput {
        pointer_id: 11,
        ..PointerEventInput::at(SID, pane, TimestampUs(37_000), InteractionEvent::PointerUp, 260.0, 200.0)
    });
    surface.dispatch_events(release_commit.as_validated());
    surface.reconcile(FrameId(152));
    for f in 153..220 {
        surface.tick(5000 + f * 16);
        surface.reconcile(FrameId(f));
    }
    let bouncy_starts = log
        .borrow()
        .iter()
        .filter(|e| e.0 == "/bouncy" && e.1 == TransitionKind::Exit && e.3 == "start")
        .count();
    let bouncy_interrupted = log
        .borrow()
        .iter()
        .any(|e| e.0 == "/bouncy" && e.2 && e.3 == "end");
    let bouncy_clean_ends = log
        .borrow()
        .iter()
        .filter(|e| e.0 == "/bouncy" && e.1 == TransitionKind::Exit && !e.2 && e.3 == "end")
        .count();
    assert_eq!(bouncy_starts, 1, "edge-swipe commit must not fire duplicate start: {:?}", *log.borrow());
    assert!(!bouncy_interrupted, "edge-swipe commit must not fire interrupted=true: {:?}", *log.borrow());
    assert_eq!(bouncy_clean_ends, 1, "edge-swipe commit must fire clean end once: {:?}", *log.borrow());

    // 4. P1-1: Reduced-motion immediate transition under Unmount still delivers exiting start + end!
    log.borrow_mut().clear();
    surface.run_in_runtime(|| {
        gesture.set_config(EdgeSwipeConfig::new().reduced_motion(true));
        nav.push(RegRoute::Details(1)).unwrap();
    });
    surface.reconcile(FrameId(221));
    assert!(
        log.borrow()
            .iter()
            .any(|e| e.0 == "/" && e.1 == TransitionKind::Exit && e.3 == "start"),
        "reduced-motion Unmount exiting screen must receive start"
    );
    assert!(
        log.borrow()
            .iter()
            .any(|e| e.0 == "/" && e.1 == TransitionKind::Exit && !e.2 && e.3 == "end"),
        "reduced-motion Unmount exiting screen must receive immediate end"
    );

    // 5. P1-2: During backward pop (Details(2) -> Details(1)), mid-screen touch does NOT hijack!
    surface.run_in_runtime(|| {
        gesture.set_config(EdgeSwipeConfig::new().reduced_motion(false));
        nav.push(RegRoute::Details(2)).unwrap();
    });
    surface.reconcile(FrameId(222));
    for f in 223..290 {
        surface.tick(9000 + f * 16);
        surface.reconcile(FrameId(f));
    }
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(291));
    surface.tick(15_000);
    surface.reconcile(FrameId(292));
    surface.tick(15_032);
    surface.reconcile(FrameId(293));
    let mut mid_grab = EventBatchBuf::new();
    mid_grab.push_pointer(PointerEventInput {
        pointer_id: 12,
        ..PointerEventInput::at(SID, pane, TimestampUs(16_000), InteractionEvent::PointerDown, 200.0, 200.0)
    });
    mid_grab.push_pointer(PointerEventInput {
        pointer_id: 12,
        ..PointerEventInput::at(SID, pane, TimestampUs(32_000), InteractionEvent::PointerMove, 260.0, 200.0)
    });
    surface.dispatch_events(mid_grab.as_validated());
    assert!(
        !surface.run_in_runtime(|| gesture.is_active()),
        "mid-screen grab during backward pop must not start edge-swipe on wrong pair"
    );
}

// ---------------------------------------------------------------------------
// P1-3: preload honors with_get_id & survives KeepTabs switches
// ---------------------------------------------------------------------------

#[test]
fn p1_3_preload_honors_with_get_id_and_survives_keep_tabs_switches() {
    let tabs_slot = Rc::new(Cell::new(None));
    let mounts: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let tc = Rc::clone(&tabs_slot);
    let mc = Rc::clone(&mounts);

    let mut surface = ReactiveSurface::new(SID, move || {
        let tc = Rc::clone(&tc);
        let mc = Rc::clone(&mc);
        Tabs::new(
            vec![
                TabSpec::new(RegTab::One, "one", RegRoute::Home),
                TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
            ],
            RegTab::One,
            move |route| {
                tc.set(Some(use_tab_navigator::<RegTab, RegRoute>()));
                mc.borrow_mut().push(route.to_path());
                Text(route.to_path())
            },
        )
        .with_get_id(|r| match r {
            RegRoute::Editor { doc } => Some(format!("doc:{doc}")),
            _ => None,
        })
        .retention(RetentionPolicy::KeepTabs)
    });
    surface.reconcile(FrameId(1));
    let tabs = tabs_slot.get().unwrap();

    // Preload Editor{doc: "spec"} -> key uses with_get_id ("doc:spec").
    let target = RegRoute::Editor { doc: "spec".into() };
    surface.run_in_runtime(|| tabs.preload(target.clone()));
    surface.reconcile(FrameId(2));
    assert!(surface.run_in_runtime(|| tabs.is_preloaded(&target)));

    // Switch to Tab Two and back under KeepTabs -> warm preloaded slot MUST NOT be evicted!
    surface.run_in_runtime(|| tabs.select_tab(RegTab::Two).unwrap());
    surface.reconcile(FrameId(3));
    surface.run_in_runtime(|| tabs.select_tab(RegTab::One).unwrap());
    surface.reconcile(FrameId(4));
    assert!(
        surface.run_in_runtime(|| tabs.is_preloaded(&target)),
        "KeepTabs tab switch must not evict warm preloaded slot"
    );

    // Push target -> promotes warm slot with ZERO remounts!
    let count_before = mounts.borrow().iter().filter(|p| *p == "/editor?doc=spec").count();
    assert_eq!(count_before, 1);
    surface.run_in_runtime(|| tabs.push(target).unwrap());
    surface.reconcile(FrameId(5));
    let count_after = mounts.borrow().iter().filter(|p| *p == "/editor?doc=spec").count();
    assert_eq!(count_after, 1, "pushing with_get_id preloaded route must promote without remounting");
}

// ---------------------------------------------------------------------------
// P1-4, P1-5, P1-10, P2-16, P2-17, P2-19, P2-20: TabHistory, restore IDs,
// deferred tab reselect, reset_with_modals snapshot, DeepLinkPlan, path errors
// ---------------------------------------------------------------------------

#[test]
fn p1_4_tab_history_pop_to_pop_n_reset_and_per_tab_stack_no_cross_tab_hop() {
    // PushAll: pop_to, pop_n, and reset clear visits cleanly.
    let backend = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
    let tabs_slot = Rc::new(Cell::new(None));
    let tc = Rc::clone(&tabs_slot);
    let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(&backend)));
    let mut surface = ReactiveSurface::new(SID, move || {
        let tc = Rc::clone(&tc);
        Tabs::new(
            vec![
                TabSpec::new(RegTab::One, "one", RegRoute::Home),
                TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
            ],
            RegTab::One,
            move |r| {
                tc.set(Some(use_tab_navigator::<RegTab, RegRoute>()));
                Text(r.to_path())
            },
        )
        .with_history_mode(adapter, reg_tab_for, TabHistoryMode::PushAll)
    });
    surface.reconcile(FrameId(1));
    let tabs = tabs_slot.get().unwrap();

    surface.run_in_runtime(|| {
        tabs.push(RegRoute::Details(1)).unwrap();
        tabs.push(RegRoute::Details(2)).unwrap();
        tabs.push(RegRoute::Details(3)).unwrap();
        tabs.pop_to_route(&RegRoute::Details(1)).unwrap();
    });
    assert_eq!(backend.borrow().current_href(), "/details/1");
    assert_eq!(backend.borrow().cursor(), 1, "pop_to must travel back to visited browser entry");

    surface.run_in_runtime(|| {
        tabs.push(RegRoute::Details(4)).unwrap();
        tabs.pop_n(2).unwrap();
    });
    assert_eq!(backend.borrow().current_href(), "/");
    assert_eq!(backend.borrow().cursor(), 0, "pop_n must travel back to root browser entry");

    surface.run_in_runtime(|| {
        tabs.replace_stack(vec![RegRoute::Details(50)]).unwrap();
    });
    assert_eq!(backend.borrow().current_href(), "/details/50");

    // PerTabStack: intra-tab pop travels back (no duplicate entries) & popstate refuses cross-tab hop!
    let backend2 = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
    let tabs_slot2 = Rc::new(Cell::new(None));
    let tc2 = Rc::clone(&tabs_slot2);
    let adapter2 = WebHistoryAdapter::new("", SharedMem(Rc::clone(&backend2)));
    let mut surface2 = ReactiveSurface::new(SID, move || {
        let tc2 = Rc::clone(&tc2);
        Tabs::new(
            vec![
                TabSpec::new(RegTab::One, "one", RegRoute::Home),
                TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
            ],
            RegTab::One,
            move |r| {
                tc2.set(Some(use_tab_navigator::<RegTab, RegRoute>()));
                Text(r.to_path())
            },
        )
        .with_history_mode(adapter2, reg_tab_for, TabHistoryMode::PerTabStack)
    });
    surface2.reconcile(FrameId(1));
    let tabs2 = tabs_slot2.get().unwrap();

    surface2.run_in_runtime(|| {
        tabs2.push(RegRoute::Details(1)).unwrap();
        assert_eq!(backend2.borrow().cursor(), 1);
        tabs2.pop().unwrap();
        assert_eq!(backend2.borrow().cursor(), 0, "PerTabStack intra-tab pop must rewind browser index");
        tabs2.push(RegRoute::Details(2)).unwrap();
        tabs2.select_tab(RegTab::Two).unwrap();
    });
    // Browser Back attempts to jump to Tab One's earlier entry at pos 0 -> PerTabStack refuses!
    backend2.borrow_mut().go_back();
    assert_eq!(surface2.run_in_runtime(|| tabs2.handle_popstate()), None);
    assert_eq!(surface2.run_in_runtime(|| tabs2.active_tab()), RegTab::Two);
}

#[test]
fn p1_5_p2_16_p2_17_p2_19_p2_20_reset_modals_restore_ids_get_id_and_limits() {
    // P1-5 & P2-16: reset_with_modals gives distinct ViewId for modal even with same route, and
    // reports active modal in returned NavigationTransition.
    let mut router = RouterState::new(RegRoute::Home).with_get_id(|r| match r {
        RegRoute::Home => Some("explicit-override".into()),
        _ => None,
    });
    // P2-19: set_get_id overrides Routable::route_instance_id() on root!
    assert_eq!(router.current().route_instance_id(), Some("explicit-override"));

    let tr = router
        .reset_with_modals(vec![RegRoute::Details(7)], vec![RegRoute::Details(7)])
        .unwrap();
    assert!(tr.is_modal, "reset_with_modals with non-empty modals must set is_modal=true");
    assert_eq!(tr.route, RegRoute::Details(7));
    assert_ne!(
        router.current().views[0],
        router.active_modal().unwrap().views[0],
        "modal in plan_reset must not inherit stack top's ViewId"
    );

    // P1-5: TabRouterState::restore_navigation_path on Tab Two avoids entry_id collision with Tab One!
    let mut tabs = TabRouterState::with_specs(
        vec![
            TabSpec::new(RegTab::One, "one", RegRoute::Home),
            TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
        ],
        RegTab::One,
    )
    .unwrap();
    let tab0_id = tabs.tab_stack(RegTab::One).unwrap().current().entry_id;
    let path = NavigationPath::new(
        vec![
            NavigationPathEntry::new(RegRoute::Details(100)),
            NavigationPathEntry::new(RegRoute::Details(101)),
        ],
        1,
    )
    .with_schema_version(1)
    .with_active_tab_id("two");
    let encoded = encode_navigation_path(&path).unwrap();
    tabs.restore_navigation_path(&encoded, 1, PathLimits::default())
        .unwrap();
    let tab1_ids: Vec<u64> = tabs
        .tab_stack(RegTab::Two)
        .unwrap()
        .entries()
        .iter()
        .map(|e| e.entry_id)
        .collect();
    assert!(
        !tab1_ids.contains(&tab0_id),
        "restored Tab Two entry_ids {tab1_ids:?} must not collide with Tab One entry_id {tab0_id}"
    );

    // P2-20: LimitExceeded mapped distinctly from Truncated when URI exceeds PathLimits.
    let tight = PathLimits {
        max_uri_bytes: 4,
        ..PathLimits::default()
    };
    assert!(matches!(
        decode_navigation_path_with_limits::<RegRoute>(&encoded, 1, tight),
        Err(PathDecodeError::LimitExceeded { field: "uri", .. })
    ));

    // P2-17: DeepLinkPlan rejects empty DeepLinkSegment::uris & executes apply_nested_segments.
    let empty_seg = DeepLinkPlan::<RegRoute, RegTab>::single(RegRoute::Home)
        .with_nested(DeepLinkSegment::new("child", vec![]));
    assert_eq!(
        empty_seg.validate(DeepLinkHydrationLimits::default()),
        Err(DeepLinkHydrationError::EmptyStack)
    );
    let valid_seg = DeepLinkPlan::<RegRoute, RegTab>::single(RegRoute::Home).with_nested(
        DeepLinkSegment::new("outer", vec!["/details/1".into()])
            .with_child(DeepLinkSegment::new("inner", vec!["/details/2".into()])),
    );
    let mut applied = Vec::new();
    valid_seg
        .apply_nested_segments(DeepLinkHydrationLimits::default(), |name, uris| {
            applied.push((name.to_owned(), uris.to_vec()));
            Ok(())
        })
        .unwrap();
    assert_eq!(
        applied,
        vec![
            ("outer".into(), vec!["/details/1".into()]),
            ("inner".into(), vec!["/details/2".into()]),
        ]
    );
}

#[test]
fn p1_10_and_p2_17_deferred_tab_reselect_and_drawer_close_on_hydrate() {
    let tabs_slot = Rc::new(Cell::new(None));
    let held: Rc<RefCell<Option<LeaveAttempt>>> = Rc::new(RefCell::new(None));
    let reselects = Rc::new(Cell::new(0u32));
    let drawer_open = Rc::new(Cell::new(true));
    let tc = Rc::clone(&tabs_slot);
    let hc = Rc::clone(&held);
    let rc = Rc::clone(&reselects);
    let dc = Rc::clone(&drawer_open);

    let mut surface = ReactiveSurface::new(SID, move || {
        let tc = Rc::clone(&tc);
        let hc = Rc::clone(&hc);
        let rc = Rc::clone(&rc);
        let d1 = Rc::clone(&dc);
        let d2 = Rc::clone(&dc);
        register_drawer_back_handler(
            current_scope_id(),
            move || d1.get(),
            move || {
                d2.set(false);
                true
            },
        );
        Tabs::new(
            vec![
                TabSpec::new(RegTab::One, "one", RegRoute::Home),
                TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
            ],
            RegTab::One,
            move |route| {
                tc.set(Some(use_tab_navigator::<RegTab, RegRoute>()));
                if *route == RegRoute::Details(5) {
                    let hc2 = Rc::clone(&hc);
                    use_leave_guard(|| true, move |a| *hc2.borrow_mut() = Some(a));
                }
                Text(route.to_path())
            },
        )
        .child(LazyChildren::new(move || {
            let r2 = Rc::clone(&rc);
            use_tab_reselect_for::<RegTab, RegRoute>(RegTab::One, move || {
                r2.set(r2.get() + 1);
            });
            Outlet::new()
        }))
    });
    surface.reconcile(FrameId(1));
    let tabs = tabs_slot.get().unwrap();

    surface.run_in_runtime(|| tabs.push(RegRoute::Details(5)).unwrap());
    surface.reconcile(FrameId(2));

    // P1-10: Re-tap active tab held by leave guard -> deferred proceed() MUST fire tab reselect!
    surface.run_in_runtime(|| {
        assert_eq!(tabs.select_tab(RegTab::One), Err(NavigationError::Held));
        assert_eq!(reselects.get(), 0);
        assert!(held.borrow_mut().take().unwrap().proceed());
    });
    assert_eq!(reselects.get(), 1, "deferred LeaveAttempt::proceed() must emit use_tab_reselect");

    // P2-17: hydrate_deep_link with drawer_open == Some(false) closes open enclosing drawer!
    assert!(drawer_open.get());
    let plan = DeepLinkPlan::new(vec![RegRoute::Details(100), RegRoute::Details(105)])
        .with_tab(RegTab::Two)
        .with_drawer_open(false);
    surface
        .run_in_runtime(|| tabs.hydrate_deep_link(&plan, DeepLinkHydrationLimits::default()))
        .unwrap();
    assert!(!drawer_open.get(), "hydrate_deep_link with drawer_open=Some(false) must close drawer");
}

// ---------------------------------------------------------------------------
// P1-6: Disposed child focus effect never runs or leaks cleanup on refocus
// ---------------------------------------------------------------------------

#[test]
fn p1_6_disposed_child_focus_effect_is_skipped_and_never_leaks_cleanup() {
    let nav_slot = Rc::new(Cell::new(None));
    let show_child_slot = Rc::new(Cell::new(None));
    let child_runs = Rc::new(Cell::new(0u32));
    let child_cleanups = Rc::new(Cell::new(0u32));
    let nc = Rc::clone(&nav_slot);
    let sc = Rc::clone(&show_child_slot);
    let rc = Rc::clone(&child_runs);
    let cc = Rc::clone(&child_cleanups);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let sc = Rc::clone(&sc);
        let rc = Rc::clone(&rc);
        let cc = Rc::clone(&cc);
        RouterProvider::new(RegRoute::Home, move |route| {
            nc.set(Some(use_router::<RegRoute>()));
            if *route == RegRoute::Home {
                let show_child = Signal::new(true);
                sc.set(Some(show_child));
                let r1 = Rc::clone(&rc);
                let c1 = Rc::clone(&cc);
                Node::new().child(Show::new(
                    move || show_child.get(),
                    move || {
                        let r2 = Rc::clone(&r1);
                        let c2 = Rc::clone(&c1);
                        use_focus_effect(move || {
                            r2.set(r2.get() + 1);
                            let c3 = Rc::clone(&c2);
                            move || c3.set(c3.get() + 1)
                        });
                        Text("Child")
                    },
                ))
            } else {
                Node::new().child(Text("Other"))
            }
        })
        .retention(RetentionPolicy::KeepStack { max_alive: 4 })
    });
    surface.reconcile(FrameId(1));
    let nav = nav_slot.get().unwrap();
    let show_child = show_child_slot.get().unwrap();
    assert_eq!((child_runs.get(), child_cleanups.get()), (1, 0));

    // Hide child -> cleanup runs once, alive becomes false.
    surface.run_in_runtime(|| show_child.set(false));
    surface.reconcile(FrameId(2));
    assert_eq!((child_runs.get(), child_cleanups.get()), (1, 1));

    // Blur and re-focus Home -> disposed child focus effect MUST NOT run again!
    surface.run_in_runtime(|| nav.push(RegRoute::Details(1)).unwrap());
    surface.reconcile(FrameId(3));
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(4));
    assert_eq!((child_runs.get(), child_cleanups.get()), (1, 1));
}

// ---------------------------------------------------------------------------
// P1-7 & P2-18: Chrome callback/signal equality, single eval, title clear, modal
// ---------------------------------------------------------------------------

#[test]
fn p1_7_and_p2_18_chrome_eq_single_eval_title_clear_and_modal_chrome() {
    let nav_slot = Rc::new(Cell::new(None));
    let chrome_slot = Rc::new(Cell::new(None));
    let evals = Rc::new(Cell::new(0u32));
    let version_sig = Rc::new(Cell::new(None));
    let cb_hits = Rc::new(Cell::new(0u32));
    let nc = Rc::clone(&nav_slot);
    let cc = Rc::clone(&chrome_slot);
    let ec = Rc::clone(&evals);
    let vc = Rc::clone(&version_sig);
    let hc = Rc::clone(&cb_hits);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let cc = Rc::clone(&cc);
        let ec = Rc::clone(&ec);
        let vc = Rc::clone(&vc);
        let hc = Rc::clone(&hc);
        RouterProvider::new(RegRoute::Home, move |route| {
            nc.set(Some(use_router::<RegRoute>()));
            if *route == RegRoute::Home {
                let ver = Signal::new(1u32);
                vc.set(Some(ver));
                let q1: Signal<FlatStr> = Signal::new("a".into());
                let q2: Signal<FlatStr> = Signal::new("b".into());
                let ec2 = Rc::clone(&ec);
                let hc2 = Rc::clone(&hc);
                use_screen_chrome(move || {
                    ec2.set(ec2.get() + 1);
                    let v = ver.get();
                    let hc3 = Rc::clone(&hc2);
                    let mut chrome = ScreenChrome::new()
                        .trailing_item(ToolbarItem::new("act", "Action").on_press(move || {
                            hc3.set(hc3.get() + v);
                        }))
                        .searchable(SearchableConfig::new(if v == 1 { q1 } else { q2 }));
                    if v == 1 {
                        chrome = chrome.title("Custom Home");
                    }
                    chrome
                });
            }
            Text(route.to_path())
        })
        .with_modal(|_| {
            use_screen_chrome_static(ScreenChrome::new().title("Modal Sheet Title"));
            Text("Modal")
        })
        .child(LazyChildren::new(move || {
            cc.set(Some(use_active_screen_chrome::<RegRoute>()));
            (Outlet::new(), ModalHost::new())
        }))
    });
    surface.reconcile(FrameId(1));

    let nav = nav_slot.get().unwrap();
    let chrome = chrome_slot.get().unwrap();
    let ver = version_sig.get().unwrap();

    // P2-18: chrome() evaluated ONCE on initial mount (zero double evaluation).
    assert_eq!(evals.get(), 1, "use_screen_chrome must evaluate once on mount");
    assert_eq!(surface.run_in_runtime(|| chrome.get().title), "Custom Home");

    // P1-7 & P2-18: Changing signal & callback updates chrome even with same id/label; clearing
    // title to None falls back to document_title("Home") AND clears cached back_history title!
    let prev_q = surface.run_in_runtime(|| chrome.get().searchable.unwrap().query);
    surface.run_in_runtime(|| ver.set(2));
    surface.reconcile(FrameId(2));
    let resolved = surface.run_in_runtime(|| chrome.get());
    assert_eq!(resolved.title, "Home");
    assert_ne!(resolved.searchable.as_ref().unwrap().query, prev_q);
    resolved.trailing_items[0].trigger();
    assert_eq!(cb_hits.get(), 2, "updated ToolbarItem callback must replace stale handler");

    // Push Details(1) -> back_history must show "Home" (NOT stale "Custom Home"!).
    surface.run_in_runtime(|| nav.push(RegRoute::Details(1)).unwrap());
    surface.reconcile(FrameId(3));
    assert_eq!(
        surface.run_in_runtime(|| chrome.get().back_button_title),
        Some("Home".into())
    );

    // P2-18: Opening modal resolves modal's ScreenChrome cleanly!
    surface.run_in_runtime(|| nav.open_modal(RegRoute::Modal).unwrap());
    surface.reconcile(FrameId(4));
    assert_eq!(surface.run_in_runtime(|| chrome.get().title), "Modal Sheet Title");
}

// ---------------------------------------------------------------------------
// P1-8: Link keyboard Enter after OnPointerDown/right-click & OnClick jitter
// ---------------------------------------------------------------------------

#[test]
fn p1_8_link_keyboard_enter_after_modifier_or_pointer_down_and_onclick_jitter() {
    let nav_slot = Rc::new(Cell::new(None));
    let nc = Rc::clone(&nav_slot);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        RouterProvider::new(RegRoute::Home, move |r| {
            nc.set(Some(use_router::<RegRoute>()));
            Text(r.to_path())
        })
        .child(
            Node::new()
                .child(
                    Link::new(RegRoute::Details(1), Text("Fast"))
                        .activation(LinkActivation::OnPointerDown)
                        .test_id("fast-lnk"),
                )
                .child(
                    Link::new(RegRoute::Details(2), Text("Click"))
                        .activation(LinkActivation::OnClick)
                        .prefetch_strategy(PrefetchStrategy::OnPress)
                        .test_id("click-lnk"),
                )
                .child(Outlet::new()),
        )
    });
    surface.reconcile(FrameId(1));
    let nav = nav_slot.get().unwrap();
    let fast = surface.store().find_by_test_id("fast-lnk").unwrap();
    let click = surface.store().find_by_test_id("click-lnk").unwrap();

    // 1. Right-click / Cmd+Click on fast link MUST NOT swallow a subsequent keyboard Enter Press!
    let mut mod_down = EventBatchBuf::new();
    mod_down.push_pointer(PointerEventInput {
        pointer_id: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::MOD_META,
        ..PointerEventInput::at(SID, fast, TimestampUs(10), InteractionEvent::PointerDown, 20.0, 20.0)
    });
    surface.dispatch_events(mod_down.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), RegRoute::Home);

    let mut kbd_enter = EventBatchBuf::new();
    kbd_enter.push_press(SID, fast, TimestampUs(20), 0.0, 0.0);
    surface.dispatch_events(kbd_enter.as_validated());
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        RegRoute::Details(1),
        "keyboard Enter after Cmd+PointerDown must still activate link"
    );

    // 2. Mouse OnPointerDown followed by keyboard Enter at (0,0) (e.g. after returning) activates!
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(2));
    let mut mdown = EventBatchBuf::new();
    mdown.push_pointer(PointerEventInput {
        pointer_id: 2,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, fast, TimestampUs(100), InteractionEvent::PointerDown, 20.0, 20.0)
    });
    surface.dispatch_events(mdown.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), RegRoute::Details(1));
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(3));

    let mut kbd_enter2 = EventBatchBuf::new();
    kbd_enter2.push_press(SID, fast, TimestampUs(110), 0.0, 0.0);
    surface.dispatch_events(kbd_enter2.as_validated());
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        RegRoute::Details(1),
        "keyboard Enter after OnPointerDown must not be swallowed"
    );

    // 3. Default LinkActivation::OnClick with 15px pointer jitter still navigates on Press!
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(4));
    let mut jitter = EventBatchBuf::new();
    jitter.push_pointer(PointerEventInput {
        pointer_id: 3,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, click, TimestampUs(200), InteractionEvent::PointerDown, 10.0, 10.0)
    });
    jitter.push_pointer(PointerEventInput {
        pointer_id: 3,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, click, TimestampUs(210), InteractionEvent::PointerMove, 25.0, 10.0)
    });
    jitter.push_event(
        TableEventInput {
            table: NV_TABLE_INTERACTION,
            surface: SID,
            node: click,
            timestamp: TimestampUs(220),
            flags: EventFlags::EMPTY,
            payload: [25f32.to_bits(), 10f32.to_bits(), 1, 0, 0, 0],
        },
        InteractionEvent::Press,
        &[],
    );
    surface.dispatch_events(jitter.as_validated());
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        RegRoute::Details(2),
        "default OnClick link must tolerate 15px mouse jitter inside the link"
    );
}

// ---------------------------------------------------------------------------
// P1-9: NavigationSplitView handle deduction, stale overlay flag, and NaN
// ---------------------------------------------------------------------------

#[test]
fn p1_9_split_view_handle_budget_stale_overlay_and_nan_safety() {
    let ctrl_slot = Rc::new(Cell::new(None));
    let bubble_slot: Rc<RefCell<Option<BubbleNavigator>>> = Rc::new(RefCell::new(None));
    let cc = Rc::clone(&ctrl_slot);
    let bc = Rc::clone(&bubble_slot);

    let mut surface = ReactiveSurface::new(SID, move || {
        let cc = Rc::clone(&cc);
        let bc = Rc::clone(&bc);
        NavigationSplitView::three_column(
            Text("Sidebar"),
            Text("Content"),
            LazyChildren::new(move || {
                cc.set(Some(use_split_view()));
                *bc.borrow_mut() = Some(use_navigation_bubbling());
                Text("Detail")
            }),
        )
        .inspector(Text("Inspector"))
        .inspector_open(true)
    });
    surface.reconcile(FrameId(1));

    let ctrl = ctrl_slot.get().unwrap();
    let bubble = bubble_slot.borrow().clone().unwrap();

    // 1. Desktop (1280dp) with 3 visible resize handles (18dp total): detail width deducts 18dp
    //    so sidebar + content + detail + inspector + 3*6dp handles == 1280dp (zero overflow!).
    let det_node = surface.store().find_by_test_id("nv-split-detail").unwrap();
    let g = surface.run_in_runtime(|| ctrl.geometry());
    let detail_layout = surface.store().try_row::<Layout>(det_node).unwrap();
    assert_eq!(
        detail_layout.width(),
        Length::points(g.detail_width - 18.0),
        "detail width must deduct 18dp for 3 visible handles"
    );

    // 2. Open tablet sidebar overlay, then resize back to Desktop (1440dp): stale
    //    `sidebar_overlay_open` and docked desktop `inspector_open` MUST NOT swallow Back!
    surface.run_in_runtime(|| {
        ctrl.set_viewport_width(840.0);
        ctrl.set_sidebar_overlay_open(true);
    });
    surface.reconcile(FrameId(2));
    assert!(surface.run_in_runtime(|| bubble.can_go_back()));

    surface.run_in_runtime(|| ctrl.set_viewport_width(1440.0));
    surface.reconcile(FrameId(3));
    assert!(
        !surface.run_in_runtime(|| bubble.can_go_back()),
        "stale tablet sidebar_overlay_open + docked inspector must not claim Back on desktop"
    );
    assert_eq!(surface.run_in_runtime(|| bubble.go_back()), BubbleResult::Unhandled);

    // 3. NaN PointerDown on resize handle & NaN ideal fallback in SplitColumnWidths stay finite!
    let handle = surface.store().find_by_test_id("nv-split-sidebar-handle").unwrap();
    let before_w = surface.run_in_runtime(|| ctrl.sidebar_width());
    let mut bad_drag = EventBatchBuf::new();
    bad_drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, handle, TimestampUs(10), InteractionEvent::PointerDown, f32::NAN, 50.0)
    });
    bad_drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, handle, TimestampUs(20), InteractionEvent::PointerMove, 300.0, 50.0)
    });
    surface.dispatch_events(bad_drag.as_validated());
    assert_eq!(surface.run_in_runtime(|| ctrl.sidebar_width()), before_w);

    let bad_widths = SplitColumnWidths {
        sidebar_ideal: f32::NAN,
        ..SplitColumnWidths::default()
    };
    let clamped = bad_widths.clamp_sidebar(f32::NAN);
    assert!(clamped.is_finite() && clamped >= bad_widths.sidebar_min);
}

// ---------------------------------------------------------------------------
// Pass 2 P1 #1: TabHistory::plan pops in-memory entries after replace_stack /
// hydrate_deep_link at adapter.position > 0 in both PushAll and Replace modes
// ---------------------------------------------------------------------------

#[test]
fn pass2_p1_1_tab_history_pop_after_replace_stack_and_hydrate_at_nonzero_pos() {
    for mode in [TabHistoryMode::PushAll, TabHistoryMode::Replace] {
        let backend = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
        let tabs_slot = Rc::new(Cell::new(None));
        let tc = Rc::clone(&tabs_slot);
        let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(&backend)));
        let mut surface = ReactiveSurface::new(SID, move || {
            let tc = Rc::clone(&tc);
            Tabs::new(
                vec![
                    TabSpec::new(RegTab::One, "one", RegRoute::Home),
                    TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
                ],
                RegTab::One,
                move |r| {
                    tc.set(Some(use_tab_navigator::<RegTab, RegRoute>()));
                    Text(r.to_path())
                },
            )
            .with_history_mode(adapter, reg_tab_for, mode)
        });
        surface.reconcile(FrameId(1));
        let tabs = tabs_slot.get().unwrap();

        // Advance adapter.position to 1, then replace_stack with 2 entries and pop().
        surface.run_in_runtime(|| {
            tabs.push(RegRoute::Details(1)).unwrap();
            assert_eq!(backend.borrow().cursor(), 1);
            tabs.replace_stack(vec![RegRoute::Details(10), RegRoute::Details(20)])
                .unwrap();
            assert_eq!(tabs.current_route(), RegRoute::Details(20));
            assert_eq!(backend.borrow().current_href(), "/details/20");

            tabs.pop().unwrap();
            assert_eq!(
                tabs.current_route(),
                RegRoute::Details(10),
                "mode={mode:?}: pop after replace_stack at pos>0 must pop in-memory stack"
            );
            assert_eq!(backend.borrow().current_href(), "/details/10");
        });

        // Push again (pos > 0), then hydrate_deep_link with 2 entries and pop().
        surface.run_in_runtime(|| {
            tabs.push(RegRoute::Details(21)).unwrap();
            assert!(backend.borrow().cursor() >= 1);
            let plan = DeepLinkPlan::new(vec![RegRoute::Details(30), RegRoute::Details(40)])
                .with_tab(RegTab::One);
            tabs.hydrate_deep_link(&plan, DeepLinkHydrationLimits::default())
                .unwrap();
            assert_eq!(tabs.current_route(), RegRoute::Details(40));
            assert_eq!(backend.borrow().current_href(), "/details/40");

            tabs.pop().unwrap();
            assert_eq!(
                tabs.current_route(),
                RegRoute::Details(30),
                "mode={mode:?}: pop after hydrate_deep_link at pos>0 must pop in-memory stack"
            );
            assert_eq!(backend.borrow().current_href(), "/details/30");
        });
    }
}

// ---------------------------------------------------------------------------
// Pass 2 P1 #2: Non-zero-coord keyboard/a11y Press (detail == 0) and
// KeepStack synchronous focus-effect cleanup on OnPointerDown -> pop() -> Press
// ---------------------------------------------------------------------------

#[test]
fn pass2_p1_2_link_nonzero_coord_keyboard_press_and_keep_stack_fast_roundtrip() {
    // (a) Non-zero-coord keyboard/a11y Press (detail == 0, coords (120, 240)) within 750ms of
    //     both cancelled touch drag and mouse OnPointerDown MUST activate cleanly!
    {
        let nav_slot = Rc::new(Cell::new(None));
        let nc = Rc::clone(&nav_slot);
        let mut surface = ReactiveSurface::new(SID, move || {
            let nc = Rc::clone(&nc);
            RouterProvider::new(RegRoute::Home, move |r| {
                nc.set(Some(use_router::<RegRoute>()));
                Text(r.to_path())
            })
            .child(
                Node::new()
                    .child(
                        Link::new(RegRoute::Details(7), Text("Fast"))
                            .activation(LinkActivation::OnPointerDown)
                            .test_id("p2-fast-lnk"),
                    )
                    .child(Outlet::new()),
            )
        });
        surface.reconcile(FrameId(1));
        let nav = nav_slot.get().unwrap();
        let fast = surface.store().find_by_test_id("p2-fast-lnk").unwrap();

        // Cancelled touch drag sets cancelled=true at t=100; non-zero-coord keyboard Press
        // (detail == 0) at t=150 (50us < 750ms) MUST still activate!
        let mut cancel_then_kbd = EventBatchBuf::new();
        cancel_then_kbd.push_pointer(PointerEventInput {
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            ..PointerEventInput::at(
                SID,
                fast,
                TimestampUs(90),
                InteractionEvent::PointerDown,
                120.0,
                240.0,
            )
        });
        cancel_then_kbd.push_pointer(PointerEventInput {
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            ..PointerEventInput::at(
                SID,
                fast,
                TimestampUs(100),
                InteractionEvent::PointerCancel,
                120.0,
                240.0,
            )
        });
        cancel_then_kbd.push_press(SID, fast, TimestampUs(150), 120.0, 240.0);
        surface.dispatch_events(cancel_then_kbd.as_validated());
        assert_eq!(
            surface.run_in_runtime(|| nav.current_route()),
            RegRoute::Details(7),
            "non-zero-coord keyboard/a11y Press (detail==0) after PointerCancel must activate"
        );

        // Mouse OnPointerDown at t=200 sets suppress_next_press=true; pop back, then non-zero-coord
        // keyboard Press (detail == 0) at t=250 (50us < 750ms) MUST activate!
        surface.run_in_runtime(|| nav.pop().unwrap());
        surface.reconcile(FrameId(2));
        let mut mdown = EventBatchBuf::new();
        mdown.push_pointer(PointerEventInput {
            pointer_id: 2,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            ..PointerEventInput::at(
                SID,
                fast,
                TimestampUs(200),
                InteractionEvent::PointerDown,
                120.0,
                240.0,
            )
        });
        surface.dispatch_events(mdown.as_validated());
        assert_eq!(surface.run_in_runtime(|| nav.current_route()), RegRoute::Details(7));

        surface.run_in_runtime(|| nav.pop().unwrap());
        surface.reconcile(FrameId(3));
        let mut kbd_press = EventBatchBuf::new();
        kbd_press.push_press(SID, fast, TimestampUs(250), 120.0, 240.0);
        surface.dispatch_events(kbd_press.as_validated());
        assert_eq!(
            surface.run_in_runtime(|| nav.current_route()),
            RegRoute::Details(7),
            "non-zero-coord keyboard/a11y Press (detail==0) after OnPointerDown must activate"
        );
    }

    // (b) KeepStack round-trip within 750ms: Link inside Home screen triggers mouse OnPointerDown
    //     at t=100 -> KeepStack hides Home (use_focus_effect synchronously clears suppress_next_press
    //     before RetainSet::hide suspends route_scope) -> pop() back to Home -> pointer Press
    //     (detail==1) at t=150 MUST activate instead of being swallowed!
    {
        let nav_slot = Rc::new(Cell::new(None));
        let nc = Rc::clone(&nav_slot);
        let mut surface = ReactiveSurface::new(SID, move || {
            let nc = Rc::clone(&nc);
            RouterProvider::new(RegRoute::Home, move |r| {
                nc.set(Some(use_router::<RegRoute>()));
                match r {
                    RegRoute::Home => Node::new().child(
                        Link::new(RegRoute::Details(8), Text("Go 8"))
                            .activation(LinkActivation::OnPointerDown)
                            .test_id("ks-home-lnk"),
                    ),
                    other => Node::new().child(Text(other.to_path())),
                }
            })
            .retention(RetentionPolicy::KeepStack { max_alive: 4 })
        });
        surface.reconcile(FrameId(1));
        let nav = nav_slot.get().unwrap();
        let home_lnk = surface.store().find_by_test_id("ks-home-lnk").unwrap();

        let mut down = EventBatchBuf::new();
        down.push_pointer(PointerEventInput {
            pointer_id: 3,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            ..PointerEventInput::at(
                SID,
                home_lnk,
                TimestampUs(100),
                InteractionEvent::PointerDown,
                20.0,
                20.0,
            )
        });
        surface.dispatch_events(down.as_validated());
        assert_eq!(surface.run_in_runtime(|| nav.current_route()), RegRoute::Details(8));
        // Reconcile suspends Home under KeepStack -> use_focus_effect cleanup runs synchronously!
        surface.reconcile(FrameId(2));

        // Immediately pop back to Home and fire pointer Press (detail == 1) within 50us (< 750ms)!
        surface.run_in_runtime(|| nav.pop().unwrap());
        surface.reconcile(FrameId(3));

        let mut ptr_press = EventBatchBuf::new();
        ptr_press.push_press_with_detail(SID, home_lnk, TimestampUs(150), 20.0, 20.0, 1);
        surface.dispatch_events(ptr_press.as_validated());
        assert_eq!(
            surface.run_in_runtime(|| nav.current_route()),
            RegRoute::Details(8),
            "KeepStack synchronous blur cleanup must clear suppress_next_press before route_scope suspends"
        );
    }
}
