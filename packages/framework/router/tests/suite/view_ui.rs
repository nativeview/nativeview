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

pub(crate) fn collect_texts(store: &NodeStore) -> Vec<String> {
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
        .retention(nativeview_router::RetentionPolicy::Unmount)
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
            .with_history(adapter)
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

#[test]
fn router_provider_and_tabs_drain_pending_urls_on_mount_url_received_and_rebind() {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use nativeview_abi::{
        InterfaceId, NvDirectHostEnv, NvModStatus, OwnedHostOps, SurfaceToken,
        NV_DIRECT_ABI_VERSION,
    };
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_engine::RuntimeApp;
    use nativeview_host_services::ServiceSlots;
    use nativeview_linking::{
        box_linking_host_ops, LinkingBackend, LinkingService, MemoryLinking, NvModLinkingHostOps,
        NV_MOD_LINKING_SCHEMA_HASH,
    };

    // 1. Bounded drain guard against a pathological infinite queue: MUST cap at MAX_PENDING_URLS.
    struct InfiniteLinking {
        calls: AtomicUsize,
    }
    impl LinkingBackend for InfiniteLinking {
        fn open_url(&self, _url: &str) -> Result<(), NvModStatus> {
            Ok(())
        }
        fn can_open_url(&self, _url: &str) -> Result<bool, NvModStatus> {
            Ok(true)
        }
        fn take_pending_url(&self) -> Result<Option<String>, NvModStatus> {
            let n = self.calls.fetch_add(1, Ordering::Relaxed);
            Ok(Some(format!("nv://app/issues/{n}")))
        }
        fn is_app_clip(&self) -> Result<bool, NvModStatus> {
            Ok(false)
        }
        fn present_app_clip_overlay(
            &self,
            _position: nativeview_linking::AppClipOverlayPosition,
        ) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn dismiss_app_clip_overlay(&self) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
    }
    let inf = Arc::new(InfiniteLinking {
        calls: AtomicUsize::new(0),
    });
    let inf_slots = ServiceSlots::builder()
        .set_value(LinkingService::new(Arc::clone(&inf)))
        .build();
    let drained = drain_pending_urls(None, Some(&inf_slots));
    assert_eq!(drained.len(), MAX_PENDING_URLS);
    assert_eq!(inf.calls.load(Ordering::Relaxed), MAX_PENDING_URLS);

    // 2. ServiceSlots-backed RouterProvider drains queued launch URLs on mount FIFO and ignores
    //    unmatched URLs silently.
    let mem = Arc::new(MemoryLinking::new());
    mem.enqueue_launch_url("https://untrusted.example/ignored")
        .expect("enqueue ignored");
    mem.enqueue_url("nv://app/settings/profile")
        .expect("enqueue profile");
    mem.enqueue_url("nv://app/issues/77?tab=diff")
        .expect("enqueue issue");
    let slots = Arc::new(
        ServiceSlots::builder()
            .set_value(LinkingService::new(Arc::clone(&mem)))
            .build(),
    );

    let cfg = DeepLinkConfig::new()
        .with_scheme("nv")
        .with_scheme_host("app");
    let slots_for_view = Arc::clone(&slots);
    let mut slots_surface = ReactiveSurface::new(SurfaceId::new(20, 0), move || {
        RouterProvider::new(ViewRoute::Home, |r| Text(format!("DL:{}", r.to_path())))
            .with_deep_links(cfg.clone())
            .with_service_slots(Arc::clone(&slots_for_view))
    });
    let _ = slots_surface.reconcile(FrameId(1));
    assert!(
        collect_texts(slots_surface.store())
            .iter()
            .any(|t| t == "DL:/issues/77?tab=diff"),
        "RouterProvider must drain queued ServiceSlots deep links FIFO on mount: {:?}",
        collect_texts(slots_surface.store())
    );
    assert_eq!(mem.take_pending_url().unwrap(), None);

    // 3. Direct-FFI ReactiveRuntimeApp + RouterProvider: mount/bind drain, live `url_received`,
    //    coalesced wake-ups, and rebind drain of URLs queued while unbound.
    struct MockDirectLinkingHost {
        linking: Arc<MemoryLinking>,
        ops: OwnedHostOps<NvModLinkingHostOps>,
    }
    unsafe extern "C" fn get_ops(
        ctx: *mut c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const c_void {
        if ctx.is_null() {
            return std::ptr::null();
        }
        // SAFETY: `ctx` is a live `Box<MockDirectLinkingHost>` pointer registered for the test duration.
        let host = unsafe { &*(ctx as *const MockDirectLinkingHost) };
        if interface_id == InterfaceId(NV_MOD_LINKING_SERVICE_ID.raw())
            && schema_hash == NV_MOD_LINKING_SCHEMA_HASH
            && std::mem::size_of::<NvModLinkingHostOps>() >= expected_size
        {
            return host.ops.as_ptr().cast();
        }
        std::ptr::null()
    }
    impl MockDirectLinkingHost {
        fn new() -> Box<Self> {
            let linking = Arc::new(MemoryLinking::new());
            let ops = box_linking_host_ops(Arc::clone(&linking));
            Box::new(Self { linking, ops })
        }
        fn env(&self) -> NvDirectHostEnv {
            NvDirectHostEnv {
                abi_version: NV_DIRECT_ABI_VERSION,
                struct_size: std::mem::size_of::<NvDirectHostEnv>() as u32,
                surface: SurfaceToken::new(SurfaceId::ROOT, 1),
                env_ctx: (self as *const Self).cast_mut().cast(),
                get_host_ops: Some(get_ops),
                alloc_async_slot: None,
                cancel_async_slot: None,
                async_done: None,
                wake: None,
            }
        }
    }

    let host = MockDirectLinkingHost::new();
    host.linking
        .enqueue_launch_url("nv://app/docs/getting-started")
        .expect("enqueue launch");

    let cfg_direct = DeepLinkConfig::new()
        .with_scheme("nv")
        .with_scheme_host("app");
    let mut app = ReactiveRuntimeApp::new(ReactiveSurface::new(SurfaceId::ROOT, move || {
        RouterProvider::new(ViewRoute::Home, |r| Text(format!("DIRECT:{}", r.to_path())))
            .with_deep_links(cfg_direct.clone())
    }));
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(1));
    assert!(
        collect_texts(app.surface().store())
            .iter()
            .any(|t| t == "DIRECT:/docs/getting-started"),
        "RouterProvider must drain launch URL on bind/mount: {:?}",
        collect_texts(app.surface().store())
    );
    assert_eq!(host.linking.take_pending_url().unwrap(), None);

    // Live `EVENT_URL_RECEIVED` drains multiple coalesced URLs FIFO.
    host.linking
        .enqueue_url("nv://app/settings/profile")
        .expect("enqueue profile");
    host.linking
        .enqueue_url("nv://app/issues/404")
        .expect("enqueue 404");
    app.dispatch_direct_event(NV_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &[]);
    let _ = app.surface_mut().reconcile(FrameId(2));
    assert!(
        collect_texts(app.surface().store())
            .iter()
            .any(|t| t == "DIRECT:/issues/404"),
        "live EVENT_URL_RECEIVED must drain queued URLs: {:?}",
        collect_texts(app.surface().store())
    );
    // Coalesced follow-up wake-up with empty queue is a clean no-op.
    app.dispatch_direct_event(NV_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &[]);
    let _ = app.surface_mut().reconcile(FrameId(3));
    assert!(
        collect_texts(app.surface().store())
            .iter()
            .any(|t| t == "DIRECT:/issues/404")
    );

    // URL queued while unbound drains once on rebind.
    app.bind_direct_host_sync(None);
    let _ = app.surface_mut().reconcile(FrameId(4));
    host.linking
        .enqueue_url("nv://app/settings/profile")
        .expect("enqueue while unbound");
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(5));
    assert!(
        collect_texts(app.surface().store())
            .iter()
            .any(|t| t == "DIRECT:/settings/profile"),
        "rebind must drain URL queued while unbound: {:?}",
        collect_texts(app.surface().store())
    );
    assert_eq!(host.linking.take_pending_url().unwrap(), None);

    // 4. `Tabs::with_deep_links` drains on mount and on live `EVENT_URL_RECEIVED`.
    let tabs_host = MockDirectLinkingHost::new();
    tabs_host
        .linking
        .enqueue_launch_url("nv://app/issues/88")
        .expect("enqueue tabs launch");
    let cfg_tabs = DeepLinkConfig::new()
        .with_scheme("nv")
        .with_scheme_host("app");
    let mut tabs_app = ReactiveRuntimeApp::new(ReactiveSurface::new(SurfaceId::ROOT, move || {
        Tabs::new(
            vec![
                TabSpec::new(AppTab::Home, "home", ViewRoute::Home),
                TabSpec::new(AppTab::Docs, "docs", ViewRoute::Docs { slug: "intro".into() }),
            ],
            AppTab::Home,
            |r| Text(format!("TABS:{}", r.to_path())),
        )
        .with_deep_links(cfg_tabs.clone())
    }));
    tabs_app.bind_direct_host_sync(Some(tabs_host.env()));
    let _ = tabs_app.surface_mut().reconcile(FrameId(1));
    assert!(
        collect_texts(tabs_app.surface().store())
            .iter()
            .any(|t| t == "TABS:/issues/88"),
        "Tabs must drain launch URL on mount: {:?}",
        collect_texts(tabs_app.surface().store())
    );

    tabs_host
        .linking
        .enqueue_url("nv://app/docs/mobile-nav")
        .expect("enqueue live tab url");
    tabs_app.dispatch_direct_event(NV_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, 0, &[]);
    let _ = tabs_app.surface_mut().reconcile(FrameId(2));
    assert!(
        collect_texts(tabs_app.surface().store())
            .iter()
            .any(|t| t == "TABS:/docs/mobile-nav"),
        "Tabs must drain live EVENT_URL_RECEIVED: {:?}",
        collect_texts(tabs_app.surface().store())
    );
    assert_eq!(tabs_host.linking.take_pending_url().unwrap(), None);
}
