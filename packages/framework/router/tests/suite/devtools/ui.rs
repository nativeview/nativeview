//! Interactive `PluginSurfaceView` `NV02` UI roundtrips, node-attached `Elements` inspector,
//! and live `RouterProvider::with_devtools()` + `DevToolsAgent` E2E tests.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::Waker;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsAgent, DevToolsContext, DevToolsPlugin, DevToolsRequest, DevToolsResponse,
    PluginSurfaceFrame, PluginUiEvent, PluginValue, ReadOnlyStore,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_router::{
    router_devtools_plugin, GuardDecision, Link, ModalHost, Outlet, Routable, RouterNodeKind,
    RouterProvider, RouterState, ROUTER_PLUGIN_ID,
};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::DebugId;
use nativeview_test_support::text::live_texts;
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::{Node, ReactiveSurface, Text};

use super::{decode_frame_texts, find_by_test_id, make_inspect_ctx, TestRoute};

#[test]
fn plugin_surface_view_nv02_roundtrip_drives_back_forward_jump_pop_modal_and_clear_log() {
    let mut state = RouterState::new(TestRoute::Home);
    state.add_guard_fn(|ctx| match ctx.to {
        TestRoute::Admin => GuardDecision::Redirect(TestRoute::Login),
        TestRoute::Blocked => GuardDecision::Block,
        _ => GuardDecision::Allow,
    });
    state
        .push(TestRoute::Issue {
            id: 42,
            tab: Some("comments".into()),
            sort: None,
            section: None,
        })
        .unwrap();
    state.push(TestRoute::Admin).unwrap();
    let _ = state.push(TestRoute::Blocked);
    state.open_modal(TestRoute::ComposeModal).unwrap();
    state.open_modal(TestRoute::ConfirmModal).unwrap();

    let router = Rc::new(RefCell::new(state));
    let mut plugin = router_devtools_plugin(Rc::clone(&router));

    let inspected = NodeStore::new();
    let pctx = make_inspect_ctx(&inspected, true);
    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    assert!(frame0.reset);
    assert!(!frame0.nv02_bytes.is_empty());

    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let frame_slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        frame_slot_init.set(Some(sig));
        PluginSurfaceView::new("router-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    let texts = live_texts(host.store());
    assert!(texts.iter().any(|t| t == "/login"), "texts: {texts:?}");
    assert!(texts.iter().any(|t| t == "Depth: 3"), "texts: {texts:?}");
    assert!(texts.iter().any(|t| t == "Modals: 2"), "texts: {texts:?}");
    assert!(
        texts.iter().any(|t| t == "GuardRedirect"),
        "expected GuardRedirect badge in log: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "GuardReject"),
        "expected GuardReject badge in log: {texts:?}"
    );

    let mut frame_no = 2u64;
    let mut click_and_apply =
        |host: &mut ReactiveSurface, plugin: &mut dyn DevToolsPlugin, tid: &str| {
            let btn = find_by_test_id(host.store(), tid)
                .unwrap_or_else(|| panic!("mirrored node with test_id `{tid}` not found"));
            let mut batch = EventBatchBuf::new();
            batch.push_press(
                SurfaceId::from_raw_or_null(1),
                btn,
                TimestampUs(frame_no * 1000),
                4.0,
                4.0,
            );
            host.dispatch_events(batch.as_validated());
            let forwarded = pending_ev
                .borrow_mut()
                .take()
                .unwrap_or_else(|| panic!("click on `{tid}` must forward PluginUiEvent"));
            let delta = plugin
                .dispatch_ui_event(&forwarded, &pctx)
                .expect("dispatch_ui_event delta");
            assert!(!delta.reset);
            host.run_in_runtime(|| {
                frame_slot.get().unwrap().set(Some(delta));
            });
            host.reconcile(FrameId(frame_no));
            frame_no += 1;
        };

    // 1. Click Back -> lands on /issues/42?tab=comments and exposes params/query in UI!
    click_and_apply(&mut host, &mut plugin, "nv-router-dt-back");
    assert_eq!(router.borrow().cursor(), 1);
    assert!(router.borrow().can_go_forward());
    let texts = live_texts(host.store());
    assert!(
        texts.iter().any(|t| t == "/issues/42?tab=comments"),
        "after Back: {texts:?}"
    );
    assert!(texts.iter().any(|t| t == ":id"), "path param key: {texts:?}");
    assert!(texts.iter().any(|t| t == "42"), "path param value: {texts:?}");
    assert!(texts.iter().any(|t| t == "?tab"), "query param key: {texts:?}");
    assert!(
        texts.iter().any(|t| t == "comments"),
        "query param value: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "Forward: Yes"),
        "forward badge: {texts:?}"
    );

    // 2. Click Forward -> returns to /login!
    click_and_apply(&mut host, &mut plugin, "nv-router-dt-forward");
    assert_eq!(router.borrow().cursor(), 2);
    assert!(live_texts(host.store()).iter().any(|t| t == "/login"));

    // 3. Click History Stack entry #0 -> jumps directly to `/` (Home)!
    click_and_apply(&mut host, &mut plugin, "nv-router-dt-history-0");
    assert_eq!(router.borrow().cursor(), 0);
    assert_eq!(router.borrow().current_route(), &TestRoute::Home);
    assert!(live_texts(host.store()).iter().any(|t| t == "Home"));

    // 4. Click Pop Modal & inline Dismiss button -> dismisses both modals!
    click_and_apply(&mut host, &mut plugin, "nv-router-dt-pop-modal");
    assert_eq!(router.borrow().modals().len(), 1);
    assert!(live_texts(host.store()).iter().any(|t| t == "Modals: 1"));

    click_and_apply(&mut host, &mut plugin, "nv-router-dt-modal-dismiss");
    assert!(router.borrow().modals().is_empty());
    assert!(live_texts(host.store())
        .iter()
        .any(|t| t == "No active modals."));

    // 5. Click Clear Log -> clears event ring buffer and renders empty state!
    click_and_apply(&mut host, &mut plugin, "nv-router-dt-clear-log");
    assert!(router.borrow().event_log().is_empty());
    assert!(live_texts(host.store())
        .iter()
        .any(|t| t == "No navigation events recorded yet."));

    // 6. External navigation + poll_ui (also toggling dark_mode -> light) updates mirrored UI.
    router
        .borrow_mut()
        .push(TestRoute::Docs {
            slug: "polled".into(),
        })
        .unwrap();
    let light_ctx = make_inspect_ctx(&inspected, false);
    let polled = plugin.poll_ui(&light_ctx).expect("poll_ui delta");
    host.run_in_runtime(|| {
        frame_slot.get().unwrap().set(Some(polled));
    });
    host.reconcile(FrameId(frame_no));
    assert!(live_texts(host.store())
        .iter()
        .any(|t| t == "/docs/polled"));
}

#[test]
fn node_inspector_and_live_router_provider_with_devtools_integrate_with_agent() {
    let mut state = RouterState::new(TestRoute::Home);
    state
        .push(TestRoute::Issue {
            id: 7,
            tab: None,
            sort: None,
            section: None,
        })
        .unwrap();
    let router = Rc::new(RefCell::new(state));
    let mut plugin = router_devtools_plugin(Rc::clone(&router));

    let mut app_store = NodeStore::new();
    let (plain_id, outlet_id, link_id, explicit_id) = {
        let mut tx = app_store.tx();
        let plain = tx.create();
        tx.edit::<DebugId>(plain).test_id("unrelated-card");
        let outlet = tx.create();
        tx.edit::<DebugId>(outlet).test_id("nv-router-outlet");
        let link = tx.create();
        tx.edit::<DebugId>(link).test_id("nv-router-link:/docs/guide");
        let explicit = tx.create();
        tx.commit_into(&mut ChangeSet::default());
        (plain, outlet, link, explicit)
    };
    plugin.track_node(explicit_id, RouterNodeKind::Outlet, None);

    let pctx = make_inspect_ctx(&app_store, true);
    assert!(
        plugin.render_node_section(plain_id, &pctx).is_none(),
        "unrelated node must not get a router inspector section"
    );

    let outlet_frame = plugin
        .render_node_section(outlet_id, &pctx)
        .expect("outlet node inspector frame");
    let outlet_texts = decode_frame_texts(outlet_frame);
    assert!(outlet_texts.iter().any(|t| t == "Outlet"), "{outlet_texts:?}");
    assert!(
        outlet_texts.iter().any(|t| t == "/issues/7"),
        "{outlet_texts:?}"
    );
    assert!(outlet_texts.iter().any(|t| t == "2"), "{outlet_texts:?}");

    let link_frame = plugin
        .render_node_section(link_id, &pctx)
        .expect("link node inspector frame");
    let link_texts = decode_frame_texts(link_frame);
    assert!(link_texts.iter().any(|t| t == "Link"), "{link_texts:?}");
    assert!(
        link_texts.iter().any(|t| t == "/docs/guide"),
        "{link_texts:?}"
    );

    let explicit_frame = plugin
        .render_node_section(explicit_id, &pctx)
        .expect("explicitly tracked node inspector frame");
    let explicit_texts = decode_frame_texts(explicit_frame);
    assert!(
        explicit_texts.iter().any(|t| t == "/issues/7"),
        "{explicit_texts:?}"
    );

    // Live `RouterProvider::with_devtools()` + `Outlet` + `Link` + `ModalHost` driven via
    // `DevToolsAgent`.
    let mut app_surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        RouterProvider::new(TestRoute::Home, |route: &TestRoute| match route {
            TestRoute::Home => Node::new()
                .test_id("home-screen")
                .child(Text("Home Screen"))
                .child(
                    Link::new(
                        TestRoute::Docs {
                            slug: "live".into(),
                        },
                        Text("Go Docs"),
                    )
                    .test_id("nav-docs-link"),
                ),
            TestRoute::Docs { slug } => Node::new()
                .test_id("docs-screen")
                .child(Text(format!("Docs: {slug}"))),
            other => Node::new().child(Text(other.to_path())),
        })
        .with_modal(|m: &TestRoute| Node::new().test_id("modal-body").child(Text(m.to_path())))
        .with_devtools()
        .child(Node::new().child(Outlet::new()).child(ModalHost::new()))
    });
    app_surface.reconcile(FrameId(1));

    let mut agent = DevToolsAgent::new();
    let ctx = DevToolsContext::noop(Viewport::default());
    let mut ro = ReadOnlyStore(app_surface.store());

    let (list_resp, _) = agent.handle(&DevToolsRequest::ListPlugins, &mut ro, &ctx);
    match list_resp {
        DevToolsResponse::PluginList(metas) => {
            assert!(metas.iter().any(|m| m.id == ROUTER_PLUGIN_ID));
        }
        other => panic!("expected PluginList, got {other:?}"),
    }

    let home_nid = find_by_test_id(app_surface.store(), "home-screen").expect("home-screen");
    let link_nid = find_by_test_id(app_surface.store(), "nav-docs-link").expect("nav-docs-link");

    let (home_sec, _) = agent.handle(
        &DevToolsRequest::RenderPluginNodeSection {
            plugin_id: ROUTER_PLUGIN_ID.to_owned(),
            node_id: home_nid.raw(),
            dark_mode: true,
        },
        &mut ro,
        &ctx,
    );
    let DevToolsResponse::PluginFrame(home_frame) = home_sec else {
        panic!("expected PluginFrame for tracked Outlet node");
    };
    assert!(!home_frame.nv02_bytes.is_empty());
    let home_texts = decode_frame_texts(home_frame);
    assert!(home_texts.iter().any(|t| t == "Outlet"), "{home_texts:?}");
    assert!(home_texts.iter().any(|t| t == "/"), "{home_texts:?}");

    let (link_sec, _) = agent.handle(
        &DevToolsRequest::RenderPluginNodeSection {
            plugin_id: ROUTER_PLUGIN_ID.to_owned(),
            node_id: link_nid.raw(),
            dark_mode: true,
        },
        &mut ro,
        &ctx,
    );
    let DevToolsResponse::PluginFrame(link_frame) = link_sec else {
        panic!("expected PluginFrame for tracked Link node");
    };
    let link_texts = decode_frame_texts(link_frame);
    assert!(link_texts.iter().any(|t| t == "Link"), "{link_texts:?}");
    assert!(
        link_texts.iter().any(|t| t == "/docs/live"),
        "{link_texts:?}"
    );

    let (inv_resp, _) = agent.handle(
        &DevToolsRequest::InvokePluginAction {
            plugin_id: ROUTER_PLUGIN_ID.to_owned(),
            action: "navigate".to_owned(),
            args: vec![("path".to_owned(), PluginValue::str("/docs/from-devtools"))],
        },
        &mut ro,
        &ctx,
    );
    assert!(matches!(inv_resp, DevToolsResponse::PluginData { .. }));

    let _ = app_surface.poll_work(Waker::noop());
    app_surface.reconcile(FrameId(2));
    assert!(live_texts(app_surface.store())
        .iter()
        .any(|t| t == "Docs: from-devtools"));
}
