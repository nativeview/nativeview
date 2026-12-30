#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
use crate::session::*;
#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
use nativeview_abi::{InteractionEvent, TimestampUs, ROOT_NODE_ID};
#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
use nativeview_tables::TestIdExt;
#[cfg(any(
    not(target_arch = "wasm32"),
    all(feature = "app-studio", feature = "app-kitchen-sink", feature = "dev")
))]
#[allow(unused_imports)]
use nativeview_abi::SurfaceId;
#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
use nativeview_canvas::Canvas;
#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
use nativeview_image::{Image, ImageFit, ImageSrc, ImageSrcView};
#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
use nativeview_tables::tables::Interaction;
#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
use nativeview_backend_web::WebBackend;
#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
use nativeview_engine::{FrameTiming, HotPatchMsg, Viewport};

#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
fn press_test_id(session: &mut WebAppSession, test_id: &str, timestamp_us: u64) -> FrameTiming {
    let node_id = session.store().find_by_test_id(test_id)
        .expect("expected mounted node with requested test_id");
    let listens_press = session
        .store()
        .try_row::<Interaction>(node_id)
        .is_some_and(|i| i.listeners().contains(InteractionEvent::Press));
    assert!(
        listens_press,
        "node '{test_id}' (id={node_id}) should subscribe to InteractionEvent::Press"
    );
    session.backend_mut().with_pending_events(|evs| {
        evs.push_press(SurfaceId::ROOT, node_id, TimestampUs(timestamp_us), 16.0, 12.0);
    });
    session
        .pump_events()
        .expect("pump_events should succeed")
        .expect("pressing test_id should trigger an incremental frame")
}

#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
fn assert_valid_dom_html(html: &str) {
    assert!(
        html.starts_with("<div data-nv-id=\"1\""),
        "DOM root should be node 1 <div>"
    );
    assert!(html.ends_with("</div>"), "DOM HTML should close root </div>");
    for tag in ["div", "button", "span"] {
        let opens = html.matches(&format!("<{tag} ")).count();
        let closes = html.matches(&format!("</{tag}>")).count();
        assert_eq!(
            opens, closes,
            "unbalanced <{tag}> tags in rendered DOM HTML (opens={opens}, closes={closes})"
        );
    }
}

#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
#[test]
fn workbench_system_releases_the_launch_scheme_but_keeps_host_contrast() {
    use nativeview_abi::{ColorScheme, ContrastLevel, NvMapEntry, NvPropsRef, NvValue};
    use nativeview_interop::traits::HighContrast;
    use nativeview_tables::tables::{ColorSchemeHint, Visual};

    let app = crate::apps::kitchen_sink::descriptor();
    let props = [("theme".to_owned(), "light".to_owned())];
    let settings = app.host_theme_prop(&props).unwrap_or_default();
    settings.set((settings.get().0, Some(ContrastLevel::High)));
    let mut session = app.build_session(SurfaceId::ROOT, WebBackend::new(), Viewport::default());
    session.app_mut().bind_appearance_override(settings.clone());
    let entries = [NvMapEntry::new(&props[0].0, NvValue::from_str(&props[0].1))];
    // SAFETY: the prop and its strings live through the synchronous call.
    assert!(session.set_props(unsafe { NvPropsRef::from_slice(&entries) }));
    session.seed_high_contrast(false);
    session.seed_color_scheme(ColorScheme::Light);
    session.render_initial().expect("pinned");
    session.set_color_scheme(ColorScheme::Dark).expect("OS changed");
    let scheme = |s: &WebAppSession| {
        let root = s.store().get_by_test_id("kitchen-sink-root").expect("root");
        s.store().row::<Visual>(root).color_scheme()
    };
    assert_eq!(scheme(&session), ColorSchemeHint::Light);
    press_test_id(&mut session, "ks-workbench-toggle", 1000);
    press_test_id(&mut session, "ks-theme-mode-system", 2000);
    assert_eq!(scheme(&session), ColorSchemeHint::Dark);
    assert_eq!(settings.get(), (None, Some(ContrastLevel::High)));
    assert!(session.app().reactive_runtime().expect("runtime").traits().peek::<HighContrast>());
    session.set_color_scheme(ColorScheme::Light).expect("OS changed again");
    assert_eq!(scheme(&session), ColorSchemeHint::Light);
}

#[cfg(all(feature = "app-studio", feature = "app-kitchen-sink", feature = "dev"))]
#[test]
fn kitchen_sink_app_mounts_clicks_incrementally_and_resets() {
    let mut session =
        WebAppSession::new_kitchen_sink(SurfaceId::ROOT, WebBackend::new(), Viewport::default());
    let init = session.render_initial().unwrap();
    assert!(init.op_count > 0);
    assert!(init.mutation_count > 0);

    let html0 = session.render_html();
    assert!(html0.contains("NV Kitchen Sink"));
    assert!(html0.contains("Count: 0"));
    assert!(html0.contains("Increment +"));
    assert!(html0.contains("Reset"));

    for expected in 1..=2 {
        let timing = press_test_id(&mut session, "ks-counter-inc", expected as u64 * 1000);
        assert!(
            timing.mutation_count > 0 && timing.mutation_count < 24,
            "incremental click should only patch changed nodes, got {} mutations",
            timing.mutation_count
        );
        let html = session.render_html();
        assert!(html.contains(&format!("Count: {expected}")));
    }

    press_test_id(&mut session, "ks-counter-reset", 3000);
    assert!(session.render_html().contains("Count: 0"));
}

#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
#[test]
fn handles_hot_patch_frames_for_tier1_tier2_and_status() {
    let mut session =
        WebAppSession::new_kitchen_sink(SurfaceId::ROOT, WebBackend::new(), Viewport::default());
    session.render_initial().unwrap();

    // Tier-1: edits of the source, here none. An app without its places has to be built.
    let edits = nativeview_codec::NvEncode::encode_to_vec(&Vec::<u8>::new()).unwrap();
    let edits = HotPatchMsg::SourceEdits { generation: 3, edits };
    let act1 = session.handle_hot_patch_frame(&edits.to_bytes().unwrap());
    if cfg!(feature = "origins") {
        assert_eq!(act1, Ok(HotReloadAction::Patched { generation: 3, mutations: 0 }));
    } else {
        assert!(act1.is_err());
    }

    // Tier-2 DylibReload over a binary NV_HOT_PATCH frame.
    let reload = HotPatchMsg::DylibReload {
        generation: 4,
        base_generation: 3,
        dylib_path: "target/debug/libnativeview_example_kitchen_sink.dylib".into(),
        build_ms: 215,
        place_remap: vec![7, 8],
    };
    let act2 = session
        .handle_hot_patch_frame(&reload.to_bytes().unwrap())
        .unwrap();
    assert_eq!(
        act2,
        HotReloadAction::ReloadPage {
            generation: 4,
            base_generation: 3,
            dylib_path: "target/debug/libnativeview_example_kitchen_sink.dylib".into(),
            build_ms: 215,
            place_remap: vec![7, 8],
        }
    );

    // DevStatus over binary NV_HOT_PATCH wire frame.
    let status = HotPatchMsg::DevStatus {
        message: "watching examples/kitchen-sink/src".into(),
        latency_ms: 12,
    };
    let act3 = session
        .handle_hot_patch_frame(&status.to_bytes().unwrap())
        .unwrap();
    assert_eq!(
        act3,
        HotReloadAction::DevStatus {
            message: "watching examples/kitchen-sink/src".into(),
            latency_ms: 12,
        }
    );

    // Legacy JSON text, unknown variants, truncation and trailing bytes are all rejected.
    assert!(session
        .handle_hot_patch_frame(br#"{"type":"dev_status"}"#)
        .is_err());
    assert!(session.handle_hot_patch_frame(b"NV_HOT_PATCH\0\0\0\x02\xFF").is_err());
    let frame = status.to_bytes().unwrap();
    assert!(session
        .handle_hot_patch_frame(&frame[..frame.len() - 1])
        .is_err());
    let mut trailing = frame.clone();
    trailing.push(0);
    assert!(session.handle_hot_patch_frame(&trailing).is_err());

    // DevTools binary protocol roundtrip over HotPatchMsg::DebugRequest -> DebugResponse.
    use nativeview_engine::devtools::{DevToolsRequest, DevToolsResponse, WireValue};
    let tree_req = HotPatchMsg::DebugRequest {
        req_id: 9,
        payload: DevToolsRequest::GetTree { root: None, max_depth: 0 }.to_bytes().unwrap(),
    };
    let HotReloadAction::DebugResponse { req_id, payload } = session
        .handle_hot_patch_frame(&tree_req.to_bytes().unwrap())
        .unwrap()
    else {
        panic!("expected DebugResponse");
    };
    assert_eq!(req_id, 9);
    let DevToolsResponse::Tree(tree) = DevToolsResponse::from_bytes(&payload).unwrap() else {
        panic!("expected Tree response");
    };
    let btn = tree
        .nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some("ks-counter-inc"))
        .expect("ks-counter-inc in web DevTools tree");
    let set_req = HotPatchMsg::DebugRequest {
        req_id: 10,
        payload: DevToolsRequest::SetFieldOverride {
            node_id: btn.node_id.raw(),
            table: "nv.visual".into(),
            field: "background".into(),
            value: WireValue::None,
            raw_text: Some("#00cc88".into()),
        }
        .to_bytes()
        .unwrap(),
    };
    let HotReloadAction::DebugResponse { req_id: r2, payload: p2 } = session
        .handle_hot_patch_frame(&set_req.to_bytes().unwrap())
        .unwrap()
    else {
        panic!("expected DebugResponse");
    };
    assert_eq!(r2, 10);
    let set_resp = DevToolsResponse::from_bytes(&p2).unwrap();
    assert!(
        matches!(set_resp, DevToolsResponse::Ack { ok: true, .. }),
        "expected Ack, got {set_resp:?}"
    );
    assert_eq!(
        session.store().row::<nativeview_tables::tables::Visual>(btn.node_id).background(),
        nativeview_store::Rgba::rgb(0x00, 0xcc, 0x88)
    );
}

#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
#[test]
fn studio_workspace_mounts_interacts_and_time_travels() {
    let viewport = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 1.0,
    };
    let mut session =
        WebAppSession::new_studio_workspace(SurfaceId::ROOT, WebBackend::new(), viewport);

    let init = session.render_initial().unwrap();
    assert!(init.op_count > 0);
    assert!(init.mutation_count > 0);
    assert!(session.node_count() > 20);

    let html0 = session.render_html();
    assert_valid_dom_html(&html0);
    assert!(html0.contains("AETHER"));
    assert!(html0.contains("Issue Board"));
    assert!(html0.contains("NV STUDIO"));
    assert!(html0.contains("LIVE SYNC"));
    assert!(html0.contains("LAN QUIC"));
    assert!(html0.contains("AET-101"));
    assert!(html0.contains("Zero-copy EventRing ABI"));
    assert!(html0.contains("In Progress"));
    assert!(html0.contains("Done (1)"));
    assert!(html0.contains("Snapshot 1 / 1"));
    assert!(html0.contains("Workspace Boot"));

    let t_status = press_test_id(&mut session, "task-status-1", 1000);
    assert!(t_status.mutation_count > 0);
    let html_after_status = session.render_html();
    assert_valid_dom_html(&html_after_status);
    assert!(html_after_status.contains("Status -&gt; Done"));
    assert!(html_after_status.contains("Done (2)"));
    assert!(html_after_status.contains("Snapshot 2 / 2"));

    let nodes_before_nav = session.node_count();
    press_test_id(&mut session, "nav-engineering", 2000);
    assert_ne!(
        session.node_count(),
        nodes_before_nav,
        "switching views should add/remove nodes in the store"
    );
    let html_eng = session.render_html();
    assert_valid_dom_html(&html_eng);
    assert!(html_eng.contains("# engineering"));
    assert!(html_eng.contains("Single ABI drives all 4 hosts!"));
    assert!(html_eng.contains("QUICK REPLY"));
    assert!(html_eng.contains("Snapshot 3 / 3"));

    press_test_id(&mut session, "nav-metrics", 3000);
    let html_metrics = session.render_html();
    assert_valid_dom_html(&html_metrics);
    assert!(html_metrics.contains("Live Metrics"));
    assert!(html_metrics.contains("Node Batch #01"));
    assert!(html_metrics.contains("Snapshot 4 / 4"));

    press_test_id(&mut session, "accent-violet", 4000);
    let ssr_violet = session.render_ssr();
    assert_valid_dom_html(&ssr_violet.html);
    assert!(ssr_violet.html.contains("Accent -&gt; Violet"));
    let violet = nativeview_studio_workspace_app::theme::studio_theme(
        &nativeview_studio_workspace_app::StudioConfig::default(),
        nativeview_studio_workspace_app::AccentTheme::Violet,
        nativeview_studio_workspace_app::theme::Appearance::DARK,
    );
    let c = violet.status.accent.solid;
    let violet_solid = c.hex_rgb().to_string();
    assert!(ssr_violet.style_css.contains(&violet_solid), "violet accent {violet_solid} must paint");
    assert!(ssr_violet.html.contains("Snapshot 5 / 5"));

    press_test_id(&mut session, "tt-undo", 5000);
    let html_undo = session.render_html();
    assert_valid_dom_html(&html_undo);
    assert!(html_undo.contains("Snapshot 4 / 5"));
    assert!(html_undo.contains("Live Metrics"));

    press_test_id(&mut session, "tt-first", 6000);
    let html_first = session.render_html();
    assert_valid_dom_html(&html_first);
    assert!(html_first.contains("Snapshot 1 / 5"));
    assert!(html_first.contains("Workspace Boot"));
    assert!(html_first.contains("Issue Board"));
    assert!(html_first.contains("Done (1)"));

    press_test_id(&mut session, "tt-live", 7000);
    let html_live = session.render_html();
    assert_valid_dom_html(&html_live);
    assert!(html_live.contains("Snapshot 5 / 5"));
    assert!(html_live.contains("Accent -&gt; Violet"));
    assert!(html_live.contains("Live Metrics"));
}

#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev"
))]
#[test]
fn studio_workspace_full_parity_canvas_img_cmdk_stream_islands_and_mobile_resize() {
    let desktop_vp = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 2.0,
    };
    let mut session =
        WebAppSession::new_studio_workspace(SurfaceId::ROOT, WebBackend::new(), desktop_vp);
    session.render_initial().unwrap();

    // 1. Image avatar `<img>` carries `ImageFit::Cover`, `alt`, and PNG data-URI `src`.
    let avatar_id = session.store().find_by_test_id("task-avatar-1")
        .expect("expected task-avatar-1 image node");
    let avatar = session
        .store()
        .try_row::<Image>(avatar_id)
        .expect("task-avatar-1 should carry Image table");
    assert_eq!(avatar.fit(), ImageFit::Cover);
    let src = session
        .store()
        .resource::<ImageSrc>(avatar.src())
        .expect("image src resource");
    assert!(matches!(
        src,
        ImageSrcView::Url(u) if u.starts_with("data:image/png;base64,")
    ));
    assert!(!avatar.alt().is_empty());

    // 2. Board TextInput search + custom task create via `submit` (and empty submit is a safe no-op).
    use nativeview_text_input::TextInputEventBufExt;
    let search_id = session.store().find_by_test_id("board-search-input").unwrap();
    session.backend_mut().with_pending_events(|evs| {
        evs.push_text_change(SurfaceId::ROOT, search_id, TimestampUs(1000), "AppKit");
    });
    session.pump_events().unwrap().expect("search filter frame");
    let html_filtered = session.render_html();
    assert!(html_filtered.contains("AET-102"));
    assert!(!html_filtered.contains("AET-101"));
    press_test_id(&mut session, "board-search-clear", 1500);
    assert!(session.render_html().contains("AET-101"));

    session.backend_mut().with_pending_events(|evs| {
        evs.push_submit(SurfaceId::ROOT, ROOT_NODE_ID, TimestampUs(1600), "");
    });
    assert!(session.pump_events().unwrap().is_none());

    let new_task_id = session.store().find_by_test_id("board-new-task-input").unwrap();
    session.backend_mut().with_pending_events(|evs| {
        evs.push_text_change(SurfaceId::ROOT, new_task_id, TimestampUs(1700), "Web Canvas Parity");
    });
    session.pump_events().unwrap().expect("draft update");
    session.backend_mut().with_pending_events(|evs| {
        evs.push_submit(SurfaceId::ROOT, new_task_id, TimestampUs(1800), "Web Canvas Parity");
    });
    session.pump_events().unwrap().expect("submit custom task");
    assert!(session.render_html().contains("Web Canvas Parity"));

    // 3. Cmd+K palette open -> ARIA dialog/searchbox -> filter -> ArrowDown -> Enter -> Escape.
    assert!(session.dispatch_keydown("k", true, false).unwrap().is_some());
    assert!(session.store().find_by_test_id("command-palette").is_some());
    let pal_html = session.render_html();
    assert!(pal_html.contains("aria-label=\"Command Palette\""));
    assert!(pal_html.contains("role=\"dialog\""));
    assert!(pal_html.contains("role=\"searchbox\""));

    let pal_in = session.store().find_by_test_id("palette-input").unwrap();
    session.backend_mut().with_pending_events(|evs| {
        evs.push_text_change(SurfaceId::ROOT, pal_in, TimestampUs(2000), "Accent:");
    });
    session.pump_events().unwrap().expect("palette filter");
    assert!(session.dispatch_keydown("ArrowDown", false, false).unwrap().is_some());
    session.backend_mut().with_pending_events(|evs| {
        evs.push_submit(SurfaceId::ROOT, pal_in, TimestampUs(2050), "Accent:");
    });
    session.pump_events().unwrap().expect("palette submit");
    assert!(session.store().find_by_test_id("command-palette").is_none());
    // Shorter labels rank first: Cyan, Green, Amber, Violet.
    assert!(session.render_html().contains("Accent -&gt; Green"));

    assert!(session.dispatch_keydown("k", false, true).unwrap().is_some());
    assert!(session.store().find_by_test_id("command-palette").is_some());
    // Escape is no listener's: the app raises a close request and the browser closes the modal
    // `<dialog>` natively, delivering the target-only `close` the session dispatches.
    let _ = session.dispatch_keydown("Escape", false, false).unwrap();
    let palette = session.store().find_by_test_id("command-palette").expect("palette open");
    session.backend_mut().with_pending_events(|evs| {
        evs.push_custom_with_flags(
            SurfaceId::ROOT,
            palette,
            TimestampUs(2100),
            "close",
            &[],
            nativeview_abi::EventFlags::EMPTY.with_bubbles(false),
        );
    });
    session.pump_events().unwrap().expect("native dialog close");
    assert!(session.store().find_by_test_id("command-palette").is_none());

    // 4. Islands view bus broadcast & gesture arbitration.
    press_test_id(&mut session, "nav-islands", 3000);
    press_test_id(&mut session, "island-bus-theme", 3100);
    let html_islands = session.render_html();
    assert!(html_islands.contains("Bus: 1 tx"));

    // 5. 100k Stream view jump #50k, #99,999, and ScrollEvent::Scroll.
    press_test_id(&mut session, "nav-stream", 4000);
    press_test_id(&mut session, "stream-jump-50k", 4100);
    assert!(session.render_html().contains("STR-50000"));
    press_test_id(&mut session, "stream-jump-end", 4200);
    assert!(session.render_html().contains("STR-99999"));
    let stream_vp = session.store().find_by_test_id("stream-viewport").unwrap();
    session.backend_mut().with_pending_events(|evs| {
        evs.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: stream_vp, timestamp: TimestampUs(4300), x: 0.0, y: 0.0, content_width: 800.0, content_height: 4_000_000.0 });
    });
    session.pump_events().unwrap().expect("scroll frame");
    let html_top = session.render_html();
    assert!(html_top.contains("Rows #0..") || html_top.contains("STR-00001"));

    // 6. Metrics view `<canvas>` carries direct typed `Canvas` draw list table.
    press_test_id(&mut session, "nav-metrics", 5000);
    let canvas_id = session.store().find_by_test_id("metrics-sparkline-canvas")
        .expect("expected metrics-sparkline-canvas");
    let canvas_row = session
        .store()
        .try_row::<Canvas>(canvas_id)
        .expect("metrics-sparkline-canvas should carry Canvas table");
    let dl = session
        .store()
        .resource::<nativeview_canvas::DrawList>(canvas_row.draw_list())
        .expect("metrics-sparkline-canvas DrawList resource");
    assert!(
        dl.len() > 3,
        "expected direct typed DrawList ops on metrics canvas, got {}",
        dl.len()
    );

    // 7. Dynamic viewport resize across 620pt mobile breakpoint and back to desktop.
    assert!(session.store().find_by_test_id("desktop-sidebar").is_some());
    assert!(session.store().find_by_test_id("mobile-top-bar").is_none());

    let mobile_vp = Viewport {
        width: 393.0,
        height: 852.0,
        scale_factor: 3.0,
    };
    assert!(session.resize_viewport(mobile_vp).unwrap().is_some());
    assert_eq!(session.backend().viewport(), mobile_vp);
    assert!(session.store().find_by_test_id("mobile-top-bar").is_some());
    assert!(session.store().find_by_test_id("desktop-sidebar").is_none());
    assert!(session.store().find_by_test_id("center-workspace").is_some());

    assert!(session.resize_viewport(desktop_vp).unwrap().is_some());
    assert!(session.store().find_by_test_id("desktop-sidebar").is_some());
    assert!(session.store().find_by_test_id("mobile-top-bar").is_none());
}

#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "dev",
    not(target_arch = "wasm32")
))]
#[test]
fn web_shell_registers_context_menu_leaf_for_dev_and_kitchen_sink() {
    use nativeview_context_menu::ContextMenu;
    use nativeview_store::NvTable;

    let mut dev_backend = WebBackend::new();
    crate::register_dev_web_systems(&mut dev_backend);
    assert!(
        dev_backend.table_registry().contains(ContextMenu::slot()),
        "register_dev_web_systems must register nv.context_menu"
    );

    let session =
        WebAppSession::new_kitchen_sink(SurfaceId::ROOT, WebBackend::new(), Viewport::default());
    assert!(
        session.backend().table_registry().contains(ContextMenu::slot()),
        "Kitchen Sink web session must realize nv.context_menu"
    );
}

#[cfg(feature = "ssr")]
#[path = "async_appearance_tests.rs"]
mod async_appearance_tests;
