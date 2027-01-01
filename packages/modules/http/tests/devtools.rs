#![cfg(test)]
#![cfg(feature = "devtools")]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;

use nativeview_abi::{EventBatchBuf, FrameId, NvModStatus, SurfaceId, TimestampUs};
use nativeview_engine::Viewport;
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_http::{
    DevToolsHttpClient, HttpAsyncBackend, HttpClient, HttpDevToolsRecorder, HttpDoneFn, HttpHeader,
    HttpRequest, HttpResponse, HttpTraceInput, SsrfPolicy, http_devtools_plugin,
};
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::NodeStore;
use nativeview_tables::tables::DebugId;
use nativeview_test_support::text::has_live_text;
use nativeview_view::ReactiveSurface;
use nativeview_view::devtools::PluginSurfaceView;

mod support;
use support::read_http_req_head;

struct MockAsyncBackend {
    status: u16,
    body: Vec<u8>,
}

impl HttpAsyncBackend for MockAsyncBackend {
    fn send(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64> {
        on_done(Ok(HttpResponse {
            status: self.status,
            headers: vec![HttpHeader {
                name: "Content-Type".to_owned(),
                value: "application/json".to_owned(),
            }],
            body: self.body.clone(),
            final_url: req.url,
            protocol: nativeview_http::HttpProtocol::Http11,
            metrics: None,
        }));
        None
    }
}

fn make_ctx(store: &NodeStore) -> PluginInspectContext<'_> {
    PluginInspectContext {
        store,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    }
}

fn click_test_id(
    host: &mut ReactiveSurface,
    plugin: &mut dyn DevToolsPlugin,
    pctx: &PluginInspectContext<'_>,
    pending_ev: &Rc<RefCell<Option<PluginUiEvent>>>,
    frame_slot: &Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>>,
    test_id: &str,
    frame_num: u64,
) {
    let btn_local = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == test_id)
        })
        .unwrap_or_else(|| panic!("mirrored test_id `{test_id}` not found"));

    let mut batch = EventBatchBuf::new();
    batch.push_press(
        SurfaceId::from_raw_or_null(1),
        btn_local,
        TimestampUs(frame_num * 10),
        4.0,
        4.0,
    );
    host.dispatch_events(batch.as_validated());

    let forwarded = pending_ev
        .borrow_mut()
        .take()
        .unwrap_or_else(|| panic!("expected forwarded PluginUiEvent for `{test_id}`"));
    let delta = plugin
        .dispatch_ui_event(&forwarded, pctx)
        .expect("plugin dispatch_ui_event delta");
    assert!(!delta.reset);
    host.run_in_runtime(|| {
        frame_slot.get().unwrap().set(Some(delta));
    });
    host.reconcile(FrameId(frame_num));
}

#[test]
fn recorder_ring_buffer_evicts_oldest_and_bounds_previews() {
    let rec = HttpDevToolsRecorder::with_capacity(3);
    for i in 1..=5u64 {
        let id = rec.record(HttpTraceInput {
            kind: "http".into(),
            method: "GET".into(),
            url_or_proc: format!("https://example.com/{i}"),
            status: Some(200),
            duration_ms: nativeview_abi::DurationMs(i as u32),
            req_bytes: 0,
            resp_bytes: 1024,
            headers_summary: "x-long: ".to_owned() + &"a".repeat(500),
            body_preview: "b".repeat(500),
            error: None,
            timestamp_ms: nativeview_abi::TimestampMs(1000 + i),
            metrics: None,
        });
        assert_eq!(id, i);
    }

    let entries = rec.entries();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].id, 3);
    assert_eq!(entries[2].id, 5);
    assert!(entries[0].headers_summary.len() <= 256);
    assert!(entries[0].body_preview.len() <= 256);
}

#[test]
fn devtools_http_client_async_records_and_simulates_faults() {
    let rec = Arc::new(HttpDevToolsRecorder::new());
    let client = DevToolsHttpClient::new(
        MockAsyncBackend {
            status: 201,
            body: br#"{"ok":true}"#.to_vec(),
        },
        Arc::clone(&rec),
    );

    // 1. Normal request recorded with status, headers, and preview.
    let res_slot = Arc::new(std::sync::Mutex::new(None));
    let out = Arc::clone(&res_slot);
    client.send(
        HttpRequest::post("https://api.example.com/items", b"hello".to_vec()),
        Box::new(move |r| {
            *out.lock().unwrap() = Some(r);
        }),
    );
    let resp = res_slot
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .expect("ok response");
    assert_eq!(resp.status, 201);
    assert_eq!(rec.len(), 1);
    let e0 = &rec.entries()[0];
    assert_eq!(e0.kind, "http");
    assert_eq!(e0.method, "POST");
    assert_eq!(e0.status, Some(201));
    assert_eq!(e0.req_bytes, 5);
    assert_eq!(e0.resp_bytes, 11);
    assert_eq!(e0.body_preview, r#"{"ok":true}"#);

    // 2. Offline mode blocks request without hitting inner backend.
    rec.set_offline(true);
    let out = Arc::clone(&res_slot);
    client.send(
        HttpRequest::get("https://api.example.com/offline"),
        Box::new(move |r| {
            *out.lock().unwrap() = Some(r);
        }),
    );
    let err = res_slot.lock().unwrap().take().unwrap().unwrap_err();
    assert_eq!(err, NvModStatus::IoError);
    assert_eq!(rec.entries()[1].status, None);
    assert!(
        rec.entries()[1]
            .error
            .as_deref()
            .unwrap()
            .contains("offline")
    );

    // 3. Force 500 overrides response status with synthetic body.
    rec.set_offline(false);
    rec.set_force_status(Some(500));
    let out = Arc::clone(&res_slot);
    client.send(
        HttpRequest::get("https://api.example.com/boom"),
        Box::new(move |r| {
            *out.lock().unwrap() = Some(r);
        }),
    );
    let forced = res_slot
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .expect("synthetic 500");
    assert_eq!(forced.status, 500);
    assert_eq!(rec.entries()[2].status, Some(500));
    assert!(rec.entries()[2].is_error());
}

#[test]
fn devtools_http_client_sync_records_loopback_and_latency() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\npong",
            );
        }
    });

    let rec = Arc::new(HttpDevToolsRecorder::new());
    rec.set_latency_ms(15);
    let client = DevToolsHttpClient::new(
        HttpClient::with_ssrf_policy(SsrfPolicy::AllowAll),
        Arc::clone(&rec),
    );
    let resp = client
        .send(&HttpRequest::get(format!("http://{addr}/ping")))
        .expect("loopback GET");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"pong");
    server.join().unwrap();

    let entries = rec.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].status, Some(200));
    assert_eq!(entries[0].body_preview, "pong");
    assert!(
        entries[0].duration_ms.0 >= 10,
        "expected simulated latency >= 10ms, got {}",
        entries[0].duration_ms
    );
}

#[test]
fn http_devtools_plugin_headless_and_ui_roundtrip() {
    let rec = Arc::new(HttpDevToolsRecorder::new());
    let mut plugin = http_devtools_plugin(Arc::clone(&rec));

    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.http");
    assert_eq!(meta.title, "Network");
    assert_eq!(meta.category, "network");
    assert!(meta.has_ui);
    assert!(meta.actions.iter().any(|a| a.name == "set_offline"));
    assert!(meta.actions.iter().any(|a| a.name == "set_latency_ms"));
    assert!(meta.actions.iter().any(|a| a.name == "set_force_status"));
    assert!(meta.actions.iter().any(|a| a.name == "clear"));

    let inspected = NodeStore::new();
    let pctx = make_ctx(&inspected);

    // Seed two entries via headless `record_entry` invoke.
    plugin
        .invoke(
            "record_entry",
            &[
                ("method".into(), PluginValue::str("GET")),
                ("url".into(), PluginValue::str("https://api.nv.dev/users")),
                ("status".into(), PluginValue::Int(200)),
                ("duration_ms".into(), PluginValue::Int(42)),
                ("resp_bytes".into(), PluginValue::Int(512)),
            ],
            &pctx,
        )
        .expect("record 200");
    plugin
        .invoke(
            "record_entry",
            &[
                ("method".into(), PluginValue::str("POST")),
                ("url".into(), PluginValue::str("https://api.nv.dev/orders")),
                ("status".into(), PluginValue::Int(503)),
                ("duration_ms".into(), PluginValue::Int(120)),
                ("error".into(), PluginValue::str("upstream unavailable")),
            ],
            &pctx,
        )
        .expect("record 503");

    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("total"), Some(&PluginValue::Int(2)));
    assert_eq!(snap.get("ok_count"), Some(&PluginValue::Int(1)));
    assert_eq!(snap.get("error_count"), Some(&PluginValue::Int(1)));

    // Mount UI into a mirrored host ReactiveSurface via PluginSurfaceView.
    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    assert!(frame0.reset);

    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let frame_slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        frame_slot_init.set(Some(sig));
        PluginSurfaceView::new("http-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    assert!(has_live_text(host.store(), "Total: 2"));
    assert!(has_live_text(host.store(), "https://api.nv.dev/users"));
    assert!(has_live_text(host.store(), "https://api.nv.dev/orders"));

    // Click Offline toggle in mirrored UI -> mutates recorder state immediately.
    click_test_id(
        &mut host,
        &mut plugin,
        &pctx,
        &pending_ev,
        &frame_slot,
        "nv-http-offline",
        2,
    );
    assert!(rec.is_offline());
    assert!(has_live_text(host.store(), "OFFLINE"));

    // Click 250ms, 1000ms, and 0ms latency presets.
    click_test_id(
        &mut host,
        &mut plugin,
        &pctx,
        &pending_ev,
        &frame_slot,
        "nv-http-lat-250",
        3,
    );
    assert_eq!(rec.latency_ms(), 250);
    click_test_id(
        &mut host,
        &mut plugin,
        &pctx,
        &pending_ev,
        &frame_slot,
        "nv-http-lat-1000",
        4,
    );
    assert_eq!(rec.latency_ms(), 1000);
    click_test_id(
        &mut host,
        &mut plugin,
        &pctx,
        &pending_ev,
        &frame_slot,
        "nv-http-lat-0",
        5,
    );
    assert_eq!(rec.latency_ms(), 0);

    // Click Force 500 toggle.
    click_test_id(
        &mut host,
        &mut plugin,
        &pctx,
        &pending_ev,
        &frame_slot,
        "nv-http-force-500",
        6,
    );
    assert_eq!(rec.force_status(), Some(500));

    // Click Errors Only -> hides 200 GET row, keeps 503 POST row.
    click_test_id(
        &mut host,
        &mut plugin,
        &pctx,
        &pending_ev,
        &frame_slot,
        "nv-http-errors-only",
        7,
    );
    assert!(!has_live_text(host.store(), "https://api.nv.dev/users"));
    assert!(has_live_text(host.store(), "https://api.nv.dev/orders"));

    // Click Clear -> empties recorder and updates UI summary to Total: 0.
    click_test_id(
        &mut host,
        &mut plugin,
        &pctx,
        &pending_ev,
        &frame_slot,
        "nv-http-clear",
        8,
    );
    assert!(rec.is_empty());
    assert!(has_live_text(host.store(), "Total: 0"));

    // Headless invoke actions toggle controls back cleanly and reject invalid args.
    plugin
        .invoke(
            "set_offline",
            &[("offline".into(), PluginValue::Bool(false))],
            &pctx,
        )
        .unwrap();
    plugin
        .invoke(
            "set_latency_ms",
            &[("latency_ms".into(), PluginValue::Int(0))],
            &pctx,
        )
        .unwrap();
    plugin
        .invoke(
            "set_force_status",
            &[("status".into(), PluginValue::Null)],
            &pctx,
        )
        .unwrap();
    assert!(!rec.is_offline());
    assert_eq!(rec.latency_ms(), 0);
    assert_eq!(rec.force_status(), None);

    assert!(
        plugin
            .invoke(
                "set_latency_ms",
                &[("latency_ms".into(), PluginValue::Int(-5))],
                &pctx
            )
            .is_err()
    );
    assert!(
        plugin
            .invoke(
                "set_force_status",
                &[("status".into(), PluginValue::Int(999))],
                &pctx
            )
            .is_err()
    );
    assert!(plugin.invoke("unknown_action", &[], &pctx).is_err());
}

#[test]
fn binary_body_preview_and_rpc_kind_classification() {
    let rec = Arc::new(HttpDevToolsRecorder::new());
    let client = DevToolsHttpClient::new(
        MockAsyncBackend {
            status: 200,
            body: vec![0xff, 0xfe, 0x00, 0x01],
        },
        Arc::clone(&rec),
    );
    let mut req = HttpRequest::post("https://api.example.com/rpc/demo.v1.Echo/Ping", vec![1, 2]);
    req.headers.push(HttpHeader {
        name: "Content-Type".into(),
        value: "application/cbor".into(),
    });
    client.send(req, Box::new(|_| {}));

    let entries = rec.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, "rpc");
    assert_eq!(entries[0].body_preview, "<binary 4 B>");
}

#[test]
fn devtools_wrapper_captures_transaction_metrics() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let _ = read_http_req_head(&mut s);
        let _ =
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
    });

    let rec = Arc::new(HttpDevToolsRecorder::new());
    let client = DevToolsHttpClient::new(
        HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback),
        Arc::clone(&rec),
    );
    let resp = client
        .send(&HttpRequest::get(format!("http://{addr}/metrics")))
        .unwrap();
    assert_eq!(resp.body, b"hello");

    let entries = rec.entries();
    assert_eq!(entries.len(), 1);
    let m = entries[0]
        .metrics
        .as_ref()
        .expect("DevTools trace entry must record HttpTransactionMetrics");
    assert_eq!(m.response_decoded_bytes, 5);
    assert_eq!(m.remote_ip.as_deref(), Some("127.0.0.1"));
    server.join().unwrap();
}
