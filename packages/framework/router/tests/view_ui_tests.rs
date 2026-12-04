//! Integration tests for `nativeview-router` `view_ui` (`--features view`):
//! stack push/pop/replace, tabs, modals, deep links, guards, reactive hooks (`use_route`,
//! `use_params`, `use_query`), browser history rehydration (`use_local_from` + `StateSlab`),
//! `Link` press dispatch, and clean scope disposal (`on_cleanup`).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, NodeId as AbiNodeId, SurfaceId, TimestampUs};
use nativeview_reactive::{on_cleanup, Signal};
use nativeview_router::view_ui::prelude::*;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole, TextContent};
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, ReactiveSurface, Show, Text};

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
        #[route("/issues/:id", title = "Issue Detail")]
        Issue {
            id: u64,
            #[query]
            tab: Option<String>,
        },
        #[route("/docs/*slug", title = "Docs")]
        Docs { slug: String },
        #[route("/modal/confirm/:action", title = "Confirm")]
        ConfirmModal { action: String },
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

fn find_role(store: &NodeStore, role: AriaRole) -> Option<NodeId> {
    for (idx, row) in store.node_rows().iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let id = NodeId::new(idx as u32, row.generation);
        if store
            .try_row::<Accessibility>(id)
            .is_some_and(|a| a.role() == Some(role))
        {
            return Some(id);
        }
    }
    None
}

#[test]
fn view_router_stack_push_pop_replace_link_params_query_and_modal_isolation() {
    let nav_slot: Rc<Cell<Option<Navigator<ViewRoute>>>> = Rc::new(Cell::new(None));
    let nav_capture = Rc::clone(&nav_slot);
    let outlet_mounts = Rc::new(Cell::new(0u32));
    let outlet_disposes = Rc::new(Cell::new(0u32));
    let mounts_for_view = Rc::clone(&outlet_mounts);
    let disposes_for_view = Rc::clone(&outlet_disposes);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        RouterProvider::new(ViewRoute::Home, move |route| {
            mounts_for_view.set(mounts_for_view.get() + 1);
            let d = Rc::clone(&disposes_for_view);
            on_cleanup(move || d.set(d.get() + 1));

            let label = match route {
                ViewRoute::Home => "PAGE:Home".to_owned(),
                ViewRoute::Profile => "PAGE:Profile".to_owned(),
                ViewRoute::Login => "PAGE:Login".to_owned(),
                ViewRoute::Admin => "PAGE:Admin".to_owned(),
                ViewRoute::Issue { id, tab } => {
                    format!("PAGE:Issue:{id}:{}", tab.as_deref().unwrap_or("none"))
                }
                ViewRoute::Docs { slug } => format!("PAGE:Docs:{slug}"),
                ViewRoute::ConfirmModal { action } => format!("PAGE:Modal:{action}"),
            };
            Node::new()
                .child(Text(label))
                .child(
                    Link::new(
                        ViewRoute::Issue {
                            id: 42,
                            tab: Some("comments".into()),
                        },
                        Text("Open Issue 42"),
                    )
                    .test_id("issue-link"),
                )
                .child(
                    Link::new(
                        ViewRoute::ConfirmModal {
                            action: "delete".into(),
                        },
                        Text("Open Confirm Modal"),
                    )
                    .modal(true)
                    .test_id("modal-link"),
                )
        })
        .with_modal(|m| match m {
            ViewRoute::ConfirmModal { action } => Text(format!("MODAL:{action}")),
            other => Text(format!("MODAL:{}", other.to_path())),
        })
        .child(nativeview_view::LazyChildren::new(move || {
            let nav = use_router::<ViewRoute>();
            nav_capture.set(Some(nav));
            let issue_id = use_params::<ViewRoute, Option<u64>>(|r| match r {
                ViewRoute::Issue { id, .. } => Some(*id),
                _ => None,
            });
            let query = use_query::<ViewRoute>();
            let route = use_route::<ViewRoute>();
            Node::new()
                .child(Text(move || {
                    format!(
                        "HOOK:route={}|param={:?}|tab={:?}",
                        route.get().to_path(),
                        issue_id.get(),
                        query.get().get("tab").map(str::to_owned),
                    )
                }))
                .child(Outlet::new())
                .child(ModalHost::new())
        }))
    });

    let _ = surface.reconcile(FrameId(1));
    let texts = collect_texts(surface.store());
    assert!(texts.iter().any(|t| t == "PAGE:Home"), "{texts:?}");
    assert!(
        texts
            .iter()
            .any(|t| t == "HOOK:route=/|param=None|tab=None"),
        "{texts:?}"
    );
    assert_eq!(outlet_mounts.get(), 1);
    assert_eq!(outlet_disposes.get(), 0);

    // Click Link -> pushes /issues/42?tab=comments.
    let link_id = surface
        .store()
        .find_by_test_id("issue-link")
        .expect("issue-link node");
    assert_eq!(
        surface
            .store()
            .try_row::<Accessibility>(link_id)
            .and_then(|a| a.role()),
        Some(AriaRole::Link)
    );
    let mut ev = EventBatchBuf::new();
    ev.push_press(
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(link_id.raw()),
        TimestampUs(0),
        1.0,
        1.0,
    );
    assert!(surface.dispatch_events(ev.as_validated()));
    let _ = surface.reconcile(FrameId(2));

    let texts = collect_texts(surface.store());
    assert!(
        texts.iter().any(|t| t == "PAGE:Issue:42:comments"),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t == "HOOK:route=/issues/42?tab=comments|param=Some(42)|tab=Some(\"comments\")"),
        "{texts:?}"
    );
    assert_eq!(outlet_mounts.get(), 2);
    assert_eq!(outlet_disposes.get(), 1, "old route scope must dispose");

    // Click modal Link -> opens ConfirmModal WITHOUT remounting underlying Outlet!
    let modal_link = surface
        .store()
        .find_by_test_id("modal-link")
        .expect("modal-link node");
    let mut ev_modal = EventBatchBuf::new();
    ev_modal.push_press(
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(modal_link.raw()),
        TimestampUs(1),
        1.0,
        1.0,
    );
    assert!(surface.dispatch_events(ev_modal.as_validated()));
    let _ = surface.reconcile(FrameId(3));

    assert!(find_role(surface.store(), AriaRole::Dialog).is_some());
    let texts = collect_texts(surface.store());
    assert!(texts.iter().any(|t| t == "MODAL:delete"), "{texts:?}");
    assert_eq!(
        outlet_mounts.get(),
        2,
        "opening modal must not remount Outlet"
    );

    // Programmatic dismiss_modal, replace, pop, deep link.
    let nav = nav_slot.get().expect("captured navigator");
    surface.run_in_runtime(|| {
        nav.dismiss_modal().expect("dismiss modal");
    });
    let _ = surface.reconcile(FrameId(4));
    assert!(find_role(surface.store(), AriaRole::Dialog).is_none());
    assert_eq!(outlet_mounts.get(), 2);

    surface.run_in_runtime(|| {
        nav.replace(ViewRoute::Profile).expect("replace");
        assert_eq!(nav.depth(), 2);
    });
    let _ = surface.reconcile(FrameId(5));
    assert!(collect_texts(surface.store())
        .iter()
        .any(|t| t == "PAGE:Profile"));

    surface.run_in_runtime(|| {
        nav.pop().expect("pop back to home");
        assert_eq!(nav.current_route(), ViewRoute::Home);
    });
    let _ = surface.reconcile(FrameId(6));
    assert!(collect_texts(surface.store())
        .iter()
        .any(|t| t == "PAGE:Home"));

    surface.run_in_runtime(|| {
        let cfg = DeepLinkConfig::new()
            .with_scheme("nv")
            .with_base_prefix("/app");
        let matched = cfg
            .match_uri::<ViewRoute>("nv://app/docs/guides/view")
            .expect("deep link match");
        nav.apply_deep_link(matched.route).expect("apply deep link");
    });
    let _ = surface.reconcile(FrameId(7));
    assert!(collect_texts(surface.store())
        .iter()
        .any(|t| t == "PAGE:Docs:guides/view"));
}

#[test]
fn view_router_guards_block_and_redirect_and_clean_disposal() {
    let nav_slot: Rc<Cell<Option<Navigator<ViewRoute>>>> = Rc::new(Cell::new(None));
    let nav_capture = Rc::clone(&nav_slot);
    let disposed = Rc::new(Cell::new(false));
    let disposed_flag = Rc::clone(&disposed);
    let show_router: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let show_capture = Rc::clone(&show_router);

    let mut surface = ReactiveSurface::new(SurfaceId::new(2, 0), move || {
        let visible = Signal::new(true);
        show_capture.set(Some(visible));
        Show::new(visible, move || {
            let nav_capture = Rc::clone(&nav_capture);
            let disposed_flag = Rc::clone(&disposed_flag);
            RouterProvider::new(ViewRoute::Home, |r| Text(format!("R:{}", r.to_path())))
                .with_guard_fn(|ctx| match ctx.to {
                    ViewRoute::Admin => GuardDecision::Block,
                    ViewRoute::Profile => GuardDecision::Redirect(ViewRoute::Login),
                    _ => GuardDecision::Allow,
                })
                .on_dispose(move || disposed_flag.set(true))
                .child(nativeview_view::LazyChildren::new(move || {
                    nav_capture.set(Some(use_router::<ViewRoute>()));
                    Outlet::new()
                }))
        })
    });

    let _ = surface.reconcile(FrameId(1));
    let nav = nav_slot.get().expect("nav");

    surface.run_in_runtime(|| {
        assert_eq!(nav.push(ViewRoute::Admin), Err(NavigationError::Blocked));
        let redir = nav.push(ViewRoute::Profile).expect("redirected");
        assert_eq!(redir.route, ViewRoute::Login);
        assert_eq!(redir.redirect_hops, 1);
    });
    let _ = surface.reconcile(FrameId(2));
    assert!(collect_texts(surface.store())
        .iter()
        .any(|t| t == "R:/login"));
    assert!(!disposed.get());

    // Unmount RouterProvider -> on_cleanup / on_dispose runs cleanly!
    let vis = show_router.get().expect("visible signal");
    surface.run_in_runtime(|| vis.set(false));
    let _ = surface.reconcile(FrameId(3));
    assert!(disposed.get(), "RouterProvider on_cleanup must run on unmount");
}

#[test]
fn view_tabs_preserves_stacks_and_shared_modal_host() {
    let nav_slot: Rc<Cell<Option<Navigator<ViewRoute>>>> = Rc::new(Cell::new(None));
    let tab_slot: Rc<Cell<Option<TabNavigator<AppTab, ViewRoute>>>> = Rc::new(Cell::new(None));
    let nav_cap = Rc::clone(&nav_slot);
    let tab_cap = Rc::clone(&tab_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(3, 0), move || {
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
            |r| Text(format!("TAB_ROUTE:{}", r.to_path())),
        )
        .child(nativeview_view::LazyChildren::new(move || {
            nav_cap.set(Some(use_router::<ViewRoute>()));
            tab_cap.set(Some(use_tab_navigator::<AppTab, ViewRoute>()));
            let active_tab = use_active_tab::<AppTab, ViewRoute>();
            Node::new()
                .child(Text(move || format!("ACTIVE_TAB:{:?}", active_tab.get())))
                .child(Outlet::new())
                .child(ModalHost::with_renderer::<ViewRoute, _>(|m| {
                    Text(format!("CUSTOM_MODAL:{}", m.to_path()))
                }))
        }))
    });

    let _ = surface.reconcile(FrameId(1));
    let nav = nav_slot.get().expect("nav");
    let tabs = tab_slot.get().expect("tab nav");

    surface.run_in_runtime(|| {
        nav.push(ViewRoute::Profile).expect("push on home tab");
        tabs.select_tab(AppTab::Docs).expect("switch to docs tab");
    });
    let _ = surface.reconcile(FrameId(2));
    let texts = collect_texts(surface.store());
    assert!(texts.iter().any(|t| t == "ACTIVE_TAB:Docs"), "{texts:?}");
    assert!(
        texts.iter().any(|t| t == "TAB_ROUTE:/docs/intro"),
        "{texts:?}"
    );

    // Open shared modal and return to Home tab -> stack preserved and modal stays active.
    surface.run_in_runtime(|| {
        nav.open_modal(ViewRoute::ConfirmModal {
            action: "save".into(),
        })
        .expect("open modal");
        tabs.select_tab(AppTab::Home).expect("back to home tab");
    });
    let _ = surface.reconcile(FrameId(3));
    let texts = collect_texts(surface.store());
    assert!(texts.iter().any(|t| t == "ACTIVE_TAB:Home"), "{texts:?}");
    assert!(
        texts.iter().any(|t| t == "TAB_ROUTE:/settings/profile"),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t == "CUSTOM_MODAL:/modal/confirm/save"),
        "{texts:?}"
    );
}

#[test]
fn view_router_rehydrates_from_state_slab_snapshot_and_history_backend() {
    // 1. Render initial surface, navigate to /issues/99?tab=files, and dump StateSlab snapshot.
    let nav_slot: Rc<Cell<Option<Navigator<ViewRoute>>>> = Rc::new(Cell::new(None));
    let nav_cap = Rc::clone(&nav_slot);
    let mut s1 = ReactiveSurface::new(SurfaceId::new(10, 0), move || {
        let adapter = WebHistoryAdapter::new("/app", MemoryHistoryBackend::new("/app/"));
        RouterProvider::new(ViewRoute::Home, |r| Text(format!("VIEW:{}", r.to_path())))
            .with_history(ViewRoute::Home, adapter)
            .child(nativeview_view::LazyChildren::new(move || {
                nav_cap.set(Some(use_router::<ViewRoute>()));
                Outlet::new()
            }))
    });
    let _ = s1.reconcile(FrameId(1));
    let nav = nav_slot.get().expect("nav1");
    surface_push(&mut s1, nav, ViewRoute::Issue {
        id: 99,
        tab: Some("files".into()),
    });
    let snapshot = s1.dump_all_state();

    // 2. Cold-restore a brand new ReactiveSurface with that StateSlab snapshot -> use_local_from
    //    must automatically rehydrate RouterState to /issues/99?tab=files on Frame 1!
    let mut s2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(11, 0), &snapshot, || {
        RouterProvider::new(ViewRoute::Home, |r| Text(format!("VIEW:{}", r.to_path())))
    })
    .expect("load StateSlab snapshot");
    let _ = s2.reconcile(FrameId(1));
    let texts = collect_texts(s2.store());
    assert!(
        texts.iter().any(|t| t == "VIEW:/issues/99?tab=files"),
        "RouterProvider must rehydrate from StateSlab snapshot via use_local_from: {texts:?}"
    );
}

fn surface_push(surface: &mut ReactiveSurface, nav: Navigator<ViewRoute>, route: ViewRoute) {
    surface.run_in_runtime(|| {
        nav.push(route).expect("push");
    });
    let _ = surface.reconcile(FrameId(2));
}
