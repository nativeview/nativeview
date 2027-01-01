//! [`HistoryArrival`]: what the app learns when the browser went to another entry by itself, one or
//! several entries away, after a reload, past guards, and when the callback navigates.

mod app;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_router::prelude::*;
use nativeview_router::Step;
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

use crate::parity::SharedMem;

define_routes! {
    pub enum HistRoute {
        #[route("/", title = "Home")]
        Home,
        #[route("/doc/:id", title = "Document")]
        Doc { id: u32 },
        #[route("/settings", title = "Settings")]
        Settings,
        #[route("/blocked", title = "Blocked")]
        Blocked,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum HistTab {
    Docs,
    Settings,
}

fn tab_for_route(route: &HistRoute) -> HistTab {
    match route {
        HistRoute::Settings => HistTab::Settings,
        _ => HistTab::Docs,
    }
}

#[test]
fn adapter_handle_popstate_arrival_reports_entry_id_direction_and_multi_entry_delta() {
    let mut router = RouterState::new(HistRoute::Home);
    let mut adapter: WebHistoryAdapter<HistRoute, _> =
        WebHistoryAdapter::new("", MemoryHistoryBackend::new("/"));
    adapter.apply_initial_route(&mut router);
    let id0 = router.current().entry_id;

    for doc_id in [1, 2, 3] {
        let plan = adapter.plan(&mut router, Step::Push(HistRoute::Doc { id: doc_id })).unwrap();
        let _ = adapter.commit(&mut router, plan);
    }
    let id1 = router.entries()[1].entry_id;
    let id2 = router.entries()[2].entry_id;
    let id3 = router.entries()[3].entry_id;

    // 1. Single Back (-1): Doc(3) -> Doc(2)
    adapter.backend_mut().go_back();
    let arr = adapter.handle_popstate_arrival(&mut router).expect("back arrival");
    assert_eq!(arr.from_entry_id, id3);
    assert_eq!(arr.entry_id, id2);
    assert_eq!(arr.direction, NavDirection::Backward);
    assert_eq!(arr.delta, -1);
    assert_eq!(arr.from_position, 3);
    assert_eq!(arr.position, 2);
    assert_eq!(arr.route, HistRoute::Doc { id: 2 });

    // 2. Single Forward (+1): Doc(2) -> Doc(3)
    adapter.backend_mut().go_forward();
    let arr = adapter.handle_popstate_arrival(&mut router).expect("forward arrival");
    assert_eq!(arr.from_entry_id, id2);
    assert_eq!(arr.entry_id, id3);
    assert_eq!(arr.direction, NavDirection::Forward);
    assert_eq!(arr.delta, 1);
    assert_eq!(arr.from_position, 2);
    assert_eq!(arr.position, 3);
    assert_eq!(arr.route, HistRoute::Doc { id: 3 });

    // 3. Multi-entry Back jump (-3): Doc(3) -> Home
    adapter.backend_mut().go(-3);
    let arr = adapter.handle_popstate_arrival(&mut router).expect("multi-back arrival");
    assert_eq!(arr.from_entry_id, id3);
    assert_eq!(arr.entry_id, id0);
    assert_eq!(arr.direction, NavDirection::Backward);
    assert_eq!(arr.delta, -3);
    assert_eq!(arr.from_position, 3);
    assert_eq!(arr.position, 0);
    assert_eq!(arr.route, HistRoute::Home);

    // 4. Multi-entry Forward jump (+2): Home -> Doc(2)
    adapter.backend_mut().go(2);
    let arr = adapter.handle_popstate_arrival(&mut router).expect("multi-forward arrival");
    assert_eq!(arr.from_entry_id, id0);
    assert_eq!(arr.entry_id, id2);
    assert_eq!(arr.direction, NavDirection::Forward);
    assert_eq!(arr.delta, 2);
    assert_eq!(arr.from_position, 0);
    assert_eq!(arr.position, 2);
    assert_eq!(arr.route, HistRoute::Doc { id: 2 });

    // 5. Post-reload simulation: fresh RouterState + WebHistoryAdapter over the same backend at pos 2.
    let persisted_backend = adapter.into_backend();
    let mut reloaded_router = RouterState::new(HistRoute::Home);
    let mut reloaded_adapter: WebHistoryAdapter<HistRoute, _> =
        WebHistoryAdapter::new("", persisted_backend);
    reloaded_adapter.apply_initial_route(&mut reloaded_router);
    assert_eq!(reloaded_router.current().entry_id, id2);
    assert_eq!(reloaded_adapter.position(), 2);

    // Post-reload Back (-2) to pos 0 (Home): entry_id from before reload preserved!
    reloaded_adapter.backend_mut().go(-2);
    let arr = reloaded_adapter
        .handle_popstate_arrival(&mut reloaded_router)
        .expect("post-reload back -2");
    assert_eq!(arr.from_entry_id, id2);
    assert_eq!(arr.entry_id, id0);
    assert_eq!(arr.direction, NavDirection::Backward);
    assert_eq!(arr.delta, -2);
    assert_eq!(arr.from_position, 2);
    assert_eq!(arr.position, 0);
    assert_eq!(arr.route, HistRoute::Home);

    // Post-reload Forward (+3) directly to pos 3 (Doc 3, unseen since reload!):
    reloaded_adapter.backend_mut().go(3);
    let arr = reloaded_adapter
        .handle_popstate_arrival(&mut reloaded_router)
        .expect("post-reload forward +3");
    assert_eq!(arr.from_entry_id, id0);
    assert_eq!(arr.entry_id, id3);
    assert_eq!(arr.direction, NavDirection::Forward);
    assert_eq!(arr.delta, 3);
    assert_eq!(arr.from_position, 0);
    assert_eq!(arr.position, 3);
    assert_eq!(arr.route, HistRoute::Doc { id: 3 });

    // Post-reload Back (-2) to pos 1 (Doc 1, also unseen since reload!):
    reloaded_adapter.backend_mut().go(-2);
    let arr = reloaded_adapter
        .handle_popstate_arrival(&mut reloaded_router)
        .expect("post-reload back -2 to doc 1");
    assert_eq!(arr.from_entry_id, id3);
    assert_eq!(arr.entry_id, id1);
    assert_eq!(arr.direction, NavDirection::Backward);
    assert_eq!(arr.delta, -2);
    assert_eq!(arr.route, HistRoute::Doc { id: 1 });
}

#[test]
fn router_provider_and_tabs_on_history_arrival_callbacks_respect_guards() {
    // --- RouterProvider test ---
    let mem = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
    let arrivals: Rc<RefCell<Vec<HistoryArrival<HistRoute>>>> = Rc::new(RefCell::new(Vec::new()));
    let nav_slot: Rc<RefCell<Option<Navigator<HistRoute>>>> = Rc::new(RefCell::new(None));
    let block_doc1 = Arc::new(AtomicBool::new(false));

    let mem_c = Rc::clone(&mem);
    let arr_c = Rc::clone(&arrivals);
    let nav_c = Rc::clone(&nav_slot);
    let block_c = Arc::clone(&block_doc1);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(&mem_c)));
        let nav_inner = Rc::clone(&nav_c);
        let arr_inner = Rc::clone(&arr_c);
        let block_inner = Arc::clone(&block_c);
        RouterProvider::new(HistRoute::Home, move |r: &HistRoute| {
            *nav_inner.borrow_mut() = Some(use_router::<HistRoute>());
            Node::new().child(Text(format!("{r:?}")))
        })
        .with_history(adapter)
        .with_guard_fn(move |ctx| {
            if block_inner.load(Relaxed)
                && *ctx.to == (HistRoute::Doc { id: 1 })
            {
                GuardDecision::Block
            } else {
                GuardDecision::Allow
            }
        })
        .on_history_arrival(move |ev| arr_inner.borrow_mut().push(ev.clone()))
    });
    let _ = surface.reconcile(FrameId(1));

    let nav = nav_slot.borrow().expect("nav");
    let id0 = surface.runtime().run(|| nav.current_entry().entry_id);
    surface.runtime().run(|| {
        nav.push(HistRoute::Doc { id: 1 }).unwrap();
        nav.push(HistRoute::Doc { id: 2 }).unwrap();
    });
    let _ = surface.reconcile(FrameId(2));
    let id2 = surface.runtime().run(|| nav.current_entry().entry_id);
    // Programmatic pushes must NOT trigger on_history_arrival.
    assert!(arrivals.borrow().is_empty());

    // Blocked browser Back to Doc(1) fires ZERO arrival callbacks.
    block_doc1.store(true, Relaxed);
    mem.borrow_mut().go_back();
    assert_eq!(surface.runtime().run(|| nav.handle_popstate()), None);
    assert!(arrivals.borrow().is_empty());
    assert_eq!(mem.borrow().current_href(), "/doc/2", "the browser goes back to where the app is");

    // Allowed multi-entry browser Back (-2) to Home fires EXACTLY ONE arrival callback.
    block_doc1.store(false, Relaxed);
    mem.borrow_mut().go(-2);
    let route = surface.runtime().run(|| nav.handle_popstate());
    assert_eq!(route, Some(HistRoute::Home));
    assert_eq!(arrivals.borrow().len(), 1);
    let ev = &arrivals.borrow()[0];
    assert_eq!(ev.from_entry_id, id2);
    assert_eq!(ev.entry_id, id0);
    assert_eq!(ev.direction, NavDirection::Backward);
    assert_eq!(ev.delta, -2);
    assert_eq!(ev.route, HistRoute::Home);

    // --- Tabs test ---
    let tab_mem = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
    let tab_arrivals: Rc<RefCell<Vec<HistoryArrival<HistRoute>>>> = Rc::new(RefCell::new(Vec::new()));
    let tab_nav_slot: Rc<RefCell<Option<Navigator<HistRoute>>>> = Rc::new(RefCell::new(None));
    let tab_ctrl_slot: Rc<RefCell<Option<TabNavigator<HistTab, HistRoute>>>> = Rc::new(RefCell::new(None));

    let tmem_c = Rc::clone(&tab_mem);
    let tarr_c = Rc::clone(&tab_arrivals);
    let tnav_c = Rc::clone(&tab_nav_slot);
    let tctrl_c = Rc::clone(&tab_ctrl_slot);

    let mut tab_surface = ReactiveSurface::new(SurfaceId::new(2, 0), move || {
        let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(&tmem_c)));
        let nav_i = Rc::clone(&tnav_c);
        let ctrl_i = Rc::clone(&tctrl_c);
        let arr_i = Rc::clone(&tarr_c);
        Tabs::new(
            vec![
                TabSpec::new(HistTab::Docs, "docs", HistRoute::Home),
                TabSpec::new(HistTab::Settings, "settings", HistRoute::Settings),
            ],
            HistTab::Docs,
            move |r: &HistRoute| {
                *nav_i.borrow_mut() = Some(use_router::<HistRoute>());
                *ctrl_i.borrow_mut() = Some(use_tab_navigator::<HistTab, HistRoute>());
                Node::new().child(Text(format!("{r:?}")))
            },
        )
        .with_history(adapter, tab_for_route)
        .on_history_arrival(move |ev| arr_i.borrow_mut().push(ev.clone()))
    });
    let _ = tab_surface.reconcile(FrameId(1));

    let tnav = tab_nav_slot.borrow().expect("tab nav");
    let tctrl = tab_ctrl_slot.borrow().expect("tab ctrl");
    let t_id0 = tab_surface.runtime().run(|| tnav.current_entry().entry_id);
    tab_surface.runtime().run(|| {
        tnav.push(HistRoute::Doc { id: 10 }).unwrap();
        tctrl.select_tab(HistTab::Settings).unwrap();
    });
    let _ = tab_surface.reconcile(FrameId(2));
    let t_id2 = tab_surface.runtime().run(|| tnav.current_entry().entry_id);
    assert!(tab_arrivals.borrow().is_empty());

    // Multi-entry Back (-2) across tabs (Settings -> Home):
    tab_mem.borrow_mut().go(-2);
    let arrived = tab_surface.runtime().run(|| tnav.handle_popstate_arrival()).expect("tab arrival");
    assert_eq!(arrived.from_entry_id, t_id2);
    assert_eq!(arrived.entry_id, t_id0);
    assert_eq!(arrived.direction, NavDirection::Backward);
    assert_eq!(arrived.delta, -2);
    assert_eq!(arrived.route, HistRoute::Home);
    assert_eq!(tab_arrivals.borrow().len(), 1);
    assert_eq!(tab_arrivals.borrow()[0], arrived);
}

#[test]
fn leave_guard_held_popstate_fires_arrival_only_after_proceed() {
    let mem = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
    let arrivals: Rc<RefCell<Vec<HistoryArrival<HistRoute>>>> = Rc::new(RefCell::new(Vec::new()));
    let nav_slot: Rc<RefCell<Option<Navigator<HistRoute>>>> = Rc::new(RefCell::new(None));
    let attempt_slot: Rc<RefCell<Option<LeaveAttempt>>> = Rc::new(RefCell::new(None));

    let mem_c = Rc::clone(&mem);
    let arr_c = Rc::clone(&arrivals);
    let nav_c = Rc::clone(&nav_slot);
    let att_c = Rc::clone(&attempt_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(3, 0), move || {
        let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(&mem_c)));
        let nav_i = Rc::clone(&nav_c);
        let arr_i = Rc::clone(&arr_c);
        let att_i = Rc::clone(&att_c);
        RouterProvider::new(HistRoute::Home, move |r: &HistRoute| {
            *nav_i.borrow_mut() = Some(use_router::<HistRoute>());
            if matches!(r, HistRoute::Doc { .. }) {
                let att_hold = Rc::clone(&att_i);
                use_leave_guard(
                    || true,
                    move |attempt: LeaveAttempt| {
                        *att_hold.borrow_mut() = Some(attempt);
                    },
                );
            }
            Node::new().child(Text(format!("{r:?}")))
        })
        .with_history(adapter)
        .on_history_arrival(move |ev| arr_i.borrow_mut().push(ev.clone()))
    });
    let _ = surface.reconcile(FrameId(1));

    let nav = nav_slot.borrow().expect("nav");
    let id0 = surface.runtime().run(|| nav.current_entry().entry_id);
    surface.runtime().run(|| nav.push(HistRoute::Doc { id: 7 }).unwrap());
    let _ = surface.reconcile(FrameId(2));
    let id1 = surface.runtime().run(|| nav.current_entry().entry_id);

    // Browser Back is held by leave guard -> 0 arrival callbacks while held!
    mem.borrow_mut().go_back();
    assert_eq!(surface.runtime().run(|| nav.handle_popstate()), None);
    assert!(arrivals.borrow().is_empty());
    let held = attempt_slot.borrow_mut().take().expect("leave attempt held");

    // Cancelling fires 0 callbacks.
    drop(held);
    assert!(arrivals.borrow().is_empty());

    // Trying Back again and confirming via proceed() fires EXACTLY 1 arrival callback!
    mem.borrow_mut().go_back();
    assert_eq!(surface.runtime().run(|| nav.handle_popstate()), None);
    assert!(arrivals.borrow().is_empty());
    let held2 = attempt_slot.borrow_mut().take().expect("second leave attempt held");
    surface.runtime().run(|| held2.proceed());
    let _ = surface.reconcile(FrameId(3));

    assert_eq!(arrivals.borrow().len(), 1);
    let ev = &arrivals.borrow()[0];
    assert_eq!(ev.from_entry_id, id1);
    assert_eq!(ev.entry_id, id0);
    assert_eq!(ev.direction, NavDirection::Backward);
    assert_eq!(ev.delta, -1);
    assert_eq!(ev.route, HistRoute::Home);
}

type Arrivals = Rc<RefCell<Vec<HistoryArrival<HistRoute>>>>;

/// An app at Home, Doc 1, Doc 2. `on_arrival` runs after each arrival was recorded.
fn app_at_doc_2(
    guard: impl Fn(&HistRoute) -> GuardDecision<HistRoute> + Send + Sync + 'static,
    on_arrival: impl Fn(Navigator<HistRoute>) + 'static,
) -> (ReactiveSurface, Navigator<HistRoute>, Rc<RefCell<MemoryHistoryBackend>>, Arrivals) {
    let mem = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
    let arrivals = Arrivals::default();
    let slot = Rc::new(RefCell::new(None));
    let (history, seen, out) = (SharedMem(Rc::clone(&mem)), Rc::clone(&arrivals), Rc::clone(&slot));
    let mut surface = ReactiveSurface::new(SurfaceId::new(4, 0), move || {
        let nav_of = Rc::clone(&out);
        RouterProvider::new(HistRoute::Home, move |r: &HistRoute| {
            *out.borrow_mut() = Some(use_router::<HistRoute>());
            Node::new().child(Text(format!("{r:?}")))
        })
        .with_history(WebHistoryAdapter::new("", history))
        .with_guard_fn(move |ctx| guard(ctx.to))
        .on_history_arrival(move |ev| {
            seen.borrow_mut().push(ev.clone());
            on_arrival(nav_of.borrow().expect("nav"));
        })
    });
    let _ = surface.reconcile(FrameId(1));
    let nav = slot.borrow().expect("nav");
    surface.runtime().run(|| {
        nav.push(HistRoute::Doc { id: 1 }).expect("push");
        nav.push(HistRoute::Doc { id: 2 }).expect("push");
    });
    let _ = surface.reconcile(FrameId(2));
    (surface, nav, mem, arrivals)
}

#[test]
fn a_callback_that_navigates_does_not_change_the_reported_arrival() {
    let (surface, nav, mem, arrivals) =
        app_at_doc_2(|_| GuardDecision::Allow, |nav| drop(nav.push(HistRoute::Settings)));
    mem.borrow_mut().go(-2);
    let arrival = surface.runtime().run(|| nav.handle_popstate_arrival()).expect("arrival");
    assert_eq!((arrival.delta, arrival.position, &arrival.route), (-2, 0, &HistRoute::Home));
    assert_eq!(*arrivals.borrow(), [arrival], "the push of the callback is not an arrival");
    assert_eq!(surface.runtime().run(|| nav.current_route()), HistRoute::Settings);
    assert_eq!(mem.borrow().current_href(), "/settings");
}

#[test]
fn a_redirected_arrival_reports_the_route_that_is_shown() {
    let armed = Arc::new(AtomicBool::new(false));
    let on = Arc::clone(&armed);
    let (surface, nav, mem, arrivals) = app_at_doc_2(
        move |to| match to {
            HistRoute::Doc { id: 1 } if on.load(Relaxed) => GuardDecision::Redirect(HistRoute::Settings),
            _ => GuardDecision::Allow,
        },
        |_| {},
    );
    armed.store(true, Relaxed);
    mem.borrow_mut().go_back();
    assert_eq!(surface.runtime().run(|| nav.handle_popstate()), Some(HistRoute::Settings));
    let arrivals = arrivals.borrow();
    assert_eq!(arrivals.len(), 1);
    assert_eq!((arrivals[0].delta, arrivals[0].position), (-1, 1));
    assert_eq!((arrivals[0].direction, &arrivals[0].route), (NavDirection::Backward, &HistRoute::Settings));
}

#[test]
fn a_popstate_that_leads_nowhere_new_is_no_arrival() {
    let (surface, nav, _mem, arrivals) = app_at_doc_2(|_| GuardDecision::Allow, |_| {});
    assert_eq!(surface.runtime().run(|| nav.handle_popstate_arrival()), None);
    surface.runtime().run(|| nav.pop().unwrap());
    assert!(arrivals.borrow().is_empty());
}
