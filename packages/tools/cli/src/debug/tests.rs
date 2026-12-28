use std::fs;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::unbounded;
use nativeview_engine::devtools::{
    DevToolsAgent, DevToolsContext, DevToolsRequest, DevToolsResponse, DevToolsStore,
    ComponentUse, FieldPlaces, NodeDiagnostics, NodeHeatInfo, NodeOrigin, SourcePlace, WireValue,
};
use nativeview_engine::{HotPatchMsg, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, Transaction};
use nativeview_tables::tables::{DebugId, Layout, TextContent, Visual, register_core_tables};
use tungstenite::Message;

use crate::dev::control::{ControlRequest, DevCoordinator, WatchTrigger};
use crate::dev::session::{DevSessionFiles, DevSessionInfo};
use crate::dev::wait::{send_control_request, DevControlServer};
use crate::dev::ws::{DevWsHub, WsHubEvent};

#[test]
fn debug_rpc_roundtrips_over_loopback_control_and_ws_with_source_text() {
    register_core_tables();
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
    let src_dir = tmp.path().join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        src_dir.join("card.rs"),
        "fn render() {\n    let _ = view! {\n        Node(class: \"p-4 rounded-xl\") {\n            Text(\"Hello\")\n        }\n    };\n}\n",
    )
    .unwrap();
    let target_dir = tmp.path().join("target");
    fs::create_dir_all(&target_dir).unwrap();

    let files = Arc::new(DevSessionFiles::create(&target_dir, tmp.path(), "demo-app").unwrap());
    let (trigger_tx, _trigger_rx) = unbounded::<WatchTrigger>();
    let coord = DevCoordinator::new(
        "demo-app".to_owned(),
        vec![src_dir],
        Arc::clone(&files),
        trigger_tx,
    );
    let control = DevControlServer::bind(Arc::clone(&coord)).unwrap();

    let (ws_tx, ws_rx) = unbounded::<WsHubEvent>();
    let ws_hub = Arc::new(DevWsHub::bind("127.0.0.1:0", ws_tx).unwrap());
    coord.attach_ws_hub(Arc::clone(&ws_hub));

    let coord_ws = Arc::clone(&coord);
    std::thread::spawn(move || {
        while let Ok(ev) = ws_rx.recv() {
            coord_ws.on_ws_event(ev);
        }
    });

    let ws_addr = ws_hub.local_addr();

    // Simulated live host connected over WebSocket running DevToolsAgent against a real NodeStore.
    let (ready_tx, ready_rx) = unbounded::<()>();
    let host_thread = std::thread::spawn(move || {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let card = {
            let mut tx = store.tx();
            let card = tx.create();
            tx.append_child(NodeId::ROOT, card);
            tx.edit::<Layout>(card).width(Length::points(240.0));
            tx.edit::<Visual>(card).background(Rgba::rgb(10, 20, 30));
            tx.edit::<DebugId>(card).test_id("demo-card");
            tx.edit::<TextContent>(card).text("Hello");
            tx.commit_into(&mut changes);
            card
        };

        struct LocalStore<'a>(&'a mut NodeStore, &'a mut ChangeSet);
        impl DevToolsStore for LocalStore<'_> {
            fn store(&self) -> &NodeStore { self.0 }
            fn edit(&mut self, f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
                let mut tx = self.0.tx();
                f(&mut tx);
                tx.commit_into(self.1);
                Ok(())
            }
        }

        let (mut ws, _) = tungstenite::connect(format!("ws://{ws_addr}")).unwrap();
        let hello = HotPatchMsg::ClientHello {
            client_kind: "skia".into(),
            bundle_hash: String::new(),
            reloaded_generation: 0,
        };
        ws.send(Message::Binary(hello.to_bytes().unwrap().into())).unwrap();
        let _ = ready_tx.send(());

        let mut agent = DevToolsAgent::new();
        let vp = Viewport { width: 800.0, height: 600.0, scale_factor: 2.0 };

        let mut handled = 0usize;
        while handled < 4 {
            let Ok(msg) = ws.read() else { break };
            match msg {
                Message::Binary(bytes) => {
                    if let Ok(HotPatchMsg::DebugRequest { req_id, payload }) =
                        HotPatchMsg::from_bytes(&bytes)
                    {
                        let ctx = DevToolsContext {
                            viewport: vp,
                            overlay_flags: nativeview_engine::devtools::OverlayFlags(0x01),
                            selected_node: None,
                            hovered_node: None,
                            layout_of: &|_| None,
                            diagnostics_of: &|_, _, _| NodeDiagnostics::default(),
                            hit_test: &|_, _, _| Some(card),
                            heat_of: &|_| NodeHeatInfo::default(),
                            origins_of: &|nodes, fields| {
                                let at = |line, col| SourcePlace {
                                    file: "src/card.rs".into(),
                                    line,
                                    col,
                                    ..SourcePlace::default()
                                };
                                let component = |name: &str| ComponentUse {
                                    name: name.into(),
                                    defined: Some(at(1, 4)),
                                    ..ComponentUse::default()
                                };
                                let class = FieldPlaces {
                                    table: Visual::DESC.key.0,
                                    field: "background".into(),
                                    places: vec![at(3, 21)],
                                };
                                let origin = NodeOrigin {
                                    place: Some(at(3, 9)),
                                    components: vec![component("App"), component("Card")],
                                    fields: if fields { vec![class] } else { vec![] },
                                };
                                let of = |&id| if id == card { origin.clone() } else { NodeOrigin::default() };
                                nodes.iter().map(of).collect()
                            },
                            ..DevToolsContext::noop(vp)
                        };
                        let mut host_store = LocalStore(&mut store, &mut changes);
                        let (resp_bytes, _) = agent.handle_bytes(&payload, &mut host_store, &ctx);
                        let wire = HotPatchMsg::DebugResponse {
                            req_id,
                            payload: resp_bytes,
                        };
                        ws.send(Message::Binary(wire.to_bytes().unwrap().into()))
                            .unwrap();
                        handled += 1;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
    });

    ready_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    // Wait briefly until coordinator registers `ClientHello`.
    let session = DevSessionInfo::initial(
        tmp.path().to_path_buf(),
        "demo-app".to_owned(),
        vec![],
        format!("ws://{ws_addr}"),
        ws_addr.port(),
        None,
        None,
        control.local_addr().to_string(),
        files.events_path().to_path_buf(),
    );
    for _ in 0..40 {
        let status = send_control_request(&session, &ControlRequest::Status, Duration::from_secs(2)).unwrap();
        if status.hosts.iter().any(|h| h.kind == "skia") {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    // 1. GetTree: live tree, component name and place.
    let tree_ctrl = send_control_request(
        &session,
        &ControlRequest::Debug {
            host_id: Some("skia".into()),
            request: DevToolsRequest::GetTree { root: None, max_depth: 0 },
            timeout_ms: 3_000,
        },
        Duration::from_secs(4),
    )
    .unwrap();
    assert!(tree_ctrl.ok, "tree failed: {:?}", tree_ctrl.error);
    let Some(DevToolsResponse::Tree(tree)) = tree_ctrl.debug_response else {
        panic!("expected Tree response");
    };
    let card_info = tree.nodes.iter().find(|n| n.test_id.as_deref() == Some("demo-card")).unwrap();
    assert_eq!(card_info.component.as_deref(), Some("Card"));
    let place = card_info.place.as_ref().expect("place reported by the app");
    assert_eq!(place.to_string(), "src/card.rs:3:9");

    // 2. SetFieldOverride -> live background override + read back via GetNodeDetail!
    let set_ctrl = send_control_request(
        &session,
        &ControlRequest::Debug {
            host_id: None,
            request: DevToolsRequest::SetFieldOverride {
                node_id: card_info.node_id.raw(),
                table: "nv.visual".into(),
                field: "background".into(),
                value: WireValue::None,
                raw_text: Some("#ff0055".into()),
            },
            timeout_ms: 3_000,
        },
        Duration::from_secs(4),
    )
    .unwrap();
    assert!(set_ctrl.ok, "set failed: {:?}", set_ctrl.error);

    let detail_ctrl = send_control_request(
        &session,
        &ControlRequest::Debug {
            host_id: None,
            request: DevToolsRequest::GetNodeDetail {
                node_id: card_info.node_id.raw(),
                include_defaults: false,
            },
            timeout_ms: 3_000,
        },
        Duration::from_secs(4),
    )
    .unwrap();
    let Some(DevToolsResponse::NodeDetail(detail)) = detail_ctrl.debug_response else {
        panic!("expected NodeDetail");
    };
    let names: Vec<&str> = detail.components.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["App", "Card"]);
    let code = |p: &Option<SourcePlace>| p.as_ref().and_then(|p| p.code.clone());
    assert_eq!(code(&detail.components[1].defined).as_deref(), Some("render()"));
    assert_eq!(code(&detail.place).as_deref(), Some("Node(class: \"p-4 rounded-xl\")"));
    assert_eq!(detail.overridden_fields.len(), 1);
    let visual = detail.tables.iter().find(|t| t.name == "nv.visual").unwrap();
    let bg = visual.fields.iter().find(|f| f.name == "background").unwrap();
    assert_eq!(bg.value.display_compact(), "#ff0055");
    assert_eq!(bg.places[0].code.as_deref(), Some("\"p-4 rounded-xl\""));

    // 3. ResetOverrides -> restores original color.
    let reset_ctrl = send_control_request(
        &session,
        &ControlRequest::Debug {
            host_id: None,
            request: DevToolsRequest::ResetOverrides { node_id: Some(card_info.node_id.raw()) },
            timeout_ms: 3_000,
        },
        Duration::from_secs(4),
    )
    .unwrap();
    assert!(reset_ctrl.ok);

    drop(ws_hub);
    drop(control);
    let _ = host_thread.join();
}

#[test]
fn detached_devtools_ws_peer_forwards_through_dev_hub_without_polluting_hosts() {
    register_core_tables();
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
    let src_dir = tmp.path().join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let target_dir = tmp.path().join("target");
    fs::create_dir_all(&target_dir).unwrap();

    let files = Arc::new(DevSessionFiles::create(&target_dir, tmp.path(), "demo-app").unwrap());
    let (trigger_tx, _trigger_rx) = unbounded::<WatchTrigger>();
    let coord = DevCoordinator::new(
        "demo-app".to_owned(),
        vec![src_dir],
        Arc::clone(&files),
        trigger_tx,
    );
    let control = DevControlServer::bind(Arc::clone(&coord)).unwrap();

    let (ws_tx, ws_rx) = unbounded::<WsHubEvent>();
    let ws_hub = Arc::new(DevWsHub::bind("127.0.0.1:0", ws_tx).unwrap());
    coord.attach_ws_hub(Arc::clone(&ws_hub));
    let coord_ws = Arc::clone(&coord);
    std::thread::spawn(move || {
        while let Ok(ev) = ws_rx.recv() {
            coord_ws.on_ws_event(ev);
        }
    });
    let ws_addr = ws_hub.local_addr();

    // 1. Connect a simulated app host ("skia") handling 2 DevTools requests.
    let (ready_tx, ready_rx) = unbounded::<()>();
    let host_thread = std::thread::spawn(move || {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let card = {
            let mut tx = store.tx();
            let card = tx.create();
            tx.append_child(NodeId::ROOT, card);
            tx.edit::<Visual>(card).background(Rgba::rgb(10, 20, 30));
            tx.edit::<DebugId>(card).test_id("ws-target-card");
            tx.commit_into(&mut changes);
            card
        };
        struct LocalStore<'a>(&'a mut NodeStore, &'a mut ChangeSet);
        impl DevToolsStore for LocalStore<'_> {
            fn store(&self) -> &NodeStore { self.0 }
            fn edit(&mut self, f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
                let mut tx = self.0.tx();
                f(&mut tx);
                tx.commit_into(self.1);
                Ok(())
            }
        }
        let (mut ws, _) = tungstenite::connect(format!("ws://{ws_addr}")).unwrap();
        let hello = HotPatchMsg::ClientHello {
            client_kind: "skia".into(),
            bundle_hash: String::new(),
            reloaded_generation: 0,
        };
        ws.send(Message::Binary(hello.to_bytes().unwrap().into())).unwrap();
        let _ = ready_tx.send(());

        let mut agent = DevToolsAgent::new();
        let vp = Viewport { width: 640.0, height: 480.0, scale_factor: 1.0 };
        let mut handled = 0usize;
        while handled < 2 {
            let Ok(msg) = ws.read() else { break };
            if let Message::Binary(bytes) = msg
                && let Ok(HotPatchMsg::DebugRequest { req_id, payload }) = HotPatchMsg::from_bytes(&bytes)
            {
                let mut host_store = LocalStore(&mut store, &mut changes);
                let (resp_bytes, _) = agent.handle_bytes(&payload, &mut host_store, &DevToolsContext::noop(vp));
                let wire = HotPatchMsg::DebugResponse { req_id, payload: resp_bytes };
                ws.send(Message::Binary(wire.to_bytes().unwrap().into())).unwrap();
                handled += 1;
            }
        }
        let _ = card;
    });

    ready_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let session = DevSessionInfo::initial(
        tmp.path().to_path_buf(),
        "demo-app".to_owned(),
        vec![],
        format!("ws://{ws_addr}"),
        ws_addr.port(),
        None,
        None,
        control.local_addr().to_string(),
        files.events_path().to_path_buf(),
    );
    for _ in 0..40 {
        let status = send_control_request(&session, &ControlRequest::Status, Duration::from_secs(2)).unwrap();
        if status.hosts.iter().any(|h| h.kind == "skia") {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // 2. Connect a detached DevTools observer client (`client_kind: "devtools"`).
    let (mut dt_ws, _) = tungstenite::connect(format!("ws://{ws_addr}")).unwrap();
    let dt_hello = HotPatchMsg::ClientHello {
        client_kind: "devtools".into(),
        bundle_hash: String::new(),
        reloaded_generation: 0,
    };
    dt_ws.send(Message::Binary(dt_hello.to_bytes().unwrap().into())).unwrap();
    std::thread::sleep(Duration::from_millis(40));

    // Verify `devtools` observer is NOT registered in `st.ws_hosts`!
    let status = send_control_request(&session, &ControlRequest::Status, Duration::from_secs(2)).unwrap();
    assert_eq!(status.hosts.len(), 1, "devtools peer must not pollute ws_hosts: {:?}", status.hosts);
    assert_eq!(status.hosts[0].kind, "skia");

    // Helper to send a DebugRequest over the detached DevTools WebSocket and read its DebugResponse.
    let mut rpc = |req_id: u64, req: &DevToolsRequest| -> DevToolsResponse {
        let wire = HotPatchMsg::DebugRequest { req_id, payload: req.to_bytes().unwrap() };
        dt_ws.send(Message::Binary(wire.to_bytes().unwrap().into())).unwrap();
        loop {
            if let Message::Binary(bytes) = dt_ws.read().unwrap()
                && let Ok(HotPatchMsg::DebugResponse { req_id: got, payload }) = HotPatchMsg::from_bytes(&bytes)
                && got == req_id
            {
                return DevToolsResponse::from_bytes(&payload).unwrap();
            }
        }
    };

    // 3. Round-trip GetTree and SetFieldOverride through DevWsHub -> app host -> DevTools!
    let DevToolsResponse::Tree(tree) = rpc(1, &DevToolsRequest::GetTree { root: None, max_depth: 0 }) else {
        panic!("expected Tree from forwarded devtools request");
    };
    let card = tree.nodes.iter().find(|n| n.test_id.as_deref() == Some("ws-target-card")).unwrap();
    let DevToolsResponse::Ack { ok, .. } = rpc(
        2,
        &DevToolsRequest::SetFieldOverride {
            node_id: card.node_id.raw(),
            table: "nv.visual".into(),
            field: "background".into(),
            value: WireValue::None,
            raw_text: Some("#10b981".into()),
        },
    ) else {
        panic!("expected Ack from forwarded SetFieldOverride");
    };
    assert!(ok);

    // 4. Disconnecting the devtools observer leaves the coordinator clean.
    let _ = dt_ws.close(None);
    drop(dt_ws);
    std::thread::sleep(Duration::from_millis(40));
    let status_after = send_control_request(&session, &ControlRequest::Status, Duration::from_secs(2)).unwrap();
    assert!(status_after.ok, "devtools disconnect must not fail session: {:?}", status_after.error);

    drop(ws_hub);
    drop(control);
    let _ = host_thread.join();
}
