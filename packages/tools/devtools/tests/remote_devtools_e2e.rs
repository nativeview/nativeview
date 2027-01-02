//! End-to-end integration tests for the Detached Remote DevTools UI over a real loopback
//! `nv debug` WebSocket server (`HotPatchMsg::DebugRequest` / `HotPatchMsg::DebugResponse`).
#![cfg(test)]
#![cfg(not(target_arch = "wasm32"))]

use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nativeview_abi::{ColorRgba, FrameId, HotPatchMsg, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_devtools::a11y::{
    compute_a11y_comparison, os_a11y_to_plugin_value, A11yParityStatus, OsA11yNode,
    OsA11yTreeSnapshot, OS_A11Y_PLUGIN_ID,
};
use nativeview_devtools::perf::{
    perf_snapshot_to_plugin_value, AtlasMemoryStats, FrameTimingSample, PerfMemorySnapshot,
    PERF_PLUGIN_ID,
};
use nativeview_devtools::reactivity::{
    ReactiveFilter, ReactiveNodeRef, ReactiveValueMap, ReactiveValuePreview,
    REACTIVE_VALUES_PLUGIN_ID,
};
use nativeview_devtools::remote::ws_codec::{
    read_ws_frame, server_handshake, write_ws_frame, WsFragmentBuf, WsFrame, MAX_WS_FRAME_BYTES,
    OP_BINARY,
};
use nativeview_devtools::{
    build_devtools_app, ConnectionStatus, DevToolsCallbacks, DevToolsDockMode, DevToolsTab,
    SharedWsTransport, ViewDevToolsPlugin,
};
use nativeview_engine::semantics::StaticSemanticOracle;
use nativeview_engine::devtools::{
    DevToolsAgent, DevToolsContext, DevToolsPluginMeta, DevToolsRequest, DevToolsResponse,
    DevToolsStore, NodeHeatInfo, PluginValue, ReadOnlyStore,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_layout::compute_node_diagnostics;
use nativeview_reactive::{Memo, Signal};
use nativeview_store::{ChangeSet, NodeStore, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Visual};
use nativeview_tables::TestIdExt;
use nativeview_ui::Theme;
use nativeview_view::{component, view, AriaProps, Node, ReactiveSurface, Text, View};

#[component]
fn BillingCard(label: String, value: String) -> impl View {
    let accent = Theme::DARK.status.accent.solid;
    view! {
        Node(
            test_id: "billing-card",
            style: TypedStyle::new()
                .flex_col().gap(8.0).width_px(240.0).height_px(104.0)
                .padding(16.0).border_radius(8.0).bg(accent),
        ) {
            Node(
                aria: AriaProps::new().role(AriaRole::Heading).level(1),
                style: TypedStyle::new().font_size(18.0).font_weight(700).text_color(ColorRgba::WHITE),
            ) { Text(label) }
            Node(
                test_id: "billing-amount",
                style: TypedStyle::new().font_size(14.0).text_color(ColorRgba::rgb(226, 232, 240)),
            ) { Text(value) }
        }
    }
}

fn snapshot_plugin(id: &str, title: &str, snap: PluginValue) -> Box<ViewDevToolsPlugin> {
    Box::new(
        ViewDevToolsPlugin::headless(DevToolsPluginMeta {
            id: id.to_owned(),
            title: title.to_owned(),
            category: "diagnostics".to_owned(),
            has_ui: false,
            has_node_inspector: false,
            actions: vec![],
        })
        .with_snapshot(move |_| snap.clone()),
    )
}

struct MockTargetApp {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    agent: DevToolsAgent,
    viewport: Viewport,
    overlay_flags: u8,
    selected: Option<nativeview_abi::NodeId>,
    hovered: Option<nativeview_abi::NodeId>,
}

impl MockTargetApp {
    fn new(card_label: &'static str) -> Self {
        let viewport = Viewport { width: 1280.0, height: 760.0, scale_factor: 2.0 };
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let seats = Signal::new(12i32);
            let total_usd = Memo::new(move || seats.get() * 29);
            Node::new()
                .test_id("remote-app-root")
                .style(
                    TypedStyle::new()
                        .width_px(1280.0).height_px(760.0).flex_col().gap(12.0)
                        .padding(16.0).bg(ColorRgba::WHITE),
                )
                .child(view! {
                    BillingCard(label: card_label.to_owned(), value: format!("${}/mo", total_usd.get()))
                })
                .child(
                    Node::new()
                        .test_id("skipped-heading")
                        .aria(AriaProps::new().role(AriaRole::Heading).level(3).label("Details"))
                        .style(TypedStyle::new().font_size(14.0).text_color(ColorRgba::rgb(190, 190, 190)))
                        .child(Text("Low contrast details")),
                )
                .child(
                    Node::new()
                        .test_id("icon-action")
                        .aria(AriaProps::new().role(AriaRole::Button))
                        .style(
                            TypedStyle::new()
                                .width_px(16.0).height_px(16.0).border_radius(4.0)
                                .bg(ColorRgba::rgb(100, 116, 139)),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("reactive-total")
                        .style(TypedStyle::new().font_size(15.0).text_color(ColorRgba::BLACK))
                        .child(Text(move || format!("Total: ${}", total_usd.get()))),
                )
        });
        surface.set_component_trace_enabled(true);
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(SurfaceId::ROOT, viewport);
        surface.commit_to(FrameId(1), &mut backend).unwrap();

        let mut agent = DevToolsAgent::new();
        let icon_id = surface.store().find_by_test_id("icon-action").map(|n| n.raw()).unwrap_or(5);
        let skipped_id = surface.store().find_by_test_id("skipped-heading").map(|n| n.raw()).unwrap_or(4);

        let perf_snap = PerfMemorySnapshot {
            from_host_plugin: true,
            frames: vec![
                FrameTimingSample { frame_index: 101, flush_us: 320, layout_us: 1_150, paint_us: 1_840, gpu_submit_us: 910, present_us: 380, total_us: 4_600 },
                FrameTimingSample { frame_index: 102, flush_us: 490, layout_us: 2_300, paint_us: 3_420, gpu_submit_us: 1_650, present_us: 440, total_us: 8_300 },
                FrameTimingSample { frame_index: 103, flush_us: 1_240, layout_us: 5_900, paint_us: 7_450, gpu_submit_us: 3_620, present_us: 890, total_us: 19_100 },
                FrameTimingSample { frame_index: 104, flush_us: 280, layout_us: 980, paint_us: 1_510, gpu_submit_us: 740, present_us: 320, total_us: 3_830 },
            ],
            atlas: Some(AtlasMemoryStats {
                backend: "Metal Ganesh".to_owned(),
                font_atlas_used_bytes: 1_835_008,
                font_atlas_budget_bytes: 4_194_304,
                glyph_count: 912,
                typeface_count: 5,
                paragraph_blobs: 148,
                texture_used_bytes: 12_582_912,
                texture_budget_bytes: 33_554_432,
                texture_count: 24,
                gpu_cache_used_bytes: 18_874_368,
                gpu_cache_budget_bytes: 67_108_864,
            }),
        };
        agent.register_plugin(snapshot_plugin(
            PERF_PLUGIN_ID,
            "Perf",
            perf_snapshot_to_plugin_value(&perf_snap),
        ));

        let billing_amt_id = surface.store().find_by_test_id("billing-amount").map(|n| n.raw()).unwrap_or(0);
        let reactive_total_id = surface.store().find_by_test_id("reactive-total").map(|n| n.raw()).unwrap_or(0);
        let os_snap = OsA11yTreeSnapshot {
            platform: "macOS NSAccessibility".to_owned(),
            is_live: true,
            nodes: vec![
                OsA11yNode { node_id: billing_amt_id, depth: 1, os_role: "AXStaticText".to_owned(), normalized_role: "text".to_owned(), name: "$348/mo".to_owned(), focusable: false, traits: vec![] },
                OsA11yNode { node_id: reactive_total_id, depth: 1, os_role: "AXStaticText".to_owned(), normalized_role: "text".to_owned(), name: "Total: $348".to_owned(), focusable: false, traits: vec![] },
                OsA11yNode { node_id: skipped_id, depth: 1, os_role: "AXStaticText".to_owned(), normalized_role: "text".to_owned(), name: "Details".to_owned(), focusable: false, traits: vec![] },
                OsA11yNode { node_id: icon_id, depth: 1, os_role: "AXButton".to_owned(), normalized_role: "button".to_owned(), name: "Stale OS Label".to_owned(), focusable: true, traits: vec!["clickable".to_owned()] },
                OsA11yNode { node_id: 999, depth: 1, os_role: "AXScrollBar".to_owned(), normalized_role: "scrollbar".to_owned(), name: "Vertical Scroll".to_owned(), focusable: false, traits: vec![] },
            ],
        };
        agent.register_plugin(snapshot_plugin(
            OS_A11Y_PLUGIN_ID,
            "OS A11y",
            os_a11y_to_plugin_value(&os_snap),
        ));

        let mut val_map = ReactiveValueMap::default();
        val_map.by_dep.insert((0, 0), ReactiveValuePreview {
            label: Some("seats".to_owned()),
            type_name: Some("i32".to_owned()),
            value: "12".to_owned(),
            invalidations: Some(4),
        });
        val_map.by_dep.insert((3, 0), ReactiveValuePreview {
            label: Some("total_usd".to_owned()),
            type_name: Some("i32".to_owned()),
            value: "348".to_owned(),
            invalidations: Some(4),
        });
        agent.register_plugin(snapshot_plugin(
            REACTIVE_VALUES_PLUGIN_ID,
            "Reactive Values",
            val_map.to_plugin_value(),
        ));

        Self { surface, backend, agent, viewport, overlay_flags: 0, selected: None, hovered: None }
    }

    fn handle_bytes(&mut self, raw_req: &[u8]) -> Vec<u8> {
        struct SurfaceMut<'a> {
            surface: &'a mut ReactiveSurface,
            backend: &'a mut HeadlessBackend,
        }
        impl DevToolsStore for SurfaceMut<'_> {
            fn store(&self) -> &NodeStore { self.surface.store() }
            fn edit(&mut self, f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
                let mut changes = ChangeSet::default();
                {
                    let mut tx = self.surface.store_mut().tx();
                    f(&mut tx);
                    tx.commit_into(&mut changes);
                }
                if !changes.is_empty() {
                    self.backend.commit(self.surface.store(), &changes).map_err(|e| e.to_string())?;
                }
                Ok(())
            }
        }

        let req = match DevToolsRequest::from_bytes(raw_req) {
            Ok(r) => r,
            Err(e) => {
                return DevToolsResponse::Error { code: 400, message: e.to_string() }
                    .to_bytes()
                    .unwrap_or_default();
            }
        };
        let vp = self.viewport;
        let is_mutation = matches!(
            req,
            DevToolsRequest::SetFieldOverride { .. } | DevToolsRequest::ResetOverrides { .. }
        );
        let (resp, effects) = if is_mutation {
            let mut sm = SurfaceMut { surface: &mut self.surface, backend: &mut self.backend };
            self.agent.handle(&req, &mut sm, &DevToolsContext::noop(vp))
        } else {
            let backend = &self.backend;
            let ctx = DevToolsContext {
                viewport: vp,
                overlay_flags: nativeview_engine::devtools::OverlayFlags(self.overlay_flags),
                selected_node: self.selected,
                hovered_node: self.hovered,
                layout_of: &|id| backend.layout_of(id),
                styles: &StaticSemanticOracle,
                background_of: &|store, id| {
                    Some(backend.scene().style_cascade().scalar(store, id, Visual::BACKGROUND))
                },
                diagnostics_of: &|s, id, rect| {
                    compute_node_diagnostics(s, id, rect, vp, backend.layout_engine().box_edges_of(id))
                },
                hit_test: &|s, x, y| backend.scene().hit_test_painted(s, x, y),
                heat_of: &|id| NodeHeatInfo {
                    dirty_commits: if id.raw() <= 3 { 7 } else { 2 },
                    paint_reemits: 2,
                    layout_commits: 1,
                },
                origins_of: &|nodes, fields| self.surface.origins_of(nodes, fields),
                reactivity_graph: &|| self.surface.reactivity_graph_wire(),
                animations: &Vec::new,
                component_page: &|r| self.surface.component_page(r),
            };
            let mut ro = ReadOnlyStore(self.surface.store());
            self.agent.handle(&req, &mut ro, &ctx)
        };
        if let Some(f) = effects.overlay_flags { self.overlay_flags = f.bits(); }
        if let Some(sel) = effects.selected_node { self.selected = sel; }
        if let Some(hov) = effects.hovered_node { self.hovered = hov; }
        resp.to_bytes().unwrap_or_default()
    }
}

/// Far above what an answer takes, also on a busy machine. It only ends a test that hangs.
const PATIENCE: Duration = Duration::from_secs(30);

struct MockDebugWsServer {
    url: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockDebugWsServer {
    fn spawn(card_label: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock ws server");
        let addr = listener.local_addr().expect("local addr");
        listener.set_nonblocking(true).expect("nonblocking");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let mut target = MockTargetApp::new(card_label);
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(PATIENCE));
                        if server_handshake(&mut stream).is_err() {
                            continue;
                        }
                        if let Ok(banner) = (HotPatchMsg::DevStatus {
                            message: "Hot reload: connected".to_owned(),
                            latency_ms: 0,
                        })
                        .to_bytes()
                        {
                            let _ = write_ws_frame(&mut stream, OP_BINARY, &banner, false);
                        }
                        let mut frags = WsFragmentBuf::default();
                        while !stop_bg.load(Ordering::Acquire) {
                            // Wakes up to look at `stop`, but never in the middle of a frame.
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
                            match stream.peek(&mut [0]) {
                                Err(e)
                                    if e.kind() == std::io::ErrorKind::WouldBlock
                                        || e.kind() == std::io::ErrorKind::TimedOut =>
                                {
                                    continue;
                                }
                                Ok(0) | Err(_) => break,
                                Ok(_) => {}
                            }
                            let _ = stream.set_read_timeout(Some(PATIENCE));
                            match read_ws_frame(&mut stream, MAX_WS_FRAME_BYTES, true, &mut frags) {
                                Ok(WsFrame::Binary(bytes)) => {
                                    if let Ok(HotPatchMsg::DebugRequest { req_id, payload }) =
                                        HotPatchMsg::from_bytes(&bytes)
                                    {
                                        let resp_payload = target.handle_bytes(&payload);
                                        if let Ok(wire) = (HotPatchMsg::DebugResponse {
                                            req_id,
                                            payload: resp_payload,
                                        })
                                        .to_bytes()
                                        {
                                            let _ = write_ws_frame(&mut stream, OP_BINARY, &wire, false);
                                        }
                                    }
                                }
                                Ok(WsFrame::Close) => break,
                                Ok(_) => {}
                                Err(_) => break,
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self { url: format!("ws://{addr}/debug"), stop, handle: Some(handle) }
    }
}

impl Drop for MockDebugWsServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[test]
fn detached_remote_devtools_end_to_end_over_websocket() {
    let server_a = MockDebugWsServer::spawn("Enterprise Plan");
    let server_b = MockDebugWsServer::spawn("Starter Plan");

    let ws = SharedWsTransport::connect(&server_a.url, PATIENCE)
        .expect("connect to mock nv debug WS");
    assert_eq!(ws.connection_info().status, ConnectionStatus::Connected);

    let callbacks = DevToolsCallbacks {
        on_reconnect: Some(ws.reconnect_callback()),
        initial_remote: Some(ws.connection_info()),
        ..DevToolsCallbacks::default()
    };
    let (mut dt_app, dt_state) = build_devtools_app(
        SurfaceId::from_raw_or_null(0xD710),
        ws.clone().into_shared_transport(),
        DevToolsDockMode::Detached,
        callbacks,
    );
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(1));

    assert!(dt_app.surface().store().find_by_test_id("nv-devtools-remote-bar").is_some());
    assert!(ws.connection_info().last_rtt_us.is_some());

    // 1. Node & Style Inspector: filter, keyboard nav, token match, and live edit over WS
    dt_app.surface().run_in_runtime(|| {
        let tree = dt_state.tree.get().expect("tree loaded over WS");
        assert!(tree.total_live_nodes >= 5);

        dt_state.search_query.set("billing-card".to_owned());
        let filtered = dt_state.visible_tree_rows();
        assert!(filtered.iter().any(|n| n.test_id.as_deref() == Some("billing-card")));
        assert!(filtered.iter().any(|n| n.test_id.as_deref() == Some("remote-app-root")));
        dt_state.search_query.set(String::new());

        let first = dt_state.visible_tree_rows()[0].node_id.raw();
        dt_state.select_node(first);
        let next = dt_state.select_next_visible_node().expect("next node");
        assert_ne!(next, first);
        assert_eq!(dt_state.select_prev_visible_node(), Some(first));
        dt_state.collapse_or_ascend_selected();
        assert!(dt_state.collapsed.get().contains(&first));
        dt_state.expand_or_descend_selected();
        assert!(!dt_state.collapsed.get().contains(&first));

        let card_id = tree.nodes.iter().find(|n| n.test_id.as_deref() == Some("billing-card")).unwrap().node_id.raw();
        dt_state.select_node(card_id);
        let detail = dt_state.detail.get().expect("card detail");
        assert!(detail.box_edges.is_some());
        assert_eq!(detail.components[0].name, "BillingCard");

        assert!(dt_state.apply_override("nv.visual", "background", "#10b981"));
        assert!(dt_state.detail.get().unwrap().overridden_fields.iter().any(|(_, f)| f == "background"));
    });
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(2));
    assert!(dt_app.surface().store().find_by_test_id("nv-dt-computed-summary").is_some());

    // 2. Reactive Graph Panel: Signal/Memo/Effect nodes, edges, invalidation counts & live value previews
    dt_app.surface().run_in_runtime(|| {
        dt_state.active_tab.set(DevToolsTab::Reactivity);
        dt_state.refresh_reactivity();
        let g = dt_state.reactivity.get();
        assert!(!g.signals.is_empty() && !g.memos.is_empty() && !g.effects.is_empty());
        let vals = dt_state.reactive_values.get();
        assert_eq!(vals.get(0, 0).map(|p| p.value.as_str()), Some("12"));
        assert_eq!(vals.get(3, 0).map(|p| p.value.as_str()), Some("348"));
        dt_state.selected_reactive.set(Some(ReactiveNodeRef::Memo(0)));
        dt_state.reactive_filter.set(ReactiveFilter::All);
    });
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(3));
    assert!(dt_app.surface().store().find_by_test_id("nv-dt-react-dag").is_some());
    assert!(dt_app.surface().store().find_by_test_id("nv-dt-react-detail-value").is_some());

    // 3. Performance & Memory Panel: waterfall + texture/font atlas diagnostics
    dt_app.surface().run_in_runtime(|| {
        dt_state.active_tab.set(DevToolsTab::Timeline);
        dt_state.refresh_timeline();
        let perf = dt_state.perf.get();
        assert!(perf.from_host_plugin);
        assert_eq!(perf.frames.len(), 4);
        let atlas = perf.atlas.as_ref().expect("live atlas stats");
        assert_eq!(atlas.backend, "Metal Ganesh");
        assert_eq!(atlas.glyph_count, 912);
        assert_eq!(atlas.texture_count, 24);
        dt_state.selected_frame.set(Some(103));
    });
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(4));
    assert!(dt_app.surface().store().find_by_test_id("nv-dt-perf-waterfall").is_some());
    assert!(dt_app.surface().store().find_by_test_id("nv-dt-perf-memory").is_some());
    assert!(dt_app.surface().store().find_by_test_id("nv-dt-mem-font-atlas").is_some());

    // 4. Accessibility Comparison Panel: SemanticTree vs OS A11y + structured IDs + clickable repair
    let icon_node_id = dt_app.surface().run_in_runtime(|| {
        dt_state.active_tab.set(DevToolsTab::A11y);
        dt_state.refresh_a11y();
        let audit = dt_state.a11y.get();
        for code in ["MISSING_NAME", "LOW_CONTRAST", "SMALL_TOUCH_TARGET", "HEADING_SKIP"] {
            assert!(audit.issues.iter().any(|i| i.code == code), "missing {code}");
        }
        let os = dt_state.os_a11y.get();
        assert!(os.is_live && os.platform == "macOS NSAccessibility");
        let rows = compute_a11y_comparison(&audit.nodes, &os);
        assert!(rows.iter().any(|r| r.status == A11yParityStatus::RoleMismatch));
        assert!(rows.iter().any(|r| r.status == A11yParityStatus::NameMismatch));
        assert!(rows.iter().any(|r| r.status == A11yParityStatus::ExtraInOs));
        audit.issues.iter().find(|i| i.code == "MISSING_NAME").unwrap().node_id.raw()
    });
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(5));
    assert!(dt_app.surface().store().find_by_test_id("nv-dt-a11y-compare-header").is_some());
    assert!(dt_app.surface().store().find_by_test_id(&format!("nv-dt-a11y-repair-{icon_node_id}-MISSING_NAME")).is_some());

    dt_app.surface().run_in_runtime(|| {
        dt_state.repair_a11y_issue(icon_node_id, "MISSING_NAME");
        assert_eq!(dt_state.active_tab.get(), DevToolsTab::Elements);
        assert_eq!(dt_state.selected_id.get(), Some(icon_node_id));
        let edit = dt_state.editing.get().expect("inline editor opened");
        assert_eq!((edit.table.as_str(), edit.field.as_str()), ("nv.accessibility", "label"));
    });

    // 5. Reconnect live to server B (verifying per-target state reset) and verify disconnect on dead endpoint
    dt_app.surface().run_in_runtime(|| {
        assert!(dt_state.reconnect_remote(Some(&server_b.url)));
        assert!(dt_state.editing.get().is_none(), "reconnect must clear prior target's inline editor");
        let tree_b = dt_state.tree.get().expect("tree B");
        assert!(tree_b.nodes.iter().any(|n| n.text_preview.as_deref() == Some("Starter Plan")));
        assert!(!dt_state.reconnect_remote(Some("ws://127.0.0.1:1/dead")));
        assert!(matches!(dt_state.remote_info.get().status, ConnectionStatus::Disconnected(_)));
        assert!(dt_state.remote_info.get().last_rtt_us.is_none());
    });
}

#[test]
fn detached_remote_devtools_renders_web_ssr_dark_and_light_all_panels() {
    let server = MockDebugWsServer::spawn("Enterprise Plan");
    let ws = SharedWsTransport::connect(&server.url, PATIENCE).expect("ws");
    let callbacks = DevToolsCallbacks {
        on_reconnect: Some(ws.reconnect_callback()),
        initial_remote: Some(ws.connection_info()),
        ..DevToolsCallbacks::default()
    };
    let (mut dt_app, dt_state) = build_devtools_app(
        SurfaceId::from_raw_or_null(0xD711),
        ws.into_shared_transport(),
        DevToolsDockMode::Detached,
        callbacks,
    );
    let mut dt_web = WebBackend::new();
    dt_web.set_viewport(
        SurfaceId::from_raw_or_null(0xD711),
        Viewport { width: 1280.0, height: 820.0, scale_factor: 1.0 },
    );

    let dump_dir = std::env::var("NV_DEVTOOLS_WEB_DUMP_DIR").ok();
    let scenarios = [
        ("elements-dark", DevToolsTab::Elements, true),
        ("reactivity-dark", DevToolsTab::Reactivity, true),
        ("perf-dark", DevToolsTab::Timeline, true),
        ("a11y-dark", DevToolsTab::A11y, true),
        ("elements-light", DevToolsTab::Elements, false),
        ("a11y-light", DevToolsTab::A11y, false),
    ];

    for (idx, (name, tab, dark)) in scenarios.iter().enumerate() {
        dt_app.surface().run_in_runtime(|| {
            dt_state.dark_mode.set(*dark);
            dt_state.active_tab.set(tab.clone());
            if *tab == DevToolsTab::Elements
                && let Some(tree) = dt_state.tree.get()
                && let Some(card) = tree.nodes.iter().find(|n| n.test_id.as_deref() == Some("billing-card"))
            {
                dt_state.select_node(card.node_id.raw());
                dt_state.begin_edit("nv.visual".to_owned(), "background".to_owned(), "#2563eb".to_owned());
            } else if *tab == DevToolsTab::Reactivity {
                dt_state.selected_reactive.set(Some(ReactiveNodeRef::Memo(0)));
            } else if *tab == DevToolsTab::Timeline {
                dt_state.selected_frame.set(Some(103));
            }
        });

        dt_app.surface_mut().commit_to(FrameId(idx as u64 + 1), &mut dt_web).expect("web commit");
        let ssr = dt_web.render_ssr(dt_app.surface().store());
        assert!(ssr.html.contains("nv-devtools-remote-bar"), "{name}");
        assert!(!ssr.style_css.is_empty(), "{name}");
        match tab {
            DevToolsTab::Elements => {
                assert!(ssr.html.contains("nv-dt-computed-summary"));
                assert!(ssr.html.contains("nv-dt-token-presets"));
            }
            DevToolsTab::Reactivity => {
                assert!(ssr.html.contains("nv-dt-react-dag"));
                assert!(ssr.html.contains("348"));
            }
            DevToolsTab::Timeline => {
                assert!(ssr.html.contains("nv-dt-perf-waterfall"));
                assert!(ssr.html.contains("Metal Ganesh"));
                assert!(ssr.html.contains("nv-dt-perf-memory"));
            }
            DevToolsTab::A11y => {
                assert!(ssr.html.contains("NV-A11Y-001"));
                assert!(ssr.html.contains("macOS NSAccessibility"));
                assert!(ssr.html.contains("ROLE DIFF"));
            }
            _ => {}
        }

        if let Some(ref dir) = dump_dir {
            let _ = std::fs::create_dir_all(dir);
            let mut doc = dt_web.render_ssr_document(
                dt_app.surface().store(),
                &SsrDocumentOptions {
                    title: format!("NativeView DevTools — {name}"),
                    ..SsrDocumentOptions::default()
                },
            );
            let page_bg = if *dark { "#09090b" } else { "#f8fafc" };
            let override_css = format!(
                "<style>html,body,#nv-root{{margin:0;padding:0;width:1280px;height:820px;background:{page_bg};overflow:hidden;}}</style></head>"
            );
            doc = doc.replacen("</head>", &override_css, 1);
            let _ = std::fs::write(format!("{dir}/{name}.html"), doc);
        }
    }
}
