//! Pass 1 adversarial review regression tests covering all 5 P0, 10 P1, and 6 P2 findings.

mod gestures;
mod history;
mod controls;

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
