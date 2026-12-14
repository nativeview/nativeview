//! Unified 3-state route retention (`Active`, `Suspended`, `Dehydrated`), `KeepStack`, `KeepTabs`,
//! edge-swipe underlay without double-mount, and `entry_id`-keyed `popstate` matching tests.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEventInput, PointerEventInput,
    ScrollEventInput, SurfaceId, TimestampUs,
};
use nativeview_reactive::{on_cleanup, Signal};
use nativeview_router::{
    use_router, use_tab_navigator, EdgeSwipeConfig, MemoryHistoryBackend, Navigator, Outlet,
    RetentionPolicy, Routable, RouterProvider, RouterState, TabNavigator, TabSpec, Tabs,
    WebHistoryAdapter,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, Display, Scroll, ScrollAxes, Visibility, Visual};
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, ReactiveSurface, ScrollProps, Text};

#[derive(Debug, Clone, PartialEq, Eq)]
enum R {
    Page(u32),
}

impl Routable for R {
    fn to_path(&self) -> String {
        match self {
            Self::Page(n) => format!("/page/{n}"),
        }
    }

    fn parse_path(path: &str, _query: &nativeview_router::QueryParams) -> Option<Self> {
        let rest = path.strip_prefix("/page/")?;
        Some(Self::Page(rest.parse().ok()?))
    }
}

fn find_scroll_nodes(store: &NodeStore) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if id != NodeId::ROOT && store.has::<Scroll>(id) {
            out.push(id);
        }
        for &c in store.children(id).iter().rev() {
            stack.push(c);
        }
    }
    out
}

#[test]
fn unmount_policy_dehydrates_and_rehydrates_signals_and_scroll_on_back_forward() {
    let nav_slot: Rc<RefCell<Option<Navigator<R>>>> = Rc::new(RefCell::new(None));
    let nav_cap = Rc::clone(&nav_slot);
    let last_counter: Rc<RefCell<Option<Signal<i32>>>> = Rc::new(RefCell::new(None));
    let counter_cap = Rc::clone(&last_counter);
    let disposes = Rc::new(Cell::new(0u32));
    let disposes_cap = Rc::clone(&disposes);

    let sid = SurfaceId::new(1, 0);
    let mut surface = ReactiveSurface::new(sid, move || {
        let nav_c = Rc::clone(&nav_cap);
        let cnt_c = Rc::clone(&counter_cap);
        let disp_c = Rc::clone(&disposes_cap);
        RouterProvider::new(R::Page(1), move |route| {
            *nav_c.borrow_mut() = Some(use_router::<R>());
            let count = Signal::new(0i32);
            *cnt_c.borrow_mut() = Some(count);
            let d = Rc::clone(&disp_c);
            on_cleanup(move || d.set(d.get() + 1));
            Node::new()
                .test_id(format!("page-{}", match route { R::Page(n) => n }))
                .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                .child(Text(move || format!("count={}", count.get())))
        })
        .retention(RetentionPolicy::Unmount)
    });
    let _ = surface.reconcile(FrameId(1));

    let nav = nav_slot.borrow().unwrap();
    // Mutate state & scroll on Page(1).
    surface.runtime().run(|| {
        last_counter.borrow().unwrap().set(42);
    });
    let sc1 = find_scroll_nodes(surface.store())[0];
    let mut batch = EventBatchBuf::new();
    batch.push_scroll(ScrollEventInput {
        surface: sid,
        node: sc1,
        timestamp: TimestampUs(10),
        x: 0.0,
        y: 360.0,
        content_width: 800.0,
        content_height: 2400.0,
    });
    surface.dispatch_events(batch.as_validated());

    // Push Page(2) -> Page(1) disposes and dehydrates.
    surface.runtime().run(|| {
        nav.push(R::Page(2)).unwrap();
    });
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(disposes.get(), 1);
    assert_eq!(surface.runtime().run(|| last_counter.borrow().unwrap().get()), 0);

    // Pop back to Page(1) -> Page(1) rehydrates both Signal(42) and Scroll(360.0).
    surface.runtime().run(|| {
        nav.pop().unwrap();
    });
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(surface.runtime().run(|| last_counter.borrow().unwrap().get()), 42);
    let sc_back = find_scroll_nodes(surface.store())[0];
    let row = surface.store().try_row::<Scroll>(sc_back).unwrap();
    assert_eq!(row.requested_scroll_y(), Some(360.0));
    assert_eq!(row.requested_scroll_seq(), 1);
}

#[test]
fn keep_stack_suspends_without_display_none_evicts_lru_and_rehydrates() {
    let nav_slot: Rc<RefCell<Option<Navigator<R>>>> = Rc::new(RefCell::new(None));
    let nav_cap = Rc::clone(&nav_slot);
    let mounts = Rc::new(Cell::new(0u32));
    let mounts_cap = Rc::clone(&mounts);
    let disposes = Rc::new(Cell::new(0u32));
    let disposes_cap = Rc::clone(&disposes);
    let page1_sig: Rc<RefCell<Option<Signal<i32>>>> = Rc::new(RefCell::new(None));
    let page1_cap = Rc::clone(&page1_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let nav_c = Rc::clone(&nav_cap);
        let m_c = Rc::clone(&mounts_cap);
        let d_c = Rc::clone(&disposes_cap);
        let p1_c = Rc::clone(&page1_cap);
        RouterProvider::new(R::Page(1), move |route| {
            *nav_c.borrow_mut() = Some(use_router::<R>());
            m_c.set(m_c.get() + 1);
            let val = Signal::new(0i32);
            if *route == R::Page(1) {
                *p1_c.borrow_mut() = Some(val);
            }
            let d = Rc::clone(&d_c);
            on_cleanup(move || d.set(d.get() + 1));
            Node::new()
                .test_id(format!("page-{}", match route { R::Page(n) => n }))
                .child(Text(format!("{route:?}")))
        })
        .retention(RetentionPolicy::KeepStack { max_alive: 2 })
    });
    let _ = surface.reconcile(FrameId(1));

    let nav = nav_slot.borrow().unwrap();
    surface.runtime().run(|| {
        page1_sig.borrow().unwrap().set(77);
        nav.push(R::Page(2)).unwrap();
    });
    let _ = surface.reconcile(FrameId(2));

    // Page(1) stays mounted (Suspended), never disposed, never display: none.
    assert_eq!(disposes.get(), 0);
    let p1_node = surface.store().find_by_test_id("page-1").expect("page-1 suspended");
    let p1_wrapper = surface.store().parent(p1_node).expect("wrapper");
    let vis = surface.store().try_row::<Visual>(p1_wrapper).unwrap();
    assert_eq!(vis.visibility(), Visibility::Hidden);
    assert_ne!(
        surface
            .store()
            .try_row::<nativeview_tables::tables::Layout>(p1_wrapper)
            .map(|l| l.display()),
        Some(Display::None)
    );
    let a11y = surface.store().try_row::<Accessibility>(p1_wrapper).unwrap();
    assert!(a11y.hidden());

    // Push Page(3) -> max_alive = 2 evicts LRU Page(1) into Dehydrated snapshot.
    surface.runtime().run(|| {
        nav.push(R::Page(3)).unwrap();
    });
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(disposes.get(), 1);
    assert!(surface.store().find_by_test_id("page-1").is_none());

    // Pop to Page(2) -> instant resume (0 remount!).
    let mounts_before_pop2 = mounts.get();
    surface.runtime().run(|| {
        nav.pop().unwrap();
    });
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(mounts.get(), mounts_before_pop2, "Suspended Page(2) must not remount");

    // Pop to Page(1) -> remounts from Dehydrated snapshot with Signal(77) restored!
    surface.runtime().run(|| {
        nav.pop().unwrap();
    });
    let _ = surface.reconcile(FrameId(5));
    assert_eq!(surface.runtime().run(|| page1_sig.borrow().unwrap().get()), 77);
}

#[test]
fn edge_swipe_reveals_suspended_previous_screen_without_double_mount() {
    let mounts_home = Rc::new(Cell::new(0u32));
    let mh = Rc::clone(&mounts_home);
    let nav_slot: Rc<RefCell<Option<Navigator<R>>>> = Rc::new(RefCell::new(None));
    let nav_cap = Rc::clone(&nav_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let mh_c = Rc::clone(&mh);
        let nc = Rc::clone(&nav_cap);
        RouterProvider::new(R::Page(1), move |route| {
            *nc.borrow_mut() = Some(use_router::<R>());
            if *route == R::Page(1) {
                mh_c.set(mh_c.get() + 1);
            }
            Node::new()
                .test_id(format!("page-{}", match route { R::Page(n) => n }))
                .child(Text(format!("{route:?}")))
        })
        .retention(RetentionPolicy::KeepStack { max_alive: 4 })
        .with_edge_swipe_back(EdgeSwipeConfig::default())
        .child(Outlet::new())
    });
    let _ = surface.reconcile(FrameId(1));
    assert_eq!(mounts_home.get(), 1);

    let nav = nav_slot.borrow().unwrap();
    surface.runtime().run(|| {
        nav.push(R::Page(2)).unwrap();
    });
    let _ = surface.reconcile(FrameId(2));

    // Find edge-swipe container node (has PointerDown listener).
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
        .expect("outlet container");

    let mut layout_ev = EventBatchBuf::new();
    layout_ev.push_layout(LayoutEventInput {
        surface: SurfaceId::new(1, 0),
        node: outlet_node,
        timestamp: TimestampUs(1),
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 800.0,
    });
    surface.dispatch_events(layout_ev.as_validated());

    // Start edge swipe: Page(1) becomes Visible underlay WITHOUT remounting!
    let mut swipe_ev = EventBatchBuf::new();
    swipe_ev.push_pointer(PointerEventInput {
        pointer_id: 0,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(
            SurfaceId::new(1, 0),
            outlet_node,
            TimestampUs(10_000),
            InteractionEvent::PointerDown,
            10.0,
            200.0,
        )
    });
    swipe_ev.push_pointer(PointerEventInput {
        pointer_id: 0,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(
            SurfaceId::new(1, 0),
            outlet_node,
            TimestampUs(40_000),
            InteractionEvent::PointerMove,
            180.0,
            202.0,
        )
    });
    surface.dispatch_events(swipe_ev.as_validated());
    let _ = surface.reconcile(FrameId(3));

    assert_eq!(mounts_home.get(), 1, "edge-swipe must reuse Suspended Page(1) without double-mount");
    let p1_node = surface.store().find_by_test_id("page-1").expect("page-1");
    let p1_wrapper = surface.store().parent(p1_node).expect("wrapper");
    let vis = surface.store().try_row::<Visual>(p1_wrapper).unwrap();
    assert_eq!(vis.visibility(), Visibility::Visible);
}

#[test]
fn keep_tabs_default_preserves_mounted_tabs_across_switches() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum TabKey {
        A,
        B,
    }

    let tab_nav_slot: Rc<RefCell<Option<TabNavigator<TabKey, R>>>> = Rc::new(RefCell::new(None));
    let tn_cap = Rc::clone(&tab_nav_slot);
    let mounts_a = Rc::new(Cell::new(0u32));
    let ma = Rc::clone(&mounts_a);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let tn_c = Rc::clone(&tn_cap);
        let ma_c = Rc::clone(&ma);
        Tabs::new(
            vec![
                TabSpec::new(TabKey::A, "a", R::Page(1)),
                TabSpec::new(TabKey::B, "b", R::Page(2)),
            ],
            TabKey::A,
            move |route| {
                *tn_c.borrow_mut() = Some(use_tab_navigator::<TabKey, R>());
                if *route == R::Page(1) {
                    ma_c.set(ma_c.get() + 1);
                }
                Node::new().child(Text(format!("{route:?}")))
            },
        )
    });
    let _ = surface.reconcile(FrameId(1));
    assert_eq!(mounts_a.get(), 1);

    let tab_nav = tab_nav_slot.borrow().unwrap();
    surface.runtime().run(|| {
        tab_nav.switch_tab_by_index(1).unwrap();
    });
    let _ = surface.reconcile(FrameId(2));
    surface.runtime().run(|| {
        tab_nav.switch_tab_by_index(0).unwrap();
    });
    let _ = surface.reconcile(FrameId(3));

    assert_eq!(mounts_a.get(), 1, "KeepTabs must keep tab A mounted as Suspended across tab switch");
}

#[test]
fn popstate_matches_exact_entry_id_when_same_url_visited_twice() {
    let mut router = RouterState::new(R::Page(1));
    let mut adapter = WebHistoryAdapter::new("", MemoryHistoryBackend::new("/page/1"));
    assert_eq!(adapter.apply_initial_route(&mut router), Some(R::Page(1)));
    let first_visit_id = router.current().entry_id;

    let tr2 = router.push(R::Page(2)).unwrap();
    assert!(adapter.sync_transition(&tr2));

    let tr3 = router.push(R::Page(1)).unwrap();
    assert!(adapter.sync_transition(&tr3));
    let second_visit_id = tr3.entry_id;
    assert_ne!(first_visit_id, second_visit_id);

    // Jump directly back 2 steps in browser history to the FIRST visit of `/page/1`.
    adapter.backend_mut().go(-2);
    assert_eq!(adapter.handle_popstate(&mut router), Some(R::Page(1)));
    assert_eq!(
        router.current().entry_id,
        first_visit_id,
        "popstate must match exact entry_id even when URL matches current route"
    );
    assert_eq!(router.cursor(), 0);

    // Jump forward 2 steps to the SECOND visit of `/page/1`.
    adapter.backend_mut().go(2);
    assert_eq!(adapter.handle_popstate(&mut router), Some(R::Page(1)));
    assert_eq!(router.current().entry_id, second_visit_id);
    assert_eq!(router.cursor(), 2);
}

#[test]
fn unmount_rehydrates_scroll_and_signal_nested_inside_show_and_match() {
    use nativeview_view::{Match, Show};

    let nav_slot: Rc<RefCell<Option<Navigator<R>>>> = Rc::new(RefCell::new(None));
    let nav_cap = Rc::clone(&nav_slot);
    let inner_sig: Rc<RefCell<Option<Signal<u32>>>> = Rc::new(RefCell::new(None));
    let sig_cap = Rc::clone(&inner_sig);

    let sid = SurfaceId::new(1, 0);
    let mut surface = ReactiveSurface::new(sid, move || {
        let nav_c = Rc::clone(&nav_cap);
        let sig_c = Rc::clone(&sig_cap);
        RouterProvider::new(R::Page(1), move |route| {
            *nav_c.borrow_mut() = Some(use_router::<R>());
            let page_num = match *route {
                R::Page(n) => n,
            };
            let visible = Signal::new(true);
            let mode = Signal::new(page_num);
            let sig_c2 = Rc::clone(&sig_c);
            // Nest `ScrollProps` + `Signal<u32>` inside both `Show` and `Match` (which mount their
            // initial branches via deferred effects inside the active `RetainedOutlet` flush).
            Show::new(visible, move || {
                let sig_c3 = Rc::clone(&sig_c2);
                Match::new(mode, move |&n: &u32| {
                    let local_count = Signal::new(0u32);
                    if n == 1 {
                        *sig_c3.borrow_mut() = Some(local_count);
                    }
                    Node::new()
                        .test_id(format!("nested-page-{n}"))
                        .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                        .child(Text(move || format!("nested={}", local_count.get())))
                })
            })
        })
        .retention(RetentionPolicy::Unmount)
    });
    let _ = surface.reconcile(FrameId(1));

    let nav = nav_slot.borrow().unwrap();
    surface.runtime().run(|| {
        inner_sig.borrow().expect("nested signal").set(99);
    });
    let sc1 = find_scroll_nodes(surface.store())[0];
    let mut batch = EventBatchBuf::new();
    batch.push_scroll(ScrollEventInput {
        surface: sid,
        node: sc1,
        timestamp: TimestampUs(10),
        x: 0.0,
        y: 512.0,
        content_width: 800.0,
        content_height: 3000.0,
    });
    surface.dispatch_events(batch.as_validated());

    // Push Page(2) -> dehydrates Page(1) including nested `Show`/`Match` subtree.
    surface.runtime().run(|| {
        nav.push(R::Page(2)).unwrap();
    });
    let _ = surface.reconcile(FrameId(2));

    // Pop back to Page(1) -> deferred `Show` and `Match` effects hydrate both `Signal<u32>` and `ScrollProps`.
    surface.runtime().run(|| {
        nav.pop().unwrap();
    });
    let _ = surface.reconcile(FrameId(3));

    assert_eq!(
        surface.runtime().run(|| inner_sig.borrow().unwrap().get()),
        99,
        "Signal nested inside Show+Match must hydrate on Back"
    );
    let sc_back = find_scroll_nodes(surface.store())[0];
    let row = surface.store().try_row::<Scroll>(sc_back).unwrap();
    assert_eq!(
        row.requested_scroll_y(),
        Some(512.0),
        "ScrollProps nested inside Show+Match must restore scroll_y on Back"
    );
    assert_eq!(row.requested_scroll_seq(), 1);
}
