//! Integration tests for Slice 4D: Router DevTools telemetry ring buffer, headless
//! `snapshot()` / `invoke()` actions, interactive `PluginSurfaceView` `NV02` UI roundtrips,
//! node-attached `Elements` inspector, and live `RouterProvider::with_devtools()` integration.

mod ui;

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_router::{
    define_routes, router_devtools_plugin, router_devtools_plugin_with_deeplink, DeepLinkConfig,
    GuardDecision, NavigationError, Routable, RouterEventKind, RouterEventLog, RouterState,
    TabRouterState, TabSpec, ROUTER_PLUGIN_ID,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

define_routes! {
    pub(super) enum TestRoute {
        #[route("/", title = "Home")]
        Home,
        #[route("/issues/:id", title = "Issue")]
        Issue {
            id: u64,
            #[query]
            tab: Option<String>,
            #[query]
            sort: Option<String>,
            #[fragment]
            section: Option<String>,
        },
        #[route("/docs/*slug", title = "Docs")]
        Docs { slug: String },
        #[route("/admin", title = "Admin")]
        Admin,
        #[route("/login", title = "Login")]
        Login,
        #[route("/blocked", title = "Blocked")]
        Blocked,
        #[route("/cycle-a", title = "Cycle A")]
        CycleA,
        #[route("/cycle-b", title = "Cycle B")]
        CycleB,
        #[route("/compose", title = "Compose Modal")]
        ComposeModal,
        #[route("/confirm", title = "Confirm Modal")]
        ConfirmModal,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DemoTab {
    Feed,
    Settings,
}

pub(super) fn store_texts(store: &NodeStore) -> Vec<String> {
    store
        .live_nodes()
        .filter_map(|id| store.try_row::<TextContent>(id).map(|t| t.text().to_owned()))
        .collect()
}

pub(super) fn find_by_test_id(store: &NodeStore, tid: &str) -> Option<NodeId> {
    store
        .live_nodes()
        .find(|&id| store.try_row::<DebugId>(id).is_some_and(|d| d.test_id() == tid))
}

pub(super) fn make_inspect_ctx(store: &NodeStore, dark_mode: bool) -> PluginInspectContext<'_> {
    PluginInspectContext {
        store,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode,
    }
}

pub(super) fn decode_frame_texts(frame: PluginSurfaceFrame) -> Vec<String> {
    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(77), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame));
        PluginSurfaceView::new("frame-host", sig, |_| {}).inline_section()
    });
    host.reconcile(FrameId(1));
    store_texts(host.store())
}

#[test]
fn event_ring_buffer_bounds_evicts_oldest_and_preserves_monotonic_seq() {
    let mut log = RouterEventLog::with_capacity(3);
    assert!(log.is_empty());
    assert_eq!(log.capacity(), 3);

    for i in 1..=5u64 {
        let seq = log.record(
            RouterEventKind::Push,
            format!("/p/{}", i - 1),
            format!("/p/{i}"),
            format!("step {i}"),
        );
        assert_eq!(seq, i);
    }

    assert_eq!(log.len(), 3);
    let seqs: Vec<u64> = log.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![3, 4, 5]);

    log.clear();
    assert!(log.is_empty());
    let next_seq = log.record(RouterEventKind::Pop, "/p/5", "/p/4", "after clear");
    assert_eq!(next_seq, 6);
}

#[test]
fn router_state_records_all_navigation_and_guard_event_kinds() {
    let mut router = RouterState::new(TestRoute::Home);
    router.add_guard_fn(|ctx| match ctx.to {
        TestRoute::Admin => GuardDecision::Redirect(TestRoute::Login),
        TestRoute::Blocked => GuardDecision::Block,
        TestRoute::CycleA => GuardDecision::Redirect(TestRoute::CycleB),
        TestRoute::CycleB => GuardDecision::Redirect(TestRoute::CycleA),
        _ => GuardDecision::Allow,
    });

    router
        .push(TestRoute::Issue {
            id: 42,
            tab: Some("comments".into()),
            sort: None,
            section: None,
        })
        .unwrap();
    router
        .replace(TestRoute::Docs {
            slug: "guide/intro".into(),
        })
        .unwrap();
    router.push(TestRoute::Login).unwrap();
    router.go(-1).unwrap();
    router.go(1).unwrap();
    router.pop().unwrap();
    router.open_modal(TestRoute::ComposeModal).unwrap();
    router.dismiss_modal().unwrap();
    router.apply_deep_link(TestRoute::Home).unwrap();
    router.push(TestRoute::Admin).unwrap();
    assert_eq!(router.current_route(), &TestRoute::Login);
    assert_eq!(router.push(TestRoute::Blocked), Err(NavigationError::Blocked));
    assert!(matches!(
        router.push(TestRoute::CycleA),
        Err(NavigationError::RedirectCycle { .. })
    ));

    let kinds: Vec<RouterEventKind> = router.event_log().iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        vec![
            RouterEventKind::Push,
            RouterEventKind::Replace,
            RouterEventKind::Push,
            RouterEventKind::Back,
            RouterEventKind::Forward,
            RouterEventKind::Pop,
            RouterEventKind::ModalPush,
            RouterEventKind::ModalPop,
            RouterEventKind::DeepLink,
            RouterEventKind::GuardRedirect,
            RouterEventKind::Push,
            RouterEventKind::GuardReject,
            RouterEventKind::GuardReject,
        ]
    );

    let redirect_ev = router
        .event_log()
        .iter()
        .find(|e| e.kind == RouterEventKind::GuardRedirect)
        .unwrap();
    assert_eq!(redirect_ev.from_path, "/admin");
    assert_eq!(redirect_ev.to_path, "/login");

    let rejects: Vec<_> = router
        .event_log()
        .iter()
        .filter(|e| e.kind == RouterEventKind::GuardReject)
        .collect();
    assert_eq!(rejects.len(), 2);
    assert_eq!(rejects[0].to_path, "/blocked");
    assert!(rejects[0].detail.contains("blocked"));
    assert_eq!(rejects[1].to_path, "/cycle-a");
    assert!(rejects[1].detail.contains("redirect cycle"));
}

#[test]
fn tab_router_state_records_tab_switches_nested_nav_modals_and_guards() {
    let mut tabs = TabRouterState::with_specs(
        vec![
            TabSpec::new(DemoTab::Feed, "feed", TestRoute::Home),
            TabSpec::new(DemoTab::Settings, "settings", TestRoute::Login),
        ],
        DemoTab::Feed,
    )
    .unwrap();
    tabs.add_guard_fn(|ctx| match ctx.to {
        TestRoute::Blocked => GuardDecision::Block,
        _ => GuardDecision::Allow,
    });

    tabs.push(TestRoute::Docs {
        slug: "start".into(),
    })
    .unwrap();
    assert_eq!(tabs.push(TestRoute::Blocked), Err(NavigationError::Blocked));
    tabs.select_tab(DemoTab::Settings).unwrap();
    tabs.open_modal(TestRoute::ComposeModal).unwrap();
    tabs.dismiss_modal().unwrap();

    let kinds: Vec<RouterEventKind> = tabs.event_log().iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        vec![
            RouterEventKind::Push,
            RouterEventKind::GuardReject,
            RouterEventKind::Replace,
            RouterEventKind::ModalPush,
            RouterEventKind::ModalPop,
        ]
    );
    assert!(tabs.event_log().iter().next().unwrap().detail.contains("tab: feed"));
    assert!(tabs.event_log().iter().nth(2).unwrap().detail.contains("settings"));

    let shared_tabs = Rc::new(RefCell::new(tabs));
    let mut plugin = router_devtools_plugin(Rc::clone(&shared_tabs));
    let inspected = NodeStore::new();
    let snap = plugin.snapshot(&make_inspect_ctx(&inspected, true));
    assert_eq!(snap.get("active_tab_id"), Some(&PluginValue::str("settings")));
    assert_eq!(snap.get("active_tab_index"), Some(&PluginValue::Int(1)));
    assert_eq!(snap.get("tab_count"), Some(&PluginValue::Int(2)));
}

#[test]
fn headless_snapshot_and_all_invoke_actions_work_end_to_end() {
    let mut initial = RouterState::new(TestRoute::Home);
    initial.add_guard_fn(|ctx| match ctx.to {
        TestRoute::Admin => GuardDecision::Redirect(TestRoute::Login),
        TestRoute::Blocked => GuardDecision::Block,
        _ => GuardDecision::Allow,
    });
    initial
        .push(TestRoute::Issue {
            id: 42,
            tab: Some("comments".into()),
            sort: Some("asc".into()),
            section: Some("reply-3".into()),
        })
        .unwrap();
    initial.open_modal(TestRoute::ComposeModal).unwrap();

    let router = Rc::new(RefCell::new(initial));
    let deeplink_cfg = DeepLinkConfig::new()
        .with_scheme("nv")
        .with_scheme_host("app")
        .with_universal_host("app.example.com");
    let mut plugin = router_devtools_plugin_with_deeplink(Rc::clone(&router), deeplink_cfg);

    let meta = plugin.meta();
    assert_eq!(meta.id, ROUTER_PLUGIN_ID);
    assert_eq!(meta.title, "Router");
    assert_eq!(meta.category, "navigation");
    assert!(meta.has_ui);
    assert!(meta.has_node_inspector);
    let action_names: Vec<&str> = meta.actions.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        action_names,
        vec![
            "navigate",
            "replace",
            "back",
            "forward",
            "pop_modal",
            "test_deeplink",
            "clear_log"
        ]
    );

    let inspected = NodeStore::new();
    let pctx = make_inspect_ctx(&inspected, true);

    let snap = plugin.snapshot(&pctx);
    assert_eq!(
        snap.get("current_path"),
        Some(&PluginValue::str("/issues/42?tab=comments&sort=asc#reply-3"))
    );
    assert_eq!(snap.get("route_title"), Some(&PluginValue::str("Issue")));
    assert_eq!(snap.get("route_variant"), Some(&PluginValue::str("Issue")));
    assert_eq!(
        snap.get("route_pattern"),
        Some(&PluginValue::str("/issues/:id"))
    );
    assert_eq!(
        snap.get("params").and_then(|p| p.get("id")),
        Some(&PluginValue::str("42"))
    );
    assert_eq!(
        snap.get("query").and_then(|q| q.get("tab")),
        Some(&PluginValue::str("comments"))
    );
    assert_eq!(
        snap.get("query").and_then(|q| q.get("sort")),
        Some(&PluginValue::str("asc"))
    );
    assert_eq!(snap.get("fragment"), Some(&PluginValue::str("reply-3")));
    assert_eq!(snap.get("cursor"), Some(&PluginValue::Int(1)));
    assert_eq!(snap.get("depth"), Some(&PluginValue::Int(2)));
    assert_eq!(snap.get("can_go_back"), Some(&PluginValue::Bool(true)));
    assert_eq!(snap.get("can_go_forward"), Some(&PluginValue::Bool(false)));
    assert_eq!(snap.get("modal_depth"), Some(&PluginValue::Int(1)));

    let nav_res = plugin
        .invoke(
            "navigate",
            &[("path".into(), PluginValue::str("/docs/guide/routing"))],
            &pctx,
        )
        .expect("navigate");
    assert_eq!(
        nav_res.get("path"),
        Some(&PluginValue::str("/docs/guide/routing"))
    );
    assert_eq!(nav_res.get("depth"), Some(&PluginValue::Int(3)));

    let rep_res = plugin
        .invoke(
            "replace",
            &[("path".into(), PluginValue::str("/docs/api/router"))],
            &pctx,
        )
        .expect("replace");
    assert_eq!(
        rep_res.get("path"),
        Some(&PluginValue::str("/docs/api/router"))
    );
    assert_eq!(rep_res.get("depth"), Some(&PluginValue::Int(3)));

    let back_res = plugin.invoke("back", &[], &pctx).expect("back");
    assert_eq!(
        back_res.get("can_go_forward"),
        Some(&PluginValue::Bool(true))
    );
    assert_eq!(router.borrow().cursor(), 1);

    let fwd_res = plugin.invoke("forward", &[], &pctx).expect("forward");
    assert_eq!(
        fwd_res.get("path"),
        Some(&PluginValue::str("/docs/api/router"))
    );
    assert_eq!(router.borrow().cursor(), 2);

    let pop_res = plugin.invoke("pop_modal", &[], &pctx).expect("pop_modal");
    assert_eq!(pop_res.get("modal_depth"), Some(&PluginValue::Int(0)));
    assert!(plugin.invoke("pop_modal", &[], &pctx).is_err());

    let probe = plugin
        .invoke(
            "test_deeplink",
            &[("url".into(), PluginValue::str("nv://app/issues/7?tab=diff"))],
            &pctx,
        )
        .expect("test_deeplink probe");
    assert_eq!(probe.get("matched"), Some(&PluginValue::Bool(true)));
    assert_eq!(probe.get("navigated"), Some(&PluginValue::Bool(false)));
    assert_eq!(
        probe.get("route_path"),
        Some(&PluginValue::str("/issues/7?tab=diff"))
    );
    assert_eq!(
        probe.get("origin"),
        Some(&PluginValue::str("custom_scheme:nv"))
    );
    assert_eq!(router.borrow().current_route().to_path(), "/docs/api/router");

    let bad_host = plugin
        .invoke(
            "test_deeplink",
            &[("url".into(), PluginValue::str("https://evil.example/issues/7"))],
            &pctx,
        )
        .expect("bad host returns diagnostic value");
    assert_eq!(bad_host.get("matched"), Some(&PluginValue::Bool(false)));
    assert!(bad_host.get("error").and_then(PluginValue::as_str).is_some());

    let dl_nav = plugin
        .invoke(
            "test_deeplink",
            &[
                (
                    "url".into(),
                    PluginValue::str("https://app.example.com/issues/99?tab=files"),
                ),
                ("navigate".into(), PluginValue::Bool(true)),
            ],
            &pctx,
        )
        .expect("test_deeplink navigate");
    assert_eq!(dl_nav.get("matched"), Some(&PluginValue::Bool(true)));
    assert_eq!(dl_nav.get("navigated"), Some(&PluginValue::Bool(true)));
    assert_eq!(
        dl_nav.get("final_path"),
        Some(&PluginValue::str("/issues/99?tab=files"))
    );
    assert_eq!(
        router.borrow().current_route().to_path(),
        "/issues/99?tab=files"
    );

    let err = plugin
        .invoke(
            "navigate",
            &[("path".into(), PluginValue::str("/blocked"))],
            &pctx,
        )
        .unwrap_err();
    assert!(err.contains("blocked"));
    assert!(router
        .borrow()
        .event_log()
        .iter()
        .any(|e| e.kind == RouterEventKind::GuardReject && e.to_path == "/blocked"));

    let cleared = plugin.invoke("clear_log", &[], &pctx).expect("clear_log");
    assert_eq!(cleared.get("cleared"), Some(&PluginValue::Bool(true)));
    assert!(router.borrow().event_log().is_empty());

    assert!(plugin.invoke("does_not_exist", &[], &pctx).is_err());
    assert!(plugin.invoke("navigate", &[], &pctx).is_err());
    assert!(plugin
        .invoke(
            "navigate",
            &[("path".into(), PluginValue::str("/nonexistent/route"))],
            &pctx
        )
        .is_err());

    let mut no_cfg_plugin = router_devtools_plugin(Rc::clone(&router));
    let fallback = no_cfg_plugin
        .invoke(
            "test_deeplink",
            &[("url".into(), PluginValue::str("/docs/fallback"))],
            &pctx,
        )
        .expect("fallback test_deeplink");
    assert_eq!(fallback.get("matched"), Some(&PluginValue::Bool(true)));
    assert_eq!(fallback.get("origin"), Some(&PluginValue::str("uri")));
}
