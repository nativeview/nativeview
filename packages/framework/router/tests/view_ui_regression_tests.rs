//! Regression tests for `nativeview-router` `view_ui` (`--features view`):
//! - Popstate drain hook waking and handling transitions safely outside `ReactiveRuntime::enter()`.
//! - Guard redirect/block enforcement on cold load, browser URL entry, and `StateSlab` rehydration
//!   for both `RouterProvider` and `Tabs`.
//! - History `#anchor` fragment + scroll-to-anchor preservation on cold load and `Home` snapshot
//!   restoration over a differing browser URL.
//! - `Tabs` `StateSlab` rehydration preserving `active_tab()` and `Home`'s stack cleanly.
//! - `RouterProvider::with_state(...).with_history(...)` preserving pre-configured stack & guards.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use core::task::Waker;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::{
    current_scope_id, current_surface_waker, register_drain_hook, SurfaceWaker,
};
use nativeview_router::view_ui::prelude::*;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_view::{Node, ReactiveSurface, Text};

define_routes! {
    pub enum ViewRoute {
        #[route("/", title = "Home")]
        Home,
        #[route("/settings/profile", title = "Profile")]
        Profile,
        #[route("/login", title = "Sign In")]
        Login,
        #[route("/admin", title = "Admin")]
        Admin,
        #[route("/docs/*slug", title = "Docs")]
        Docs { slug: String },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AppTab {
    Home,
    Docs,
}

fn collect_texts(store: &NodeStore) -> Vec<String> {
    let mut out = Vec::new();
    for (idx, row) in store.node_rows().iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let id = NodeId::new(idx as u32, row.generation);
        if let Some(t) = store.try_row::<TextContent>(id)
            && !t.text().is_empty()
        {
            out.push(t.text().to_owned());
        }
    }
    out
}

fn surface_push(surface: &mut ReactiveSurface, nav: Navigator<ViewRoute>, route: ViewRoute) {
    surface.run_in_runtime(|| {
        nav.push(route).expect("push");
    });
    let _ = surface.reconcile(FrameId(2));
}

#[derive(Clone)]
struct SharedMemoryHistory(Rc<RefCell<MemoryHistoryBackend>>);

impl SharedMemoryHistory {
    fn new(initial_href: &str) -> Self {
        Self(Rc::new(RefCell::new(MemoryHistoryBackend::new(
            initial_href,
        ))))
    }
}

impl HistoryBackend for SharedMemoryHistory {
    fn current_href(&self) -> String {
        self.0.borrow().current_href()
    }
    fn push_state(&mut self, url: &str) {
        self.0.borrow_mut().push_state(url);
    }
    fn replace_state(&mut self, url: &str) {
        self.0.borrow_mut().replace_state(url);
    }
    fn scroll_to_anchor(&mut self, id: &str) -> bool {
        self.0.borrow_mut().scroll_to_anchor(id)
    }
    fn scroll_to_top(&mut self) {
        self.0.borrow_mut().scroll_to_top();
    }
    fn origin(&self) -> Option<String> {
        self.0.borrow().origin()
    }
}

#[test]
fn view_router_popstate_drain_hook_wakes_and_handles_outside_runtime() {
    type PopstateHookSlot = Rc<RefCell<Option<(Rc<Cell<bool>>, SurfaceWaker)>>>;

    let backend = SharedMemoryHistory::new("/app/");
    let backend_for_router = backend.clone();
    let nav_slot: Rc<Cell<Option<Navigator<ViewRoute>>>> = Rc::new(Cell::new(None));
    let nav_cap = Rc::clone(&nav_slot);
    let wake_slot: PopstateHookSlot = Rc::new(RefCell::new(None));
    let wake_cap = Rc::clone(&wake_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(20, 0), move || {
        let adapter = WebHistoryAdapter::new("/app", backend_for_router);
        RouterProvider::new(ViewRoute::Home, |r| Text(format!("POP:{}", r.to_path())))
            .with_history(adapter)
            .child(nativeview_view::LazyChildren::new(move || {
                let nav = use_router::<ViewRoute>();
                nav_cap.set(Some(nav));
                let pending = Rc::new(Cell::new(false));
                let pending_for_hook = Rc::clone(&pending);
                let waker = current_surface_waker();
                let _ = register_drain_hook(current_scope_id(), move || {
                    if pending_for_hook.replace(false) {
                        let _ = nav.handle_popstate();
                    }
                });
                *wake_cap.borrow_mut() = Some((pending, waker));
                Outlet::new()
            }))
    });

    let _ = surface.reconcile(FrameId(1));
    let nav = nav_slot.get().expect("nav");
    surface_push(&mut surface, nav, ViewRoute::Profile);
    assert_eq!(backend.current_href(), "/app/settings/profile");

    // Simulate browser Back firing outside `ReactiveRuntime::enter()`: must NOT panic with
    // NoCurrentRuntime, must latch wake_pending, and must apply popstate on next poll_work!
    assert_eq!(backend.0.borrow_mut().go_back(), Some("/app/"));
    let (pending, waker) = wake_slot.borrow().clone().expect("popstate hook");
    pending.set(true);
    waker.wake();

    assert!(
        surface.poll_work(Waker::noop()),
        "popstate wake must report dirty work on next poll_work"
    );
    let _ = surface.reconcile(FrameId(3));
    assert!(
        collect_texts(surface.store())
            .iter()
            .any(|t| t == "POP:/"),
        "deferred popstate drain hook must transition back to Home"
    );
}

#[test]
fn view_router_and_tabs_enforce_guards_on_initial_load_browser_url_and_rehydration() {
    let auth_guard = |ctx: &NavigationContext<'_, ViewRoute>| match ctx.to {
        ViewRoute::Admin => GuardDecision::Block,
        ViewRoute::Profile => GuardDecision::Redirect(ViewRoute::Login),
        _ => GuardDecision::Allow,
    };

    // 1. Cold load RouterProvider redirect: initial Profile -> Login.
    let mut s_cold = ReactiveSurface::new(SurfaceId::new(21, 0), move || {
        RouterProvider::new(ViewRoute::Profile, |r| Text(format!("COLD:{}", r.to_path())))
            .with_guard_fn(auth_guard)
    });
    let _ = s_cold.reconcile(FrameId(1));
    assert!(
        collect_texts(s_cold.store())
            .iter()
            .any(|t| t == "COLD:/login"),
        "cold load must apply guard redirect"
    );

    // 2. Browser URL entry redirect (/settings/profile -> /login) + URL rewrite.
    let b_redir = SharedMemoryHistory::new("/app/settings/profile");
    let b_redir_arg = b_redir.clone();
    let mut s_url_redir = ReactiveSurface::new(SurfaceId::new(22, 0), move || {
        let adapter = WebHistoryAdapter::new("/app", b_redir_arg);
        RouterProvider::new(ViewRoute::Home, |r| Text(format!("URL:{}", r.to_path())))
            .with_history(adapter)
            .with_guard_fn(auth_guard)
    });
    let _ = s_url_redir.reconcile(FrameId(1));
    assert!(
        collect_texts(s_url_redir.store())
            .iter()
            .any(|t| t == "URL:/login")
    );
    assert_eq!(b_redir.current_href(), "/app/login");

    // 3. Browser URL entry block (/admin -> stays Home) + URL rewrite back to /app/.
    let b_block = SharedMemoryHistory::new("/app/admin");
    let b_block_arg = b_block.clone();
    let mut s_url_block = ReactiveSurface::new(SurfaceId::new(23, 0), move || {
        let adapter = WebHistoryAdapter::new("/app", b_block_arg);
        RouterProvider::new(ViewRoute::Home, |r| Text(format!("BLK:{}", r.to_path())))
            .with_history(adapter)
            .with_guard_fn(auth_guard)
    });
    let _ = s_url_block.reconcile(FrameId(1));
    assert!(
        collect_texts(s_url_block.store())
            .iter()
            .any(|t| t == "BLK:/")
    );
    assert_eq!(b_block.current_href(), "/app/");

    // 4. StateSlab rehydration guard redirect & block for RouterProvider.
    let mut s_src_profile = ReactiveSurface::new(SurfaceId::new(24, 0), || {
        RouterProvider::new(ViewRoute::Profile, |r| Text(r.to_path()))
    });
    let _ = s_src_profile.reconcile(FrameId(1));
    let snap_profile = s_src_profile.dump_all_state();

    let mut s_rehyd_redir =
        ReactiveSurface::with_state_snapshot(SurfaceId::new(25, 0), &snap_profile, move || {
            RouterProvider::new(ViewRoute::Home, |r| Text(format!("RH:{}", r.to_path())))
                .with_guard_fn(auth_guard)
        })
        .expect("load profile snapshot");
    let _ = s_rehyd_redir.reconcile(FrameId(1));
    assert!(
        collect_texts(s_rehyd_redir.store())
            .iter()
            .any(|t| t == "RH:/login")
    );

    let mut s_src_admin = ReactiveSurface::new(SurfaceId::new(26, 0), || {
        RouterProvider::new(ViewRoute::Admin, |r| Text(r.to_path()))
    });
    let _ = s_src_admin.reconcile(FrameId(1));
    let snap_admin = s_src_admin.dump_all_state();

    let mut s_rehyd_block =
        ReactiveSurface::with_state_snapshot(SurfaceId::new(27, 0), &snap_admin, move || {
            RouterProvider::new(ViewRoute::Home, |r| Text(format!("RHB:{}", r.to_path())))
                .with_guard_fn(auth_guard)
        })
        .expect("load admin snapshot");
    let _ = s_rehyd_block.reconcile(FrameId(1));
    assert!(
        collect_texts(s_rehyd_block.store())
            .iter()
            .any(|t| t == "RHB:/")
    );

    // 5. Cold load + StateSlab rehydration guard enforcement for Tabs.
    let mut s_tabs_cold = ReactiveSurface::new(SurfaceId::new(28, 0), move || {
        Tabs::new(
            vec![
                TabSpec::new(AppTab::Home, "home", ViewRoute::Profile),
                TabSpec::new(
                    AppTab::Docs,
                    "docs",
                    ViewRoute::Docs { slug: "a".into() },
                ),
            ],
            AppTab::Home,
            |r| Text(format!("TCOLD:{}", r.to_path())),
        )
        .with_guard_fn(auth_guard)
    });
    let _ = s_tabs_cold.reconcile(FrameId(1));
    assert!(
        collect_texts(s_tabs_cold.store())
            .iter()
            .any(|t| t == "TCOLD:/login")
    );

    let mut s_tabs_src = ReactiveSurface::new(SurfaceId::new(29, 0), || {
        Tabs::new(
            vec![
                TabSpec::new(AppTab::Home, "home", ViewRoute::Admin),
                TabSpec::new(
                    AppTab::Docs,
                    "docs",
                    ViewRoute::Docs { slug: "a".into() },
                ),
            ],
            AppTab::Home,
            |r| Text(r.to_path()),
        )
    });
    let _ = s_tabs_src.reconcile(FrameId(1));
    let tabs_snap_admin = s_tabs_src.dump_all_state();

    let mut s_tabs_rehyd =
        ReactiveSurface::with_state_snapshot(SurfaceId::new(30, 0), &tabs_snap_admin, move || {
            Tabs::new(
                vec![
                    TabSpec::new(AppTab::Home, "home", ViewRoute::Home),
                    TabSpec::new(
                        AppTab::Docs,
                        "docs",
                        ViewRoute::Docs { slug: "a".into() },
                    ),
                ],
                AppTab::Home,
                |r| Text(format!("TRH:{}", r.to_path())),
            )
            .with_guard_fn(auth_guard)
        })
        .expect("load tabs admin snapshot");
    let _ = s_tabs_rehyd.reconcile(FrameId(1));
    assert!(
        collect_texts(s_tabs_rehyd.store())
            .iter()
            .any(|t| t == "TRH:/")
    );
}

#[test]
fn view_router_history_preserves_anchor_on_cold_load_and_honors_home_snapshot() {
    // 1. Cold load with `#anchor` preserves `#section-2` in URL and scrolls to anchor.
    let b_anchor = SharedMemoryHistory::new("/app/docs/guide#section-2");
    let b_anchor_arg = b_anchor.clone();
    let mut s_anchor = ReactiveSurface::new(SurfaceId::new(31, 0), move || {
        let adapter = WebHistoryAdapter::new("/app", b_anchor_arg);
        RouterProvider::new(ViewRoute::Home, |r| Text(format!("ANC:{}", r.to_path())))
            .with_history(adapter)
    });
    let _ = s_anchor.reconcile(FrameId(1));
    assert!(
        collect_texts(s_anchor.store())
            .iter()
            .any(|t| t == "ANC:/docs/guide")
    );
    assert_eq!(
        b_anchor.current_href(),
        "/app/docs/guide#section-2",
        "cold load must not strip #anchor fragment"
    );
    assert_eq!(
        b_anchor.0.borrow().last_scroll(),
        Some(&ScrollTarget::Anchor("section-2".into())),
        "cold load must invoke scroll_to_anchor for #fragment"
    );

    // 2. Snapshot restoring `Home` ("/") while browser URL is `/app/settings/profile` MUST keep
    //    `Home` and sync browser URL to `/app/` instead of letting browser URL overwrite snapshot!
    let mut s_home = ReactiveSurface::new(SurfaceId::new(32, 0), || {
        RouterProvider::new(ViewRoute::Home, |r| Text(format!("H:{}", r.to_path())))
    });
    let _ = s_home.reconcile(FrameId(1));
    let home_snapshot = s_home.dump_all_state();

    let b_other = SharedMemoryHistory::new("/app/settings/profile");
    let b_other_arg = b_other.clone();
    let mut s_restore =
        ReactiveSurface::with_state_snapshot(SurfaceId::new(33, 0), &home_snapshot, move || {
            let adapter = WebHistoryAdapter::new("/app", b_other_arg);
            RouterProvider::new(ViewRoute::Home, |r| Text(format!("REST:{}", r.to_path())))
                .with_history(adapter)
        })
        .expect("load Home snapshot");
    let _ = s_restore.reconcile(FrameId(1));
    assert!(
        collect_texts(s_restore.store())
            .iter()
            .any(|t| t == "REST:/"),
        "snapshot restoring Home must win over stale browser URL /settings/profile"
    );
    assert_eq!(b_other.current_href(), "/app/");
}

#[test]
fn view_tabs_snapshot_rehydration_preserves_active_tab_and_home_stack() {
    let tab_slot: Rc<Cell<Option<TabNavigator<AppTab, ViewRoute>>>> = Rc::new(Cell::new(None));
    let nav_slot: Rc<Cell<Option<Navigator<ViewRoute>>>> = Rc::new(Cell::new(None));
    let tab_cap = Rc::clone(&tab_slot);
    let nav_cap = Rc::clone(&nav_slot);

    let make_tabs = move |capture: bool| {
        let tab_cap = Rc::clone(&tab_cap);
        let nav_cap = Rc::clone(&nav_cap);
        Tabs::new(
            vec![
                TabSpec::new(AppTab::Home, "home", ViewRoute::Home),
                TabSpec::new(
                    AppTab::Docs,
                    "docs",
                    ViewRoute::Docs {
                        slug: "intro".into(),
                    },
                ),
            ],
            AppTab::Home,
            |r| Text(format!("TAB:{}", r.to_path())),
        )
        .child(nativeview_view::LazyChildren::new(move || {
            let tn = use_tab_navigator::<AppTab, ViewRoute>();
            let nv = use_router::<ViewRoute>();
            if capture {
                tab_cap.set(Some(tn));
                nav_cap.set(Some(nv));
            }
            let active = use_active_tab::<AppTab, ViewRoute>();
            Node::new()
                .child(Text(move || format!("ATAB:{:?}", active.get())))
                .child(Outlet::new())
        }))
    };

    // 1. Switch from Home -> Docs, push /docs/advanced, dump snapshot.
    let mut s1 = ReactiveSurface::new(SurfaceId::new(34, 0), {
        let mk = make_tabs.clone();
        move || mk(true)
    });
    let _ = s1.reconcile(FrameId(1));
    let tabs1 = tab_slot.get().expect("tabs1");
    let nav1 = nav_slot.get().expect("nav1");
    s1.run_in_runtime(|| {
        tabs1.select_tab(AppTab::Docs).expect("switch to Docs");
        nav1.push(ViewRoute::Docs {
            slug: "advanced".into(),
        })
        .expect("push docs/advanced");
    });
    let _ = s1.reconcile(FrameId(2));
    let snapshot = s1.dump_all_state();

    // 2. Rehydrate fresh surface from snapshot: active_tab MUST be Docs at /docs/advanced, AND
    //    switching back to Home MUST yield `/` (Home's stack uncorrupted!).
    tab_slot.set(None);
    nav_slot.set(None);
    let mut s2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(35, 0), &snapshot, move || {
        make_tabs(true)
    })
    .expect("load tabs snapshot");
    let _ = s2.reconcile(FrameId(1));

    let texts = collect_texts(s2.store());
    assert!(texts.iter().any(|t| t == "ATAB:Docs"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "TAB:/docs/advanced"), "{texts:?}");

    let tabs2 = tab_slot.get().expect("tabs2");
    s2.run_in_runtime(|| {
        assert_eq!(tabs2.active_tab(), AppTab::Docs);
        tabs2.select_tab(AppTab::Home).expect("switch back to Home");
    });
    let _ = s2.reconcile(FrameId(2));
    let texts2 = collect_texts(s2.store());
    assert!(texts2.iter().any(|t| t == "ATAB:Home"), "{texts2:?}");
    assert!(
        texts2.iter().any(|t| t == "TAB:/"),
        "Home tab stack must remain `/` after Docs tab rehydration: {texts2:?}"
    );
}

#[test]
fn view_router_with_state_then_with_history_preserves_stack_and_guards() {
    let mut state = RouterState::new(ViewRoute::Home);
    state.push(ViewRoute::Profile).expect("seed stack");
    state.add_guard_fn(|ctx| match ctx.to {
        ViewRoute::Admin => GuardDecision::Block,
        _ => GuardDecision::Allow,
    });

    let nav_slot: Rc<Cell<Option<Navigator<ViewRoute>>>> = Rc::new(Cell::new(None));
    let nav_cap = Rc::clone(&nav_slot);
    let backend = SharedMemoryHistory::new("/app/settings/profile");
    let mut surface = ReactiveSurface::new(SurfaceId::new(36, 0), move || {
        let adapter = WebHistoryAdapter::new("/app", backend);
        RouterProvider::with_state(state, |r| Text(format!("WS:{}", r.to_path())))
            .with_history(adapter)
            .child(nativeview_view::LazyChildren::new(move || {
                nav_cap.set(Some(use_router::<ViewRoute>()));
                Outlet::new()
            }))
    });

    let _ = surface.reconcile(FrameId(1));
    let nav = nav_slot.get().expect("nav");
    surface.run_in_runtime(|| {
        assert_eq!(nav.current_route(), ViewRoute::Profile);
        assert_eq!(nav.depth(), 2, "pre-configured stack depth must be preserved");
        assert!(nav.can_go_back(), "pre-configured back stack must be preserved");
        assert_eq!(
            nav.push(ViewRoute::Admin),
            Err(NavigationError::Blocked),
            "pre-configured guard on RouterState must be preserved"
        );
    });
}
