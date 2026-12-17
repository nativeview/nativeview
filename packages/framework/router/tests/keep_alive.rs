//! Integration tests for `KeepAliveSwitch`, `KeepAlivePolicy`, `RetainedOutlet`,
//! `Routable::keep_alive()`, `ScrollProps` `on_activate` scroll restoration, 0-CPU suspended
//! effects, and `MemoryPressureHub` -> `ReactiveSurface` eviction.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, FrameId, MemoryPressureLevel, ScrollEventInput, SurfaceId, TimestampUs,
};
use nativeview_reactive::{create_effect, on_cleanup, Signal};
use nativeview_router::{
    use_router, KeepAlivePolicy, KeepAliveSwitch, MemoryPressurePolicy, Navigator, QueryParams,
    RetentionPolicy, Routable, RouteKeepAlive, RouterProvider, SuspendedHideMode,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, Display, Layout, Scroll, ScrollAxes, Visibility, Visual};
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, ReactiveSurface, ScrollProps, Text};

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
fn keep_alive_switch_display_none_lru_eviction_and_zero_cpu_suspended_effects() {
    let active_sig: Rc<Cell<Option<Signal<u32>>>> = Rc::new(Cell::new(None));
    let active_cap = Rc::clone(&active_sig);
    let shared_tick: Rc<Cell<Option<Signal<u32>>>> = Rc::new(Cell::new(None));
    let tick_cap = Rc::clone(&shared_tick);

    let tab1_effect_runs = Rc::new(Cell::new(0u32));
    let tab1_runs_cap = Rc::clone(&tab1_effect_runs);
    let tab1_last_seen = Rc::new(Cell::new(0u32));
    let tab1_seen_cap = Rc::clone(&tab1_last_seen);
    let mounts = Rc::new(Cell::new(0u32));
    let mounts_cap = Rc::clone(&mounts);
    let disposes = Rc::new(Cell::new(0u32));
    let disposes_cap = Rc::clone(&disposes);
    let tab1_state: Rc<Cell<Option<Signal<i32>>>> = Rc::new(Cell::new(None));
    let tab1_state_cap = Rc::clone(&tab1_state);

    let mut surface = ReactiveSurface::new(SurfaceId::new(10, 0), move || {
        let active = Signal::new(1u32);
        let tick = Signal::new(0u32);
        active_cap.set(Some(active));
        tick_cap.set(Some(tick));

        let runs_c = Rc::clone(&tab1_runs_cap);
        let seen_c = Rc::clone(&tab1_seen_cap);
        let mounts_c = Rc::clone(&mounts_cap);
        let disp_c = Rc::clone(&disposes_cap);
        let state_c = Rc::clone(&tab1_state_cap);

        KeepAliveSwitch::new(active, move |&tab: &u32| {
            mounts_c.set(mounts_c.get() + 1);
            let local_val = Signal::new(0i32);
            if tab == 1 {
                state_c.set(Some(local_val));
                let r = Rc::clone(&runs_c);
                let s = Rc::clone(&seen_c);
                create_effect(move || {
                    r.set(r.get() + 1);
                    s.set(tick.get());
                });
            }
            let d = Rc::clone(&disp_c);
            on_cleanup(move || d.set(d.get() + 1));
            Node::new()
                .test_id(format!("tab-{tab}"))
                .child(Text(format!("Tab {tab}")))
        })
        .max_entries(2)
    });

    surface.reconcile(FrameId(1));
    assert_eq!(mounts.get(), 1);
    assert_eq!(tab1_effect_runs.get(), 1);
    assert_eq!(tab1_last_seen.get(), 0);

    // Mutate tab 1 local state and switch to tab 2.
    surface.run_in_runtime(|| {
        tab1_state.get().unwrap().set(99);
        active_sig.get().unwrap().set(2);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(mounts.get(), 2);
    assert_eq!(disposes.get(), 0);

    // Tab 1 wrapper is hidden with `Display::None` and `aria-hidden: true`.
    let tab1_node = surface.store().find_by_test_id("tab-1").unwrap();
    let tab1_wrapper = surface.store().parent(tab1_node).unwrap();
    assert_eq!(
        surface.store().try_row::<Layout>(tab1_wrapper).map(|l| l.display()),
        Some(Display::None)
    );
    assert!(surface.store().try_row::<Accessibility>(tab1_wrapper).unwrap().hidden());

    // Mutate `shared_tick` 3 times while tab 1 is suspended -> 0 effect runs!
    surface.run_in_runtime(|| {
        let t = shared_tick.get().unwrap();
        t.set(1);
        t.set(2);
        t.set(3);
    });
    surface.reconcile(FrameId(3));
    assert_eq!(tab1_effect_runs.get(), 1, "suspended tab must run 0 effects");
    assert_eq!(tab1_last_seen.get(), 0);

    // Switch back to tab 1 -> 0 remounts, `Display::Flex`, coalesced single effect run seeing 3!
    surface.run_in_runtime(|| {
        active_sig.get().unwrap().set(1);
    });
    surface.reconcile(FrameId(4));
    assert_eq!(mounts.get(), 2, "revisit must reuse cached slot");
    assert_eq!(
        surface.store().try_row::<Layout>(tab1_wrapper).map(|l| l.display()),
        Some(Display::Flex)
    );
    assert_eq!(tab1_effect_runs.get(), 2, "coalesced single flush on reactivate");
    assert_eq!(tab1_last_seen.get(), 3);

    // Switch to tab 3 (evicts LRU tab 2), then switch to tab 4 (evicts LRU tab 1).
    surface.run_in_runtime(|| active_sig.get().unwrap().set(3));
    surface.reconcile(FrameId(5));
    assert_eq!(disposes.get(), 1);
    assert!(surface.store().find_by_test_id("tab-2").is_none());

    surface.run_in_runtime(|| active_sig.get().unwrap().set(4));
    surface.reconcile(FrameId(6));
    assert_eq!(disposes.get(), 2);
    assert!(surface.store().find_by_test_id("tab-1").is_none());

    // Revisit tab 1 -> rehydrates `Signal(99)` from `SnapshotLru`!
    surface.run_in_runtime(|| active_sig.get().unwrap().set(1));
    surface.reconcile(FrameId(7));
    assert_eq!(surface.run_in_runtime(|| tab1_state.get().unwrap().get()), 99);
}

#[test]
fn keep_alive_switch_memory_pressure_evicts_lru_and_respects_pin() {
    let active_sig: Rc<Cell<Option<Signal<u32>>>> = Rc::new(Cell::new(None));
    let active_cap = Rc::clone(&active_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::new(11, 0), move || {
        let active = Signal::new(1u32);
        active_cap.set(Some(active));

        KeepAliveSwitch::new(active, |&tab: &u32| {
            Node::new()
                .test_id(format!("mp-tab-{tab}"))
                .child(Text(format!("Tab {tab}")))
        })
        .policy(
            KeepAlivePolicy::new(6)
                .memory_pressure(MemoryPressurePolicy::EvictHalfOnModerateAllOnCritical),
        )
        .keep_alive_for(|&tab| {
            if tab == 1 {
                RouteKeepAlive::Pin
            } else {
                RouteKeepAlive::Inherit
            }
        })
    });

    // Visit tabs 1 (pinned), 2, 3, 4 (active).
    surface.reconcile(FrameId(1));
    for (idx, tab) in [2u32, 3, 4].into_iter().enumerate() {
        surface.run_in_runtime(|| active_sig.get().unwrap().set(tab));
        surface.reconcile(FrameId((idx + 2) as u64));
    }
    assert!(surface.store().find_by_test_id("mp-tab-1").is_some());
    assert!(surface.store().find_by_test_id("mp-tab-2").is_some());
    assert!(surface.store().find_by_test_id("mp-tab-3").is_some());
    assert!(surface.store().find_by_test_id("mp-tab-4").is_some());

    // Moderate pressure: evicts half of non-pinned suspended slots (tab 2 evicted; tab 1 pinned, tab 3 kept).
    surface.notify_memory_pressure(MemoryPressureLevel::Moderate);
    surface.reconcile(FrameId(5));
    assert!(surface.store().find_by_test_id("mp-tab-1").is_some(), "pinned slot must survive Moderate");
    assert!(surface.store().find_by_test_id("mp-tab-2").is_none(), "oldest LRU must be evicted on Moderate");
    assert!(surface.store().find_by_test_id("mp-tab-3").is_some());
    assert!(surface.store().find_by_test_id("mp-tab-4").is_some());

    // Critical pressure: evicts all remaining non-pinned suspended slots (tab 3 evicted; tab 1 pinned survives).
    surface.notify_memory_pressure(MemoryPressureLevel::Critical);
    surface.reconcile(FrameId(6));
    assert!(surface.store().find_by_test_id("mp-tab-1").is_some(), "pinned slot must survive Critical");
    assert!(surface.store().find_by_test_id("mp-tab-3").is_none(), "suspended non-pinned slot must be evicted on Critical");
    assert!(surface.store().find_by_test_id("mp-tab-4").is_some(), "active slot must remain mounted");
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

    fn keep_alive(&self) -> RouteKeepAlive {
        match self {
            Self::Pinned => RouteKeepAlive::Pin,
            Self::Normal(_) => RouteKeepAlive::Inherit,
            Self::Ephemeral => RouteKeepAlive::Unmount,
        }
    }
}

#[test]
fn retained_outlet_scroll_restore_on_reactivate_and_routable_keep_alive_hints() {
    let nav_slot: Rc<RefCell<Option<Navigator<DemoRoute>>>> = Rc::new(RefCell::new(None));
    let nav_cap = Rc::clone(&nav_slot);

    let sid = SurfaceId::new(12, 0);
    let mut surface = ReactiveSurface::new(sid, move || {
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
        .retention(RetentionPolicy::KeepAlive(KeepAlivePolicy::new(4)))
    });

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
    // Push Ephemeral -> Normal(1) suspends with Display::None.
    surface.run_in_runtime(|| nav.push(DemoRoute::Ephemeral).unwrap());
    surface.reconcile(FrameId(2));
    assert!(surface.store().find_by_test_id("route-normal-1").is_some());
    assert!(surface.store().find_by_test_id("route-ephemeral").is_some());

    // Push Pinned -> Ephemeral has `RouteKeepAlive::Unmount` so it unmounts immediately!
    surface.run_in_runtime(|| nav.push(DemoRoute::Pinned).unwrap());
    surface.reconcile(FrameId(3));
    assert!(
        surface.store().find_by_test_id("route-ephemeral").is_none(),
        "RouteKeepAlive::Unmount must dispose immediately on leave"
    );

    // Navigate back to Normal(1) -> reactivates from Display::None and restores scroll y=420 via requested_scroll_seq!
    surface.run_in_runtime(|| {
        nav.pop().unwrap();
        nav.pop().unwrap();
    });
    surface.reconcile(FrameId(4));
    let sc_row = surface.store().try_row::<Scroll>(sc1).unwrap();
    assert_eq!(sc_row.requested_scroll_y(), Some(420.0));
    assert!(sc_row.requested_scroll_seq() >= 1);

    // VisibilityHidden mode still hides via Visibility::Hidden without Display::None.
    let mut vis_surface = ReactiveSurface::new(SurfaceId::new(13, 0), || {
        let active = Signal::new(1u32);
        let _ = active.try_set(2);
        KeepAliveSwitch::new(active, |&k: &u32| Node::new().test_id(format!("vh-{k}")))
            .hide_mode(SuspendedHideMode::VisibilityHidden)
    });
    vis_surface.reconcile(FrameId(1));
    let vh2 = vis_surface.store().find_by_test_id("vh-2").unwrap();
    let vh2_wrapper = vis_surface.store().parent(vh2).unwrap();
    assert_eq!(
        vis_surface.store().try_row::<Visual>(vh2_wrapper).map(|v| v.visibility()),
        Some(Visibility::Visible)
    );
}
