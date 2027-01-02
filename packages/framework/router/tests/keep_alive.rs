//! Integration tests for the router's retained outlet: `RetentionPolicy::KeepAlive`,
//! `Routable::keep_alive()` hints, `ScrollProps` `on_activate` scroll restoration, and
//! `display: none` hiding of retained routes.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_router::{use_router, Navigator, QueryParams, RetentionPolicy, Routable, RouterProvider};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, DebugId, Display, Layout, Scroll, ScrollAxes};
use nativeview_tables::TestIdExt;
use nativeview_view::{KeepAlive, Node, Portal, PortalKey, PortalTarget, ReactiveSurface, RetainPolicy, ScrollProps, Text};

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

#[derive(Debug, Clone, PartialEq, Eq)]
enum DemoRoute {
    Pinned,
    Normal(u32),
    Ephemeral,
}

impl Routable for DemoRoute {
    fn to_path(&self) -> String {
        match self {
            Self::Pinned => "/pinned".into(),
            Self::Normal(n) => format!("/normal/{n}"),
            Self::Ephemeral => "/ephemeral".into(),
        }
    }

    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        if path == "/pinned" {
            Some(Self::Pinned)
        } else if path == "/ephemeral" {
            Some(Self::Ephemeral)
        } else {
            let n = path.strip_prefix("/normal/")?.parse().ok()?;
            Some(Self::Normal(n))
        }
    }

    fn keep_alive(&self) -> KeepAlive {
        match self {
            Self::Pinned => KeepAlive::Pin,
            Self::Normal(_) => KeepAlive::Inherit,
            Self::Ephemeral => KeepAlive::Unmount,
        }
    }
}

fn mount_demo_router(
    sid: SurfaceId,
    policy: RetentionPolicy,
) -> (ReactiveSurface, Rc<RefCell<Option<Navigator<DemoRoute>>>>) {
    let nav_slot: Rc<RefCell<Option<Navigator<DemoRoute>>>> = Rc::new(RefCell::new(None));
    let nav_cap = Rc::clone(&nav_slot);
    let surface = ReactiveSurface::new(sid, move || {
        let nav_c = Rc::clone(&nav_cap);
        RouterProvider::new(DemoRoute::Normal(1), move |route| {
            *nav_c.borrow_mut() = Some(use_router::<DemoRoute>());
            let id = match route {
                DemoRoute::Pinned => "route-pinned".into(),
                DemoRoute::Normal(n) => format!("route-normal-{n}"),
                DemoRoute::Ephemeral => "route-ephemeral".into(),
            };
            Node::new()
                .test_id(id)
                .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                .child(Text(format!("{route:?}")))
        })
        .retention(policy)
    });
    (surface, nav_slot)
}

/// The wrapper node a retained outlet mounts around the route view with `test_id`.
fn route_wrapper(surface: &ReactiveSurface, test_id: &str) -> NodeId {
    let route = surface.store().find_by_test_id(test_id).expect("route mounted");
    surface.store().parent(route).expect("route wrapper")
}

#[test]
fn retained_outlet_scroll_restore_on_reactivate_and_routable_keep_alive_hints() {
    let sid = SurfaceId::new(12, 0);
    let (mut surface, nav_slot) =
        mount_demo_router(sid, RetentionPolicy::KeepAlive(RetainPolicy::new(3)));
    surface.reconcile(FrameId(1));

    // Scroll Normal(1) to y=420.
    let sc1 = find_scroll_nodes(surface.store())[0];
    let mut batch = EventBatchBuf::new();
    batch.push_scroll(ScrollEventInput {
        surface: sid,
        node: sc1,
        timestamp: TimestampUs(100),
        x: 0.0,
        y: 420.0,
        content_width: 800.0,
        content_height: 3000.0,
    });
    surface.dispatch_events(batch.as_validated());

    let nav = nav_slot.borrow().unwrap();
    // Push Ephemeral -> Normal(1) is retained behind `display: none` + `aria-hidden`.
    surface.run_in_runtime(|| nav.push(DemoRoute::Ephemeral).unwrap());
    surface.reconcile(FrameId(2));
    let normal_wrapper = route_wrapper(&surface, "route-normal-1");
    assert_eq!(
        surface.store().try_row::<Layout>(normal_wrapper).map(|l| l.display()),
        Some(Display::None)
    );
    assert!(surface.store().try_row::<Accessibility>(normal_wrapper).unwrap().hidden());
    assert!(surface.store().find_by_test_id("route-ephemeral").is_some());

    // Push Pinned -> Ephemeral has `KeepAlive::Unmount` so it unmounts immediately.
    surface.run_in_runtime(|| nav.push(DemoRoute::Pinned).unwrap());
    surface.reconcile(FrameId(3));
    assert!(
        surface.store().find_by_test_id("route-ephemeral").is_none(),
        "KeepAlive::Unmount must dispose immediately on leave"
    );

    // Back to Normal(1): reactivates the same nodes and restores scroll y=420.
    surface.run_in_runtime(|| {
        nav.pop().unwrap();
        nav.pop().unwrap();
    });
    surface.reconcile(FrameId(4));
    assert_eq!(route_wrapper(&surface, "route-normal-1"), normal_wrapper);
    assert_eq!(
        surface.store().try_row::<Layout>(normal_wrapper).map(|l| l.display()),
        Some(Display::Flex)
    );
    let sc_row = surface.store().try_row::<Scroll>(sc1).unwrap();
    assert_eq!(sc_row.requested_scroll_y(), Some(420.0));
    assert!(sc_row.requested_scroll_seq() >= 1);
}

#[test]
fn keep_stack_bounds_mounted_entries_and_pin_survives_eviction() {
    let (mut surface, nav_slot) =
        mount_demo_router(SurfaceId::new(14, 0), RetentionPolicy::KeepStack { max_alive: 2 });
    surface.reconcile(FrameId(1));
    let nav = nav_slot.borrow().unwrap();

    surface.run_in_runtime(|| nav.push(DemoRoute::Pinned).unwrap());
    surface.reconcile(FrameId(2));
    for n in 2..5u32 {
        surface.run_in_runtime(|| nav.push(DemoRoute::Normal(n)).unwrap());
        surface.reconcile(FrameId(u64::from(n) + 1));
    }
    // `max_alive: 2` keeps the active entry plus one unpinned hidden entry; Pinned is exempt.
    let store = surface.store();
    assert!(store.find_by_test_id("route-pinned").is_some(), "pinned entry stays mounted");
    assert!(store.find_by_test_id("route-normal-4").is_some(), "active entry");
    assert!(store.find_by_test_id("route-normal-3").is_some(), "most recent hidden entry");
    assert!(store.find_by_test_id("route-normal-2").is_none(), "older entries are evicted");
    assert!(store.find_by_test_id("route-normal-1").is_none(), "older entries are evicted");
}

#[test]
fn unmount_policy_keeps_only_the_active_route() {
    let (mut surface, nav_slot) = mount_demo_router(SurfaceId::new(15, 0), RetentionPolicy::Unmount);
    surface.reconcile(FrameId(1));
    let nav = nav_slot.borrow().unwrap();
    surface.run_in_runtime(|| nav.push(DemoRoute::Normal(2)).unwrap());
    surface.reconcile(FrameId(2));
    assert!(surface.store().find_by_test_id("route-normal-1").is_none());
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(3));
    assert!(surface.store().find_by_test_id("route-normal-1").is_some());
    assert!(surface.store().find_by_test_id("route-normal-2").is_none());
}

#[test]
fn hidden_tabs_pause_or_keep_effects_and_evict_in_recency_order() {
    use nativeview_abi::MemoryPressureLevel;
    use nativeview_reactive::{create_effect, on_cleanup, Signal};
    use nativeview_router::{use_tab_navigator, TabSpec, Tabs};
    use std::cell::Cell;

    for policy in [RetentionPolicy::Pause, RetentionPolicy::Keep, RetentionPolicy::Unmount] {
        let handle = Rc::new(Cell::new(None));
        let capture = handle.clone();
        let runs = Rc::new(Cell::new(0));
        let effects = runs.clone();
        let drops = Rc::new(RefCell::new(Vec::new()));
        let disposed = drops.clone();
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let input = Signal::new(0u32);
            let capture = capture.clone();
            let effects = effects.clone();
            let disposed = disposed.clone();
            Tabs::new(
                (0..3u32).map(|key| TabSpec::new(key, key.to_string(), DemoRoute::Normal(key))).collect(),
                0,
                move |route| {
                    let DemoRoute::Normal(key) = *route else { unreachable!() };
                    capture.set(Some((use_tab_navigator::<u32, DemoRoute>(), input)));
                    let disposed = disposed.clone();
                    on_cleanup(move || disposed.borrow_mut().push(key));
                    if key == 0 {
                        let effects = effects.clone();
                        create_effect(move || {
                            let _ = input.get();
                            effects.set(effects.get() + 1);
                        });
                    }
                    Node::new().test_id(format!("tab-{key}"))
                },
            ).retention(policy)
        });
        surface.reconcile(FrameId(1));
        let (tabs, input) = handle.get().unwrap();
        let first = surface.store().find_by_test_id("tab-0").unwrap();
        let select = |surface: &mut ReactiveSurface, key, frame| {
            surface.run_in_runtime(|| tabs.select_tab(key).unwrap());
            surface.reconcile(FrameId(frame));
        };
        select(&mut surface, 1, 2);
        for n in 3..=4 {
            surface.run_in_runtime(|| input.set(n));
            surface.reconcile(FrameId(u64::from(n)));
        }
        assert_eq!(runs.get(), if policy == RetentionPolicy::Keep { 3 } else { 1 });
        if policy == RetentionPolicy::Unmount {
            assert_eq!(*drops.borrow(), [0]);
            assert!(!surface.store().is_live(first));
            drop(surface);
            assert_eq!(*drops.borrow(), [0, 1]);
            continue;
        }
        select(&mut surface, 0, 5);
        assert_eq!(surface.store().find_by_test_id("tab-0"), Some(first));
        assert_eq!(runs.get(), if policy == RetentionPolicy::Keep { 3 } else { 2 });
        select(&mut surface, 2, 6);
        surface.notify_memory_pressure(MemoryPressureLevel::Moderate);
        surface.reconcile(FrameId(7));
        assert_eq!(*drops.borrow(), [1]);
        assert!(surface.store().is_live(first));
        surface.notify_memory_pressure(MemoryPressureLevel::Critical);
        surface.reconcile(FrameId(8));
        assert_eq!(*drops.borrow(), [1, 0]);
        assert!(surface.store().find_by_test_id("tab-2").is_some());
        drop(surface);
        assert_eq!(*drops.borrow(), [1, 0, 2]);
    }
}

/// Every route tells a bar outside of the outlet its status, and offers a place to a player that outlives it.
#[test]
fn a_hidden_route_neither_tells_its_status_nor_keeps_what_moves_with_the_route() {
    const STATUS: PortalKey = PortalKey::new("status");
    const PLAYER: PortalKey = PortalKey::new("player");
    let nav: Rc<RefCell<Option<Navigator<DemoRoute>>>> = Rc::new(RefCell::new(None));
    let kept = Rc::clone(&nav);
    let mut surface = ReactiveSurface::new(SurfaceId::new(77, 0), move || {
        let outlet = RouterProvider::new(DemoRoute::Normal(1), move |route| {
            *kept.borrow_mut() = Some(use_router::<DemoRoute>());
            let path = route.to_path();
            Node::new()
                .child(Node::new().test_id(format!("place{path}")).child(PortalTarget::new(PLAYER)))
                .child(Portal::new(STATUS, Node::new().test_id(path)))
        })
        .retention(RetentionPolicy::KeepAlive(RetainPolicy::new(3)));
        Node::new()
            .child(outlet)
            .child(Node::new().test_id("bar").child(PortalTarget::new(STATUS)))
            .child(Portal::new(PLAYER, Node::new().test_id("player")))
    });
    surface.reconcile(FrameId(1));
    let check = |surface: &ReactiveSurface, path: &str| {
        let store = surface.store();
        let bar = store.find_by_test_id("bar").expect("bar");
        let shown: Vec<_> = store.children(bar).iter().map(|&id| store.row::<DebugId>(id).test_id().to_owned()).collect();
        assert_eq!(shown, [path]);
        let player = store.find_by_test_id("player").expect("player");
        assert_eq!(store.parent(player), store.find_by_test_id(&format!("place{path}")), "at {path}");
    };
    check(&surface, "/normal/1");
    let nav = nav.borrow().expect("router");
    for (frame, number) in [(2, Some(2)), (4, Some(3)), (6, None), (8, None), (10, Some(4))] {
        surface.run_in_runtime(|| match number {
            Some(number) => nav.push(DemoRoute::Normal(number)).map(drop).unwrap(),
            None => nav.pop().map(drop).unwrap(),
        });
        surface.reconcile(FrameId(frame));
        check(&surface, ["/normal/2", "/normal/3", "/normal/2", "/normal/1", "/normal/4"][frame as usize / 2 - 1]);
    }
}
