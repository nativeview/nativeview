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
use nativeview_tables::TestIdExt;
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
use nativeview_tables::tables::{Interaction, TextContent};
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

    // Tier-1 TemplatePatch over binary NV_HOT_PATCH v2 wire frame.
    let mut rp = nativeview_store::RowPatch::new();
    rp.set(
        nativeview_tables::tables::Visual::BORDER_COLOR,
        nativeview_store::Rgba::rgb(56, 189, 248),
    );
    let mut words = Vec::new();
    assert!(nativeview_store::FlatResource::write_words(&rp, &mut words));
    let tpl_key = nativeview_engine::hot_patch_template_key("examples/kitchen-sink/src/shell.rs", 1);
    let tpl = HotPatchMsg::TemplatePatch {
        generation: 3,
        template_key: tpl_key,
        node_path: vec![0, 0, 0, 0],
        target_test_id: None,
        row_patch_words: words,
        text_updates: vec![(0, "NV LIVE PATCHED".into())],
        text_replacements: vec![],
    };
    let act1 = session
        .handle_hot_patch_frame(&tpl.to_bytes().unwrap())
        .unwrap();
    match act1 {
        HotReloadAction::TemplatePatched {
            generation,
            template_key,
            mutations,
        } => {
            assert_eq!(generation, 3);
            assert_eq!(template_key, tpl_key);
            assert!(mutations > 0);
        }
        other => panic!("unexpected action: {other:?}"),
    }
    assert!(session.render_html().contains("NV LIVE PATCHED"));
    let store = session.store();
    assert!(store.live_nodes().any(|id| store
        .try_row::<TextContent>(id)
        .is_some_and(|t| t.text() == "NV LIVE PATCHED")));
    assert!(store.live_nodes().any(|id| store
        .try_row::<nativeview_tables::tables::Visual>(id)
        .is_some_and(|v| v.border_color() == nativeview_store::Rgba::rgb(56, 189, 248))));

    // Tier-2 DylibReload over a binary NV_HOT_PATCH frame.
    let reload = HotPatchMsg::DylibReload {
        generation: 4,
        dylib_path: "target/debug/libnativeview_example_kitchen_sink.dylib".into(),
        build_ms: 215,
    };
    let act2 = session
        .handle_hot_patch_frame(&reload.to_bytes().unwrap())
        .unwrap();
    assert_eq!(
        act2,
        HotReloadAction::ReloadPage {
            generation: 4,
            dylib_path: "target/debug/libnativeview_example_kitchen_sink.dylib".into(),
            build_ms: 215,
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
    let violet = nativeview_studio_workspace::theme::studio_theme(
        &nativeview_studio_workspace::StudioConfig::default(),
        nativeview_studio_workspace::AccentTheme::Violet,
        nativeview_studio_workspace::theme::Appearance::DARK,
    );
    let c = violet.status.accent.solid;
    let violet_solid = format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b);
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
    assert!(session.render_html().contains("Accent -&gt; Violet"));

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
    press_test_id(&mut session, "island-gesture-claim", 3200);
    let html_islands = session.render_html();
    assert!(html_islands.contains("Bus: 1 tx"));
    assert!(html_islands.contains("Claim | winner:"));

    // 5. 100k Stream view jump #50k, #99,999, and ScrollEvent::Scroll.
    press_test_id(&mut session, "nav-stream", 4000);
    press_test_id(&mut session, "stream-jump-50k", 4100);
    assert!(session.render_html().contains("STR-50000"));
    press_test_id(&mut session, "stream-jump-end", 4200);
    assert!(session.render_html().contains("STR-99999"));
    let stream_vp = session.store().find_by_test_id("stream-viewport").unwrap();
    session.backend_mut().with_pending_events(|evs| {
        evs.push_scroll(
            SurfaceId::ROOT,
            stream_vp,
            TimestampUs(4300),
            0.0,
            0.0,
            800.0,
            4_000_000.0,
        );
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

#[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
#[test]
fn pump_async_work_reports_hit_cap_and_finishes_via_continuation() {
    use crate::session::WebAppSession;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::Viewport;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::task::{Poll, Waker};
    use nativeview_dioxus::prelude::*;
    use nativeview_dioxus::DioxusSurface;

    #[derive(Clone, Default)]
    struct StepGate {
        ready: Arc<AtomicBool>,
        waker: Rc<RefCell<Option<Waker>>>,
    }

    impl StepGate {
        fn trigger(&self) {
            self.ready.store(true, Ordering::Release);
            if let Some(w) = self.waker.borrow_mut().take() {
                w.wake();
            }
        }
    }

    #[component]
    fn BurstAsyncApp() -> Element {
        let gate = dioxus_core::consume_context::<StepGate>();
        let mut count = use_signal(|| 0u32);
        let gate_for_task = gate.clone();
        use_hook(move || {
            spawn(async move {
                // 24 render-chained steps exceed MAX_PUMPS (8) so the first `pump_async_work_with`
                // MUST hit the pump cap and return `hit_cap = true` instead of stalling!
                for step in 1..=24u32 {
                    core::future::poll_fn(|cx| {
                        if gate_for_task.ready.swap(false, Ordering::AcqRel) {
                            Poll::Ready(())
                        } else {
                            *gate_for_task.waker.borrow_mut() = Some(cx.waker().clone());
                            Poll::Pending
                        }
                    })
                    .await;
                    count.set(step);
                }
            });
        });
        let cur = count();
        if cur > 0 && cur < 24 {
            gate.trigger();
        }
        rsx! { text { "STEP:{cur}" } }
    }

    let gate = StepGate::default();
    let surface = DioxusSurface::new(SurfaceId::ROOT, BurstAsyncApp).with_context(gate.clone());
    let mut session = WebAppSession::new(
        SurfaceId::ROOT,
        surface,
        nativeview_web_html_web::register_web_html_systems,
        WebBackend::new(),
        Viewport::default(),
    );
    session.render_initial().unwrap();

    let waker = Waker::noop();
    let idle = session.pump_async_work_with(waker, || {}).unwrap();
    assert!(idle.timing.is_none());
    assert!(!idle.hit_cap);

    // Kick off the 24-step render-chained async burst -> first tick MUST hit MAX_PUMPS (8) before
    // reaching STEP:24 and report `hit_cap = true` so the browser host yields to paint via macrotask.
    gate.trigger();
    let first = session.pump_async_work_with(waker, || {}).unwrap();
    assert!(first.timing.is_some());
    assert!(
        first.hit_cap,
        "24-step burst must hit MAX_PUMPS (8) and signal macrotask continuation"
    );
    assert!(
        !session.render_html().contains("STEP:24"),
        "first tick must bound work at MAX_PUMPS instead of running all 24 steps: {}",
        session.render_html()
    );

    let mut final_hit_cap = true;
    for _ in 0..8 {
        let next = session.pump_async_work_with(waker, || {}).unwrap();
        final_hit_cap = next.hit_cap;
        if session.render_html().contains("STEP:24") {
            break;
        }
    }
    assert!(!final_hit_cap, "settled burst must clear hit_cap");
    assert!(
        session.render_html().contains("STEP:24"),
        "continuation pumps must finish all 24 steps: {}",
        session.render_html()
    );
}

#[cfg(all(feature = "app-studio", feature = "app-kitchen-sink"))]
#[test]
fn host_appearance_events_reach_both_apps_and_rerender_only_on_change() {
    use crate::session::WebAppSession;
    use nativeview_abi::{ColorScheme, ContrastLevel, NV_DIRECT_EVENT_FLAG_RETAINED};
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::Viewport;
    use nativeview_system_env::{
        RawThemeSnapshot, SystemEnvThemeChangedEvent, ThemeSnapshot, EVENT_THEME_CHANGED,
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
    };

    let light_ev = SystemEnvThemeChangedEvent {
        snapshot: RawThemeSnapshot::from(ThemeSnapshot {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::Standard,
            ..ThemeSnapshot::default()
        }),
    };
    let light = nativeview_abi::codec::try_write_fixed::<12>(|w| {
        nativeview_abi::codec::NvEncode::encode(&light_ev, w)
    })
        .expect("encode direct theme_changed event");
    let viewport = Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 };
    let mut sessions = [
        ("studio", WebAppSession::new_studio_workspace(SurfaceId::ROOT, WebBackend::new(), viewport)),
        ("kitchen-sink", WebAppSession::new_kitchen_sink(SurfaceId::ROOT, WebBackend::new(), viewport)),
    ];
    for (app, session) in &mut sessions {
        session.render_initial().expect("frame 0");
        let dark_html = session.render_html();
        assert!(
            session
                .dispatch_host_events(&light)
                .expect("raw 12B ignored by lean host batch")
                .is_none(),
            "{app}: raw 12-byte slice must not be sniffed as ThemeSnapshot"
        );
        let frame = session
            .dispatch_direct_event(
                NV_MOD_SYSTEM_ENV_SERVICE_ID,
                EVENT_THEME_CHANGED,
                NV_DIRECT_EVENT_FLAG_RETAINED,
                &light,
            )
            .expect("dispatch direct light appearance");
        assert!(frame.is_some(), "{app}: a new OS appearance must commit a frame");
        assert_ne!(session.render_html(), dark_html, "{app}: light appearance must re-theme the DOM");
    }
    // Kitchen Sink skips unchanged environments entirely.
    let (_, ks) = &mut sessions[1];
    assert!(ks
        .dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            NV_DIRECT_EVENT_FLAG_RETAINED,
            &light,
        )
        .expect("re-dispatch")
        .is_none());
}

#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "multi-window"
))]
#[test]
fn multi_surface_web_host_isolates_sessions_cascades_popovers_and_applies_typed_commands() {
    use nativeview_interop::{
        SurfacePresentation, WindowCommand, WindowDescriptor, WindowLifecycleEvent, WindowRect,
    };
    use crate::{PopupWindowError, PopupWindowSpec, WebMultiWindowHost};

    let mut host = WebMultiWindowHost::new();

    let s1 = SurfaceId::ROOT;
    let s2 = SurfaceId::new(2, 0);
    let s3 = SurfaceId::new(3, 0);

    assert!(matches!(
        host.mount_surface(
            SurfaceId::new(0, 1),
            WebAppSession::new_kitchen_sink(s1, WebBackend::new(), Viewport::default()),
            SurfacePresentation::PrimaryWindow(WindowDescriptor::default()),
        ),
        Err(PopupWindowError::InvalidSurfaceId)
    ));

    let mut studio = WebAppSession::new_studio_workspace(s1, WebBackend::new(), Viewport::default());
    studio.render_initial().unwrap();
    let mut kitchen_sink =
        WebAppSession::new_kitchen_sink(s2, WebBackend::new(), Viewport::default());
    kitchen_sink.render_initial().unwrap();

    let h1 = host
        .mount_surface(
            s1,
            studio,
            SurfacePresentation::PrimaryWindow(WindowDescriptor::new("Studio", 1280.0, 800.0)),
        )
        .unwrap();
    let spec2 = PopupWindowSpec::new(s2, "Kitchen Sink Popup", 420, 360).unwrap();
    let h2 = host
        .mount_surface(s2, kitchen_sink, spec2.to_presentation(Some(s1)))
        .unwrap();

    let mut popover =
        WebAppSession::new_kitchen_sink(s3, WebBackend::new(), Viewport::default());
    popover.render_initial().unwrap();
    let _h3 = host
        .mount_surface(
            s3,
            popover,
            SurfacePresentation::AnchoredFlyout {
                anchor: nativeview_interop::FlyoutAnchor::SurfaceRect {
                    surface_id: s1,
                    rect: WindowRect::new(10.0, 10.0, 80.0, 24.0),
                },
                sizing: nativeview_interop::FlyoutSizing::Fixed,
                preferred_edge: nativeview_interop::FlyoutEdge::Auto,
                chrome: nativeview_interop::FlyoutChrome::FloatingPanel,
                dismiss: nativeview_interop::DismissPolicy::Transient,
                material: nativeview_interop::SurfaceMaterial::PopoverVibrancy,
                descriptor: WindowDescriptor::new("Quick Menu", 200.0, 140.0),
            },
        )
        .unwrap();

    assert_eq!(host.active_surface_ids(), vec![s1, s2, s3]);
    assert!(matches!(
        host.mount_surface(
            s1,
            WebAppSession::new_kitchen_sink(s1, WebBackend::new(), Viewport::default()),
            SurfacePresentation::PrimaryWindow(WindowDescriptor::default()),
        ),
        Err(PopupWindowError::DuplicateSurface(sid)) if sid == s1
    ));

    let inc_node = host
        .session(s2)
        .unwrap()
        .store()
        .get_by_test_id("ks-counter-inc")
        .unwrap_or_else(|e| panic!("{e}"));
    host.session_mut(s2).unwrap().backend_mut().with_pending_events(|evs| {
        evs.push_press(s2, inc_node, TimestampUs(1000), 20.0, 20.0);
    });
    host.session_mut(s2).unwrap().pump_events().unwrap().unwrap();
    assert!(host.session(s2).unwrap().render_html().contains("Count: 1"));
    assert!(host.session(s3).unwrap().render_html().contains("Count: 0"));

    assert_eq!(
        host.apply_window_commands(&[
            WindowCommand::SetTitle {
                surface_id: h2,
                title: "Counter Synced".into(),
            },
            WindowCommand::FocusWindow { surface_id: h1 },
        ])
        .unwrap(),
        2
    );
    assert_eq!(host.window_manager().get(h2).unwrap().descriptor.title, "Counter Synced");
    assert_eq!(host.window_manager().focused_window(), Some(h1));

    let events = host.drain_lifecycle_events();
    assert!(events
        .iter()
        .any(|e| matches!(e, WindowLifecycleEvent::Opened { surface_id, .. } if *surface_id == s2)));

    let removed = host.unmount_surface(s1);
    assert_eq!(removed, vec![s3, s1]);
    assert_eq!(host.active_surface_ids(), vec![s2]);
    assert_eq!(host.surface_count(), 1);
}
