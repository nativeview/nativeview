//! Unit & integration tests for `nativeview-webview`: URL policy, SSR-bootstrap `WebView` table,
//! `MemoryWebView` lifecycle, `surface_scoped` teardown, Direct-FFI events, and `ServiceSlots`.

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceId, SurfaceToken};
use nativeview_host_services::ServiceSlots;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_webview::{
    box_web_view_host_ops, clamp_message_body, is_safe_webview_url, is_valid_data_partition,
    validate_data_partition, validate_message_body, validate_webview_url, DirectWebViewClient,
    MemoryWebView, WebView, WebViewAsyncBackend, WebViewBackend, WebViewConfig,
    WebViewDirectEvent, MAX_DATA_PARTITION_BYTES, MAX_MESSAGE_BYTES, MAX_URL_BYTES,
    NV_MOD_WEB_VIEW_SERVICE_ID,
};

#[derive(Default)]
struct RecordedEvents {
    items: Mutex<Vec<(SurfaceToken, WebViewDirectEvent)>>,
}

unsafe extern "C" fn record_event_cb(
    sink_ctx: *mut c_void,
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    if service_id != NV_MOD_WEB_VIEW_SERVICE_ID || sink_ctx.is_null() {
        return NvModStatus::InvalidArg.as_i32();
    }
    let slice = if len == 0 {
        &[]
    } else {
        // SAFETY: Direct-FFI emit passes a valid slice for the call duration.
        unsafe { core::slice::from_raw_parts(ptr, len) }
    };
    if let Some(ev) = WebViewDirectEvent::read_direct(event_id, slice) {
        // SAFETY: `sink_ctx` points to a pinned `RecordedEvents` for the duration of the test.
        let rec = unsafe { &*(sink_ctx as *const RecordedEvents) };
        rec.items
            .lock()
            .expect("lock")
            .push((target.canonicalize(), ev));
    }
    NvModStatus::Ok.as_i32()
}

#[test]
fn url_policy_allows_only_safe_schemes_and_bounds() {
    assert_eq!(validate_webview_url("https://example.com"), Some("https://example.com"));
    assert_eq!(
        validate_webview_url("HTTPS://Example.COM/path?q=1"),
        Some("HTTPS://Example.COM/path?q=1")
    );
    assert_eq!(
        validate_webview_url("  HtTp://example.com/a"),
        Some("HtTp://example.com/a")
    );
    assert_eq!(validate_webview_url("about:blank"), Some("about:blank"));
    assert_eq!(validate_webview_url("ABOUT:BLANK"), Some("ABOUT:BLANK"));
    assert_eq!(validate_webview_url("  about:blank"), Some("about:blank"));

    let max_valid = format!("https://{}", "a".repeat(MAX_URL_BYTES - 8));
    assert_eq!(max_valid.len(), MAX_URL_BYTES);
    assert!(is_safe_webview_url(&max_valid));

    let too_long = format!("https://{}", "a".repeat(MAX_URL_BYTES - 7));
    assert_eq!(too_long.len(), MAX_URL_BYTES + 1);
    assert!(!is_safe_webview_url(&too_long));

    let leading_space_over = format!("{}https://a.com", " ".repeat(MAX_URL_BYTES));
    assert!(!is_safe_webview_url(&leading_space_over));

    for bad in [
        "",
        "   ",
        "https://",
        "https:// ",
        "https:///path",
        "https://foo bar/path",
        "http://",
        "http:// ",
        "ht tps://x",
        "https ://x",
        "about:blank\t",
        "about:blank ",
        "about:srcdoc",
        "\thttps://example.com",
        "\nhttps://example.com",
        "https://example.com/\r\nX:1",
        "https://example.com/\x01",
        "https://example.com/\x1f",
        "https://example.com/\x7f",
        "https://a\0b",
        "javascript:alert(1)",
        "JAVASCRIPT:alert(1)",
        "data:text/html,hi",
        "file:///etc/passwd",
        "vbscript:msgbox(1)",
        "//evil.example/path",
    ] {
        assert!(!is_safe_webview_url(bad), "expected URL to be rejected: {bad:?}");
    }
}

#[test]
fn message_policy_bounds_and_utf8_clamping() {
    assert!(validate_message_body("hello").is_ok());
    let over = "x".repeat(MAX_MESSAGE_BYTES + 1);
    assert_eq!(validate_message_body(&over), Err(NvModStatus::InvalidArg));

    let emoji_over = "🚀".repeat(MAX_MESSAGE_BYTES / 4 + 2);
    let clamped = clamp_message_body(&emoji_over);
    assert!(clamped.len() <= MAX_MESSAGE_BYTES);
    assert_eq!(clamped.len() % 4, 0);
}

#[test]
fn data_partition_policy_allows_only_safe_ascii_identifiers() {
    assert_eq!(MAX_DATA_PARTITION_BYTES, 128);
    assert_eq!(validate_data_partition("origin-a"), Some("origin-a"));
    assert_eq!(validate_data_partition("com.example_1.v2"), Some("com.example_1.v2"));
    assert_eq!(validate_data_partition("a"), Some("a"));

    let max_ok = "a".repeat(MAX_DATA_PARTITION_BYTES);
    assert_eq!(validate_data_partition(&max_ok), Some(max_ok.as_str()));

    let too_long = "a".repeat(MAX_DATA_PARTITION_BYTES + 1);
    assert!(!is_valid_data_partition(&too_long));

    for bad in [
        "",
        ".",
        "..",
        "a..b",
        "..leading",
        "trailing..",
        "a/b",
        "a\\b",
        "has space",
        "tab\tid",
        "line\nid",
        "nul\0id",
        "semi;id",
        "colon:id",
        "utf8-é",
    ] {
        assert!(!is_valid_data_partition(bad), "expected partition to be rejected: {bad:?}");
    }
}

#[test]
fn slim_webview_table_has_zero_events_and_expected_defaults() {
    assert_eq!(WebView::DESC.events_word, 0xFF);
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<WebView>(n).initial_url("https://nv.dev");
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let row = store.try_row::<WebView>(n).expect("webview row");
    assert_eq!(row.session_id(), nativeview_webview::WebViewSessionId::NONE);
    assert!(row.scrollable());
    assert_eq!(row.initial_url(), "https://nv.dev");
    assert!(changes.created.contains(&n));
}

#[test]
fn memory_webview_lifecycle_events_surface_teardown_and_service_slot() {
    let rec = Box::new(RecordedEvents::default());
    let sink = NvDirectEventSink {
        sink_ctx: (&*rec as *const RecordedEvents) as *mut c_void,
        emit_fn: Some(record_event_cb),
    };
    let mem = Arc::new(MemoryWebView::new());
    mem.set_event_sink(Some(sink));
    mem.set_script_evaluator(Some(Arc::new(|sid, js| Ok(format!("s{sid}:{js}")))));

    let s1 = SurfaceToken::new(SurfaceId::from_raw_or_null(1), 1);
    let s2 = SurfaceToken::new(SurfaceId::from_raw_or_null(2), 1);

    let slots = ServiceSlots::builder()
        .set::<nativeview_webview::WebViewService>(Arc::new(nativeview_webview::WebViewService::new(Arc::clone(&mem))))
        .build();
    let via_slot = slots.get::<nativeview_webview::WebViewService>().expect("SLOT_WEBVIEW registered");
    assert!(via_slot.capabilities(s1).expect("caps").supported);

    assert_eq!(
        mem.create_session(
            s1,
            WebViewConfig {
                initial_url: "javascript:alert(1)".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
                data_partition: None,
                ephemeral: false,
            },
        ),
        Err(NvModStatus::InvalidArg)
    );

    for bad_partition in ["", ".", "..", "a..b", "a/b", "a\\b", "bad id", &"x".repeat(MAX_DATA_PARTITION_BYTES + 1)] {
        assert_eq!(
            mem.create_session(
                s1,
                WebViewConfig {
                    initial_url: "https://example.com".into(),
                    allows_back_forward: true,
                    javascript_enabled: true,
                    user_agent: None,
                    data_partition: Some(bad_partition.to_owned()),
                    ephemeral: false,
                },
            ),
            Err(NvModStatus::InvalidArg),
            "expected invalid data_partition {bad_partition:?} to fail"
        );
    }

    let sid1 = mem
        .create_session(
            s1,
            WebViewConfig {
                initial_url: "https://example.com/start".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: Some("NvTest/1".into()),
                data_partition: Some("origin_a.v1".into()),
                ephemeral: false,
            },
        )
        .expect("create sid1");
    let snap1 = mem.session_snapshot(sid1).expect("snap1");
    assert_eq!(snap1.data_partition.as_deref(), Some("origin_a.v1"));
    assert!(!snap1.ephemeral);

    let sid2 = mem
        .create_session(
            s2,
            WebViewConfig {
                initial_url: "https://example.com/other".into(),
                allows_back_forward: true,
                javascript_enabled: false,
                user_agent: None,
                data_partition: None,
                ephemeral: true,
            },
        )
        .expect("create sid2");
    let snap2 = mem.session_snapshot(sid2).expect("snap2");
    assert_eq!(snap2.data_partition, None);
    assert!(snap2.ephemeral);

    assert_eq!(
        mem.navigate(s2, sid1, "https://example.com/hijack"),
        Err(NvModStatus::NotFound)
    );

    mem.navigate(s1, sid1, "https://example.com/page2").expect("navigate");
    assert_eq!(mem.current_url(s1, sid1).expect("url"), "https://example.com/page2");
    let nav = mem.navigation_state(s1, sid1).expect("nav state");
    assert!(nav.can_go_back && !nav.can_go_forward && nav.progress_bps == 10_000);

    mem.go_back(s1, sid1).expect("go_back");
    assert_eq!(mem.current_url(s1, sid1).expect("url"), "https://example.com/start");
    assert!(mem.navigation_state(s1, sid1).expect("nav").can_go_forward);

    mem.go_forward(s1, sid1).expect("go_forward");
    assert_eq!(mem.current_url(s1, sid1).expect("url"), "https://example.com/page2");

    mem.set_allows_back_forward(s1, sid1, false).expect("disable bf");
    assert_eq!(mem.go_back(s1, sid1), Err(NvModStatus::PermissionDenied));

    assert_eq!(
        mem.load_html(s1, sid1, "<h1>Hi</h1>", Some("file:///etc/passwd".into())),
        Err(NvModStatus::InvalidArg)
    );
    mem.load_html(s1, sid1, "<h1>Hi</h1>", Some("https://example.com/base".into()))
        .expect("load_html");
    assert_eq!(mem.current_url(s1, sid1).expect("url"), "https://example.com/base");

    mem.post_message(s1, sid1, r#"{"ping":1}"#).expect("post_message");
    assert_eq!(
        mem.post_message(s2, sid2, r#"{"denied":1}"#),
        Err(NvModStatus::PermissionDenied)
    );
    mem.emit_page_message(sid1, "pong").expect("emit_page_message");
    mem.emit_navigation_error(sid1, -1009, "offline").expect("emit_error");

    let eval_out = Arc::new(Mutex::new(None));
    let eval_out_cb = Arc::clone(&eval_out);
    assert!(mem
        .evaluate_script(
            s1,
            sid1,
            "1 + 1",
            Box::new(move |res| *eval_out_cb.lock().expect("lock") = Some(res)),
        )
        .is_none());
    assert_eq!(
        eval_out.lock().expect("lock").take(),
        Some(Ok(format!("s{sid1}:1 + 1")))
    );

    let denied_out = Arc::new(Mutex::new(None));
    let denied_cb = Arc::clone(&denied_out);
    assert!(mem
        .evaluate_script(
            s2,
            sid2,
            "1 + 1",
            Box::new(move |res| *denied_cb.lock().expect("lock") = Some(res)),
        )
        .is_none());
    assert_eq!(
        denied_out.lock().expect("lock").take(),
        Some(Err(NvModStatus::PermissionDenied))
    );

    let ops = box_web_view_host_ops(Arc::clone(&mem));
    let client_s1 = DirectWebViewClient::from_owned_ops(&ops, s1).expect("client");
    assert_eq!(
        client_s1.current_url(sid1).expect("current_url"),
        "https://example.com/base"
    );
    client_s1.on_surface_teardown(s1);
    assert_eq!(mem.session_count(), 1);
    assert_eq!(mem.current_url(s1, sid1), Err(NvModStatus::NotFound));
    assert_eq!(
        mem.current_url(s2, sid2).expect("s2 url"),
        "https://example.com/other"
    );

    let events = rec.items.lock().expect("lock");
    assert!(events.iter().any(|(t, ev)| *t == s1
        && matches!(ev, WebViewDirectEvent::Message { session_id, body } if *session_id == sid1 && body == "pong")));
    assert!(events.iter().any(|(t, ev)| *t == s1
        && matches!(ev, WebViewDirectEvent::Error { session_id, code: -1009, .. } if *session_id == sid1)));
    assert!(events.iter().any(|(t, ev)| *t == s2
        && matches!(ev, WebViewDirectEvent::LoadEnd { session_id, .. } if *session_id == sid2)));
}

#[test]
fn memory_webview_suppresses_events_for_null_owner_surface() {
    let rec = Box::new(RecordedEvents::default());
    let sink = NvDirectEventSink {
        sink_ctx: (&*rec as *const RecordedEvents) as *mut c_void,
        emit_fn: Some(record_event_cb),
    };
    let mem = MemoryWebView::new();
    mem.set_event_sink(Some(sink));

    let sid = mem
        .create_session(
            SurfaceToken::NULL,
            WebViewConfig {
                initial_url: "https://example.com/null-owner".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
                data_partition: None,
                ephemeral: false,
            },
        )
        .expect("create null-owner session");
    mem.navigate(SurfaceToken::NULL, sid, "https://example.com/next")
        .expect("navigate");
    mem.emit_page_message(sid, "secret").expect("emit_page_message");
    mem.emit_navigation_error(sid, -1, "err").expect("emit_error");

    assert!(
        rec.items.lock().expect("lock").is_empty(),
        "null-owner sessions must never broadcast SurfaceToken::NULL events"
    );
}
