//! Slice 1c streaming SSR shell over `NodeStore`:
//! 1. CSP `style_nonce` stamping + attribute escaping + `</style` / `</script` breakout defense.
//! 2. `.nv-slot,[data-nv-dsd-host]{display:contents}` reset & `streaming_http_headers()`.
//! 3. Ephemeral `<div data-nv-dsd-host>` + Option B mid-stream wire ordering helpers.
//! 4. `render_ssr_streaming_shell` DSD placement hygiene (`<form>`, foster-parenting traps, nested
//!    and duplicate slots) with trap tags supplied by a 3P `WebTableSystem`.
//! 5. `pre_hydration_replay_script_tag` `composedPath` shadow-piercing capture, per-mount drains.

use nativeview_backend_web::{
    NV_BASE_RESET_CSS, PAGE_MOUNT_ID, REPLAY_SCRIPT_MAX_BYTES, ReplayScope, SsrDocumentOptions,
    pre_hydration_replay_script_tag,
    StreamingDocumentOptions, StreamingError, StreamingSsrSession, format_light_dom_slot_chunk,
    scoped_slot_hiding_css, streaming_http_headers, write_document_head,
};
use nativeview_tables::tables::{Accessibility, AriaRole, Typography};
use nativeview_store::{NodeId, NodeStore, Rgba, Transaction};

use crate::support::*;

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

#[test]
fn csp_style_nonce_breakout_escaping_reset_css_and_composed_path_replay() {
    assert!(
        NV_BASE_RESET_CSS
            .contains(".nv-slot,[data-nv-dsd-host]:not([hidden]){display:contents}")
            && NV_BASE_RESET_CSS.contains("[data-nv-dsd-host][hidden]{display:none}"),
        "base reset must include display:contents for DSD host and slot wrapper: {NV_BASE_RESET_CSS}"
    );
    let page = pre_hydration_replay_script_tag(PAGE_MOUNT_ID, ReplayScope::Page);
    assert!(page.contains("composedPath") && page.contains("getRootNode"));
    assert!(page.contains("getElementById('app')"));
    assert!(page.contains(".replay??={})['app']="), "drain registered per mount: {page}");
    assert!(!page.contains("__nvReplayDrain"), "no page-global drain");
    assert!(page.contains(",W]"), "page scope captures <body> shortcut keys");
    assert!(
        page.contains("AbortController")
            && page.contains("DOMParser")
            && page.contains("history.pushState")
            && page.contains("'popstate'")
            && page.contains("HN['app']=p"),
        "page scope includes pre-hydration JS-SPA navigation + nav promise handoff: {page}"
    );
    let island = pre_hydration_replay_script_tag("island-ks\"');x", ReplayScope::Island);
    assert!(island.contains("getElementById('island-ksx')"), "id sanitized: {island}");
    assert!(!island.contains("keydown'") || !island.contains("[K,"), "island scope never captures keys: {island}");
    assert!(!island.contains(",W]"));
    assert!(
        !island.contains("pushState") && !island.contains("popstate"),
        "island scope must not hijack whole-page navigation: {island}"
    );
    let long = pre_hydration_replay_script_tag(&"m".repeat(200), ReplayScope::Page);
    assert!(long.len() < REPLAY_SCRIPT_MAX_BYTES, "{} B", long.len());
    let web_shell_html = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../hosts/web-shell/index.html"),
    )
    .expect("read hosts/web-shell/index.html");
    assert!(
        web_shell_html.contains(&page),
        "hosts/web-shell/index.html <script data-nv-replay> must match pre_hydration_replay_script_tag(\"app\", Page)"
    );

    let headers = streaming_http_headers();
    assert_eq!(headers.len(), 5);
    assert!(headers.contains(&("Content-Type", "text/html; charset=utf-8")));
    assert!(headers.contains(&("Cache-Control", "private, no-store, no-transform")));
    assert!(headers.contains(&("Vary", "Cookie, Authorization")));
    assert!(headers.contains(&("X-Content-Type-Options", "nosniff")));
    assert!(headers.contains(&("X-Accel-Buffering", "no")));
    assert!(
        !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("transfer-encoding"))
    );

    let mut web = web();
    let mut store = NodeStore::new();
    commit(&mut web, &mut store, |tx| {
        let n = text(tx, 2, "Nonce test");
        tx.edit::<Typography>(n).color(Rgba::rgb(20, 40, 60));
        tx.set_children(NodeId::ROOT, &[n]);
    });

    // 1. Default `SsrDocumentOptions` omits `nonce=`.
    let no_nonce = web.render_ssr_document(&store, &SsrDocumentOptions::default());
    assert!(!no_nonce.contains("nonce="));

    // 2. Opt-in `style_nonce` stamps attribute-escaped `nonce="..."` on base & ssr `<style>`.
    let opts = SsrDocumentOptions::default().with_style_nonce("abc\"&<>123");
    let with_nonce = web.render_ssr_document(&store, &opts);
    assert!(with_nonce.contains("<style data-nv-base nonce=\"abc&quot;&amp;&lt;&gt;123\">"));
    assert!(
        with_nonce
            .contains("<style data-nv-ssr nonce=\"abc&quot;&amp;&lt;&gt;123\" data-nv-hashes=\"")
    );
    assert_eq!(
        SsrDocumentOptions::default()
            .with_style_nonce("")
            .style_nonce,
        None,
        "empty nonce must stay disabled"
    );

    // 3. Streaming `<style>` tags stamp `nonce="..."` AND escape case-insensitive `</style` breakout!
    let stream_opts = StreamingDocumentOptions {
        title: "Streaming Nonce & Escape".into(),
        style_css: ".evil{content:'</StYlE><script>alert(1)</script>'}</STYLE>".into(),
        rule_hashes: vec!["s123".into()],
        ..Default::default()
    }
    .with_style_nonce("req-nonce-42");
    let mut sess = StreamingSsrSession::new(stream_opts, ["s1"]);
    let shell = sess
        .begin_shell_with_head_scripts(
            "<div data-nv-id=\"1\"><slot name=\"nv-slot-s1\"></slot></div>",
            "<link rel=\"modulepreload\" href=\"/app.js\">",
        )
        .unwrap();
    assert!(shell.contains("<link rel=\"modulepreload\" href=\"/app.js\">"));
    assert!(shell.contains("<div id=\"app\" data-nv-stream-host=\"ssr\">\n<div data-nv-dsd-host>\n<template shadowrootmode=\"open\">\n"));
    assert!(!contains_ignore_ascii_case(&shell, "</style><script>"));
    assert!(shell.contains("<\\/StYlE>"));
    assert!(shell.contains("<\\/STYLE>"));
    assert!(shell.contains("<style data-nv-base nonce=\"req-nonce-42\">"));
    assert!(shell.contains("<style data-nv-ssr nonce=\"req-nonce-42\" data-nv-hashes=\"s123\">"));

    let chunk = sess
        .resolve_slot_with_hashes(
            "s1",
            "<span>done</span>",
            Some(".c1{color:red}</STYLE><img src=x>"),
            &["sc1".into()],
        )
        .unwrap();
    assert!(chunk.contains(
        "<style data-nv-ssr-chunk=\"s1\" nonce=\"req-nonce-42\" data-nv-hashes=\"sc1\">.c1{color:red}<\\/STYLE><img src=x></style>"
    ));
    assert!(chunk.contains(
        "<div slot=\"nv-slot-s1\" data-nv-slot=\"s1\" class=\"nv-slot\"><span>done</span></div>"
    ));
    assert!(!chunk.contains("role="));
    assert!(!chunk.contains("tabindex="));
    assert!(!chunk.contains(" id=\""));

    let q_chunk = sess.emit_query_payload(7, "AQID</ScRiPt>BA==").unwrap();
    assert_eq!(
        q_chunk,
        "<script type=\"application/x-nv-query\" data-nv-seq=\"7\">AQID\\u003c/ScRiPt>BA==</script><template data-nv-q-ack=\"7\"></template>\n"
    );
    let boot = sess.emit_async_boot_script("/boot.js?v=1&a=\"2\"").unwrap();
    assert_eq!(
        boot,
        "<script type=\"module\" async src=\"/boot.js?v=1&amp;a=&quot;2&quot;\"></script>\n"
    );
    let end = sess.finish().unwrap();
    assert_eq!(
        end,
        "<template data-nv-stream-end></template></div></div>\n</body>\n</html>\n"
    );
    assert_eq!(
        sess.emit_query_payload(8, "AA=="),
        Err(StreamingError::StreamClosed)
    );

    // 4. Live mode `<style data-nv-live-slots>` and `<style data-nv-live-slot>` also receive `nonce`.
    let live_opts = StreamingDocumentOptions::default().with_style_nonce("live-nonce");
    let live_css = scoped_slot_hiding_css(["feed"]);
    let mut live_head = String::new();
    write_document_head(&live_opts, &live_css, None, &mut live_head);
    assert!(live_head.contains("<style data-nv-live-slots nonce=\"live-nonce\">"));
    let upd = format_light_dom_slot_chunk(
        "dynamic",
        "<span>hi</span>",
        None,
        &[],
        Some("live-nonce"),
        true,
    );
    assert!(upd.contains("<style data-nv-live-slot=\"dynamic\" nonce=\"live-nonce\">"));
}

#[test]
fn dsd_placement_hygiene_rejects_form_ancestor_foster_traps_and_nested_slots() {
    let shell_err = |build: &dyn Fn(&mut Transaction<'_>)| {
        let mut web = web();
        let mut store = NodeStore::new();
        commit(&mut web, &mut store, |tx| build(tx));
        web.render_ssr_streaming_shell(&store).err()
    };

    // 1. Deeply nested inside `<form>` -> rejected.
    let err = shell_err(&|tx| {
        let form = node(tx, 2);
        tx.edit::<Accessibility>(form).role(Some(AriaRole::Form));
        let mid = node(tx, 3);
        let slot = stream_slot(tx, 4, "inside-form");
        tx.set_children(mid, &[slot]);
        tx.set_children(form, &[mid]);
        tx.set_children(NodeId::ROOT, &[form]);
    });
    assert!(
        matches!(err, Some(StreamingError::InvalidSlotPlacement(ref msg)) if msg.contains("<form>")),
        "{err:?}"
    );

    // 2. HTML5 foster-parenting traps as direct parent: table, tbody, thead, tfoot, tr, select.
    for trap in ["table", "tbody", "thead", "tfoot", "tr", "select"] {
        let err = shell_err(&|tx| {
            let parent = tagged(tx, 2, trap);
            let slot = stream_slot(tx, 3, "bad-trap");
            tx.set_children(parent, &[slot]);
            tx.set_children(NodeId::ROOT, &[parent]);
        });
        assert!(
            matches!(err, Some(StreamingError::InvalidSlotPlacement(ref msg)) if msg.contains(trap)),
            "expected foster-parent trap rejection for <{trap}>: {err:?}"
        );
    }

    // 3. Nested `data-nv-stream-slot` inside another `data-nv-stream-slot` -> rejected.
    let err = shell_err(&|tx| {
        let sus = suspense(tx, 2, "outer");
        let outer = stream_slot(tx, 3, "outer");
        let inner = stream_slot(tx, 4, "inner");
        tx.set_children(outer, &[inner]);
        tx.set_children(sus, &[outer]);
        tx.set_children(NodeId::ROOT, &[sus]);
    });
    assert!(
        matches!(err, Some(StreamingError::InvalidSlotPlacement(ref msg)) if msg.contains("nested")),
        "{err:?}"
    );

    // 4. Duplicate slot ids and unsanitizable ids -> rejected; a valid slot inside a non-trap
    //    `<table>` descendant chain (`table > div > slot`) is accepted.
    let err = shell_err(&|tx| {
        let a = pending_slot(tx, 2, 3, 4, "dup");
        let b = pending_slot(tx, 5, 6, 7, "dup");
        tx.set_children(NodeId::ROOT, &[a, b]);
    });
    assert!(
        matches!(err, Some(StreamingError::InvalidSlotPlacement(ref msg)) if msg.contains("duplicate")),
        "{err:?}"
    );
    let err = shell_err(&|tx| {
        let slot = stream_slot(tx, 2, "!!!");
        tx.set_children(NodeId::ROOT, &[slot]);
    });
    assert!(
        matches!(err, Some(StreamingError::InvalidSlotId(_))),
        "{err:?}"
    );
    let err = shell_err(&|tx| {
        let table = tagged(tx, 2, "table");
        let cell = node(tx, 3);
        let slot = stream_slot(tx, 4, "ok");
        tx.set_children(cell, &[slot]);
        tx.set_children(table, &[cell]);
        tx.set_children(NodeId::ROOT, &[table]);
    });
    assert_eq!(err, None);
}
