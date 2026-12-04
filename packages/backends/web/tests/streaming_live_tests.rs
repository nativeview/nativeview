//! Stage-1 out-of-order DSD `<slot>` streaming, `nativeview_rpc::FormPairs` decoding, `StreamingMode`
//! protocol negotiation, and scoped live slot CSS formatting.
//!
//! Full Stage-2 zero-JS live session E2E tests (HTTP/2 streaming, immutable input slots,
//! compaction cap -> PRG `303`, CSRF) live in `nativeview-sync-server` over `HtmlDsdProjection`.

mod support;

use nativeview_backend_web::{
    StreamingDocumentOptions, StreamingError, StreamingMode, StreamingSsrSession,
    scoped_slot_hiding_css, slot_placeholder_html, streaming_http_headers,
};
use nativeview_store::{NodeId, NodeStore};
use support::*;

#[test]
fn zero_js_form_bodies_decode_through_the_single_nv_rpc_decoder() {
    let pairs = nativeview_rpc::decode_form_urlencoded_limited(
        "name=Ada+Lovelace&note=Caf%C3%A9+%F0%9F%9A%80&tag=rust&tag=web&empty=&flag&bad=%ZZ%2",
        16,
    )
    .unwrap();
    assert_eq!(
        pairs,
        vec![
            ("name".into(), "Ada Lovelace".into()),
            ("note".into(), "Café 🚀".into()),
            ("tag".into(), "rust".into()),
            ("tag".into(), "web".into()),
            ("empty".into(), "".into()),
            ("flag".into(), "".into()),
            ("bad".into(), "%ZZ%2".into()),
        ]
    );
    let form = nativeview_rpc::FormPairs::from_urlencoded_limited("a=1&b=hello+world&a=2", 16).unwrap();
    assert_eq!(form.get("a"), Some("2"));
    assert_eq!(form.get("b"), Some("hello world"));
    assert!(nativeview_rpc::decode_form_urlencoded_limited("a=1&b=2&c=3", 2).is_err());
}

#[test]
fn stage1_dsd_slot_out_of_order_streaming_resolves_slot2_before_slot1_with_zero_js() {
    let opts = StreamingDocumentOptions {
        title: "Stage 1 OOO Stream".into(),
        ..Default::default()
    };
    let mut session = StreamingSsrSession::new(opts, ["slot-1", "slot-2"]);
    let s1 = slot_placeholder_html("slot-1", "<p>Loading slot 1...</p>").unwrap();
    let s2 = slot_placeholder_html("slot-2", "<p>Loading slot 2...</p>").unwrap();

    let shell = session
        .begin_shell(&format!("<main>{s1}{s2}</main>"))
        .unwrap();
    assert!(shell.contains("<template shadowrootmode=\"open\">"));
    assert!(shell.contains("<slot name=\"nv-slot-slot-1\"><p>Loading slot 1...</p></slot>"));
    assert!(shell.contains("<slot name=\"nv-slot-slot-2\"><p>Loading slot 2...</p></slot>"));
    assert!(shell.contains("<style data-nv-base>"));
    assert!(!session.all_slots_resolved());

    // Resolve slot-2 BEFORE slot-1 (out-of-order async completion!).
    let mut frag2 = web();
    let mut store2 = NodeStore::new();
    commit(&mut frag2, &mut store2, |tx| {
        let t = text(tx, 20, "Resolved Slot 2 First");
        tx.set_children(NodeId::ROOT, &[t]);
    });

    let chunk2 = session
        .resolve_slot_from_backend("slot-2", &frag2, &store2)
        .unwrap();
    let chunk1 = session
        .resolve_slot(
            "slot-1",
            "<div data-nv-id=\"10\">Resolved Slot 1 Second</div>",
            None,
        )
        .unwrap();
    assert!(session.all_slots_resolved());
    assert_eq!(session.resolved_order(), &["slot-2", "slot-1"]);

    let trailer = session.finish().unwrap();
    assert!(session.is_closed());
    assert_eq!(session.finish(), Err(StreamingError::StreamClosed));

    let full_doc = format!("{shell}{chunk2}{chunk1}{trailer}");
    assert!(
        !full_doc.contains("<script"),
        "Stage-1 DSD streaming must emit zero <script tags"
    );
    let pos2 = full_doc.find("slot=\"nv-slot-slot-2\"").unwrap();
    let pos1 = full_doc.find("slot=\"nv-slot-slot-1\"").unwrap();
    assert!(
        pos2 < pos1,
        "slot-2 must arrive before slot-1 in streamed wire output"
    );
    assert!(full_doc.ends_with("</body>\n</html>\n"));
}

#[test]
fn streaming_mode_negotiation_headers_and_scoped_slot_hiding_css() {
    assert_eq!(
        StreamingMode::negotiate(false, true),
        StreamingMode::AsyncSsrWithPrgFallback
    );
    assert_eq!(
        StreamingMode::negotiate(true, false),
        StreamingMode::AsyncSsrWithPrgFallback
    );
    assert_eq!(
        StreamingMode::negotiate(true, true),
        StreamingMode::ZeroJsLiveStream
    );

    let headers = streaming_http_headers();
    assert!(headers.contains(&("Content-Type", "text/html; charset=utf-8")));
    assert!(headers.contains(&("Cache-Control", "private, no-store, no-transform")));
    assert!(headers.contains(&("Vary", "Cookie, Authorization")));
    assert!(headers.contains(&("X-Content-Type-Options", "nosniff")));
    assert!(headers.contains(&("X-Accel-Buffering", "no")));
    assert!(!headers.iter().any(|(k, _)| *k == "Transfer-Encoding"));

    let css = scoped_slot_hiding_css(["counter", "status", "counter"]);
    assert_eq!(
        css,
        "[data-nv-slot=\"counter\"]:has(~ [data-nv-slot=\"counter\"]){display:none!important}[data-nv-slot=\"status\"]:has(~ [data-nv-slot=\"status\"]){display:none!important}"
    );
}
