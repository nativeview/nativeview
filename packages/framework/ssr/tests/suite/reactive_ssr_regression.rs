//! Regression tests for `nativeview-ssr` `ReactiveSsr` (`--features view`):
//! - Finding #2: XSS / `<script>` breakout escaping in `push_state_snapshot_tag`.
//! - Finding #8: Streaming per-slot snapshot updates, empty-after-dispose state emission, and
//!   deadline backpressure preservation of finalized `StateSlab` snapshot.
//! - Finding #9: Reject empty/invalid `StreamingSuspense` `slot_id`, reject suspended plain
//!   `SuspenseBoundary`, and bubble nested `StreamingSuspense` to its outer slot.
//! - Finding #13: `extract_state_snapshot` skipping HTML comments, `<script>`, `<style>`,
//!   `<textarea>`, and quoted attributes.

use core::time::Duration;
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_web::{StreamingError, WebBackend};
use nativeview_http_hyper::HttpBody;
use nativeview_reactive::{
    spawn, try_use_context, FlatStr, LocalSignal, Signal, SuspenseContext, SNAPSHOT_HEADER_BYTES,
};
use nativeview_ssr::{
    extract_state_snapshot, push_state_snapshot_tag, render_reactive_stream, SsrError,
    SsrLocalPool, SsrLocalPoolConfig, SsrPageOptions, StreamPlan, StreamingSuspense,
};
use nativeview_view::{For, Node, ReactiveSurface, RetainPolicy, Show, SuspenseBoundary, Text};
use tokio::sync::Notify;

use super::support::{collect_all_html, read_next_chunk, web_backend};

// ---------------------------------------------------------------------------
// Finding #2: XSS / `</script>` & `<!--` breakout protection
// ---------------------------------------------------------------------------

#[test]
fn push_state_snapshot_tag_escapes_script_breakout_and_roundtrips_valid_base64() {
    let hostile = "AAAA</script><script>alert(1)</script><!--comment</SCRIPT>";
    let mut html = String::new();
    push_state_snapshot_tag(hostile, &mut html);

    assert_eq!(
        html.matches("</script>").count(),
        1,
        "only the real closing </script> tag may appear: {html}"
    );
    assert!(
        !html.contains("</script><script>alert(1)"),
        "hostile script breakout must be escaped: {html}"
    );
    assert!(
        !html.contains("<!--"),
        "HTML comment-open sequence inside script must be escaped: {html}"
    );
    assert!(html.contains("\\u003c/script>"), "{html}");
    assert!(html.contains("\\u003c!--"), "{html}");
    assert!(html.contains("\\u003c/SCRIPT>"), "{html}");

    // Valid Base64 round-trips cleanly through `push_state_snapshot_tag` + `extract_state_snapshot`.
    let payload = b"NVSS-test-payload-bytes-\x00\x01\xff";
    let b64 = BASE64_STANDARD.encode(payload);
    let mut doc = String::from("<html><body>");
    push_state_snapshot_tag(&b64, &mut doc);
    doc.push_str("</body></html>");
    assert_eq!(
        extract_state_snapshot(&doc).expect("decode valid snapshot"),
        Some(payload.to_vec())
    );
}

// ---------------------------------------------------------------------------
// Finding #13: `extract_state_snapshot` ignores comments, raw-text elements, and attrs
// ---------------------------------------------------------------------------

#[test]
fn extract_state_snapshot_skips_comments_scripts_styles_textarea_and_attrs() {
    let real_bytes = b"real-state-slab-payload";
    let real_b64 = BASE64_STANDARD.encode(real_bytes);
    let fake_b64 = BASE64_STANDARD.encode(b"FAKE_SPOOFED_PAYLOAD");

    let mut html = String::new();
    html.push_str("<!doctype html><html><head>");
    html.push_str("<style>/* <script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">");
    html.push_str(&fake_b64);
    html.push_str("</script><template data-nv-state-ack></template> */</style>");
    html.push_str("</head><body>");
    // Fake snapshot inside HTML comment.
    html.push_str("<!-- <script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">");
    html.push_str(&fake_b64);
    html.push_str("</script><template data-nv-state-ack></template> -->");
    // Fake snapshot inside `<textarea>`.
    html.push_str("<textarea><script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">");
    html.push_str(&fake_b64);
    html.push_str("</script><template data-nv-state-ack></template></textarea>");
    // Fake snapshot inside an attribute value.
    html.push_str("<div data-doc='<script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">");
    html.push_str(&fake_b64);
    html.push_str("</script><template data-nv-state-ack></template>'></div>");
    // Real snapshot in the middle.
    push_state_snapshot_tag(&real_b64, &mut html);
    // Fake snapshot inside a `<script>` JS string literal AFTER the real snapshot.
    html.push_str("<script>const spoof = '<script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">");
    html.push_str(&fake_b64);
    html.push_str("<\\/script><template data-nv-state-ack></template>';</script>");
    // Fake snapshot inside trailing HTML comment AFTER the real snapshot.
    html.push_str("<!-- <script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">");
    html.push_str(&fake_b64);
    html.push_str("</script><template data-nv-state-ack></template> -->");
    html.push_str("</body></html>");

    assert_eq!(
        extract_state_snapshot(&html).expect("parse snapshot"),
        Some(real_bytes.to_vec()),
        "only the genuine snapshot tag must be extracted"
    );

    // Document containing ONLY fake tags inside comments/script/textarea returns `Ok(None)`.
    let fake_only = format!(
        "<!-- <script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">{fake_b64}</script><template data-nv-state-ack></template> -->\
         <script>const x = '<script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">{fake_b64}<\\/script><template data-nv-state-ack></template>';</script>\
         <textarea><script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">{fake_b64}</script><template data-nv-state-ack></template></textarea>"
    );
    assert_eq!(
        extract_state_snapshot(&fake_only).expect("ignore all fake tags"),
        None
    );
}

// ---------------------------------------------------------------------------
// Finding #8: Per-slot snapshots, empty-after-dispose state, and deadline backpressure
// ---------------------------------------------------------------------------

#[tokio::test]
async fn reactive_ssr_emits_per_slot_state_snapshot_before_each_resolved_slot() {
    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool init");
    let slot1_gate = Arc::new(Notify::new());
    let slot2_gate = Arc::new(Notify::new());
    let g1 = Arc::clone(&slot1_gate);
    let g2 = Arc::clone(&slot2_gate);

    let resp = render_reactive_stream(
        &pool,
        SsrPageOptions::new("Per-Slot Snapshots", web_backend),
        StreamPlan::default().with_total_deadline(Duration::from_secs(5)),
        move || {
            ReactiveSurface::new(SurfaceId::ROOT, move || {
                let s1 = Signal::<FlatStr>::persisted("per_slot.s1", "INIT1".to_owned());
                let s2 = Signal::<FlatStr>::persisted("per_slot.s2", "INIT2".to_owned());
                Node::new()
                    .child(StreamingSuspense::new(
                        "first",
                        nativeview_view::LazyChildren::new(move || {
                            if let Some(susp) = try_use_context::<SuspenseContext>() {
                                let guard = susp.suspend();
                                let gate = Arc::clone(&g1);
                                spawn(async move {
                                    gate.notified().await;
                                    let _ = s1.set_str("DONE_FIRST");
                                    drop(guard);
                                });
                            }
                            Text(s1)
                        }),
                        || Text("Loading 1..."),
                    ))
                    .child(StreamingSuspense::new(
                        "second",
                        nativeview_view::LazyChildren::new(move || {
                            if let Some(susp) = try_use_context::<SuspenseContext>() {
                                let guard = susp.suspend();
                                let gate = Arc::clone(&g2);
                                spawn(async move {
                                    gate.notified().await;
                                    let _ = s2.set_str("DONE_SECOND");
                                    drop(guard);
                                });
                            }
                            Text(s2)
                        }),
                        || Text("Loading 2..."),
                    ))
            })
        },
    )
    .await
    .expect("streaming response");

    let mut body = resp.into_body();
    let _shell = tokio::time::timeout(Duration::from_secs(2), read_next_chunk(&mut body))
        .await
        .expect("shell timeout")
        .expect("shell chunk");

    // Release ONLY slot 1 -> its chunk MUST carry the updated snapshot BEFORE `<div slot>` + ack!
    slot1_gate.notify_waiters();
    let chunk1 = tokio::time::timeout(Duration::from_secs(2), read_next_chunk(&mut body))
        .await
        .expect("slot1 timeout")
        .expect("slot1 chunk");

    let snap_pos = chunk1
        .find("application/x-nv-state")
        .expect("per-slot state snapshot must precede resolved slot");
    let slot_pos = chunk1
        .find("slot=\"nv-slot-first\"")
        .expect("slot div present");
    let ack_pos = chunk1
        .find("data-nv-slot-ack=\"first\"")
        .expect("slot ack present");
    assert!(
        snap_pos < slot_pos && slot_pos < ack_pos,
        "state snapshot must precede <div slot> and data-nv-slot-ack: {chunk1}"
    );

    let mid_snap = extract_state_snapshot(&chunk1)
        .expect("decode mid-stream snapshot")
        .expect("mid-stream snapshot present");
    let mut mid_hydrated = ReactiveSurface::with_state_snapshot(SurfaceId::ROOT, &mid_snap, || {
        let s1 = Signal::<FlatStr>::persisted("per_slot.s1", "FALLBACK1".to_owned());
        let s2 = Signal::<FlatStr>::persisted("per_slot.s2", "FALLBACK2".to_owned());
        Node::new().child(Text(s1)).child(Text(s2))
    })
    .expect("hydrate mid-stream");
    let _ = mid_hydrated.reconcile(nativeview_abi::FrameId(1));
    let mid_html = web_backend().render_html(mid_hydrated.store());
    assert!(mid_html.contains("DONE_FIRST"), "{mid_html}");
    assert!(mid_html.contains("INIT2"), "{mid_html}");

    slot2_gate.notify_waiters();
    let rest = collect_all_html(body).await;
    assert!(rest.contains("DONE_SECOND"), "{rest}");
}

#[tokio::test]
async fn reactive_ssr_emits_empty_snapshot_when_state_disposes_before_stream_end() {
    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool init");
    let gate = Arc::new(Notify::new());
    let gate_wait = Arc::clone(&gate);

    let resp = render_reactive_stream(
        &pool,
        SsrPageOptions::new("Empty After Dispose", web_backend),
        StreamPlan::default().with_total_deadline(Duration::from_secs(5)),
        move || {
            ReactiveSurface::new(SurfaceId::ROOT, move || {
                // Keep `show_temp` in `LocalSignal` (NOT in StateSlab) so disposing the `Show`
                // child leaves `StateSlab` completely empty (`len == SNAPSHOT_HEADER_BYTES`).
                let show_temp = LocalSignal::new(true);
                Node::new()
                    .child(Show::new(
                        move || show_temp.get(),
                        || {
                            let temp = Signal::new(777i32);
                            Text(move || format!("TEMP:{}", temp.get()))
                        },
                    ))
                    .child(StreamingSuspense::new(
                        "cleanup",
                        nativeview_view::LazyChildren::new(move || {
                            if let Some(susp) = try_use_context::<SuspenseContext>() {
                                let guard = susp.suspend();
                                let g = Arc::clone(&gate_wait);
                                spawn(async move {
                                    g.notified().await;
                                    show_temp.set(false);
                                    drop(guard);
                                });
                            }
                            Text("Disposed")
                        }),
                        || Text("Pending..."),
                    ))
            })
        },
    )
    .await
    .expect("streaming response");

    let mut body = resp.into_body();
    let shell = tokio::time::timeout(Duration::from_secs(2), read_next_chunk(&mut body))
        .await
        .expect("shell timeout")
        .expect("shell chunk");
    let initial_snap = extract_state_snapshot(&shell)
        .expect("decode initial snap")
        .expect("initial shell must embed populated temp signal");
    assert!(initial_snap.len() > SNAPSHOT_HEADER_BYTES);

    gate.notify_waiters();
    let rest = collect_all_html(body).await;
    let full = format!("{shell}{rest}");
    let final_snap = extract_state_snapshot(&full)
        .expect("decode final snap")
        .expect("final snapshot present");
    assert_eq!(
        final_snap.len(),
        SNAPSHOT_HEADER_BYTES,
        "empty-after-dispose StateSlab MUST emit an updated empty snapshot overriding initial state"
    );
}

#[tokio::test]
async fn reactive_ssr_preserves_final_snapshot_under_deadline_backpressure() {
    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool init");

    let resp = render_reactive_stream(
        &pool,
        SsrPageOptions::new("Deadline Backpressure", web_backend),
        StreamPlan::default()
            .with_channel_capacity(1)
            .with_total_deadline(Duration::from_millis(50)),
        move || {
            ReactiveSurface::new(SurfaceId::ROOT, move || {
                let status = Signal::<FlatStr>::persisted("bp.status", "INITIAL".to_owned());
                Node::new().child(StreamingSuspense::new(
                    "never",
                    nativeview_view::LazyChildren::new(move || {
                        if let Some(susp) = try_use_context::<SuspenseContext>() {
                            let guard = susp.suspend();
                            spawn(async move {
                                tokio::time::sleep(Duration::from_millis(10)).await;
                                let _ = status.set_str("MUTATED_BEFORE_DEADLINE");
                                // Stay suspended past deadline so final snapshot must flush at end.
                                let _keep = guard;
                                core::future::pending::<()>().await;
                            });
                        }
                        Text(status)
                    }),
                    || Text("Waiting..."),
                ))
            })
        },
    )
    .await
    .expect("streaming response");

    // Hold consumer past `total_deadline` (50ms) so channel (cap=1) is backpressured when deadline
    // fires, then drain within `FINAL_TRAILER_GRACE` (50ms) -> final snapshot + trailer MUST arrive!
    tokio::time::sleep(Duration::from_millis(60)).await;
    let html = collect_all_html(resp.into_body()).await;
    assert!(
        html.contains("<template data-nv-stream-end></template>"),
        "stream trailer must arrive under grace budget: {html}"
    );
    let final_snap = extract_state_snapshot(&html)
        .expect("decode final snapshot")
        .expect("finalized snapshot must not be dropped on deadline backpressure");

    let mut hydrated = ReactiveSurface::with_state_snapshot(SurfaceId::ROOT, &final_snap, || {
        let status = Signal::<FlatStr>::persisted("bp.status", "STALE".to_owned());
        Text(status)
    })
    .expect("hydrate backpressured snapshot");
    let _ = hydrated.reconcile(nativeview_abi::FrameId(1));
    let rendered = web_backend().render_html(hydrated.store());
    assert!(
        rendered.contains("MUTATED_BEFORE_DEADLINE"),
        "final snapshot under deadline backpressure must carry latest state: {rendered}"
    );
}

// ---------------------------------------------------------------------------
// Finding #9: Reject invalid `slot_id`, reject plain suspended `SuspenseBoundary`,
// and handle nested `StreamingSuspense` without fast-path stuck fallback
// ---------------------------------------------------------------------------

#[tokio::test]
async fn reactive_ssr_rejects_empty_and_invalid_streaming_suspense_slot_ids() {
    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool init");

    for bad_id in ["", "   ", "!!!"] {
        let bad = bad_id.to_owned();
        let res = render_reactive_stream(
            &pool,
            SsrPageOptions::new("Bad Slot", web_backend),
            StreamPlan::default(),
            move || {
                ReactiveSurface::new(SurfaceId::ROOT, move || {
                    Node::new().child(StreamingSuspense::new(
                        bad,
                        nativeview_view::LazyChildren::new(|| {
                            if let Some(susp) = try_use_context::<SuspenseContext>() {
                                let guard = susp.suspend();
                                spawn(async move {
                                    let _keep = guard;
                                    core::future::pending::<()>().await;
                                });
                            }
                            Text("Content")
                        }),
                        || Text("Stuck Fallback"),
                    ))
                })
            },
        )
        .await;

        assert!(
            matches!(res, Err(SsrError::Streaming(StreamingError::InvalidSlotId(_)))),
            "slot_id={bad_id:?} must fail with InvalidSlotId, got: {res:?}"
        );
    }
}

#[tokio::test]
async fn reactive_ssr_rejects_suspended_plain_suspense_boundary_instead_of_fast_path() {
    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool init");

    let res = render_reactive_stream(
        &pool,
        SsrPageOptions::new("Plain Suspense", web_backend),
        StreamPlan::default(),
        || {
            ReactiveSurface::new(SurfaceId::ROOT, || {
                Node::new().child(SuspenseBoundary::new(
                    nativeview_view::LazyChildren::new(|| {
                        if let Some(susp) = try_use_context::<SuspenseContext>() {
                            let guard = susp.suspend();
                            spawn(async move {
                                let _keep = guard;
                                core::future::pending::<()>().await;
                            });
                        }
                        Text("Resolved Content")
                    }),
                    || Text("Stuck Plain Fallback"),
                ))
            })
        },
    )
    .await;

    assert!(
        matches!(
            res,
            Err(SsrError::Streaming(StreamingError::InvalidSlotPlacement(_)))
        ),
        "suspended plain SuspenseBoundary must NOT take Adaptive Fast Path: {res:?}"
    );
}

#[tokio::test]
async fn reactive_ssr_nested_streaming_suspense_bubbles_to_outer_slot_and_streams_resolved() {
    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool init");
    let inner_gate = Arc::new(Notify::new());
    let gate_wait = Arc::clone(&inner_gate);

    let resp = render_reactive_stream(
        &pool,
        SsrPageOptions::new("Nested StreamingSuspense", web_backend),
        StreamPlan::default().with_total_deadline(Duration::from_secs(5)),
        move || {
            ReactiveSurface::new(SurfaceId::ROOT, move || {
                let inner_val = Signal::<FlatStr>::persisted("nested.inner", String::new());
                Node::new().child(StreamingSuspense::new(
                    "outer",
                    Node::new()
                        .child(Text("Outer Wrapper"))
                        .child(StreamingSuspense::new(
                            "inner",
                            nativeview_view::LazyChildren::new(move || {
                                if let Some(susp) = try_use_context::<SuspenseContext>() {
                                    let guard = susp.suspend();
                                    let g = Arc::clone(&gate_wait);
                                    spawn(async move {
                                        g.notified().await;
                                        let _ = inner_val.set_str("INNER_RESOLVED");
                                        drop(guard);
                                    });
                                }
                                Text(inner_val)
                            }),
                            || Text("Inner Fallback"),
                        )),
                    || Text("Outer Fallback"),
                ))
            })
        },
    )
    .await
    .expect("nested streaming response");

    assert!(
        matches!(resp.body(), HttpBody::Stream(_)),
        "nested suspended StreamingSuspense must stream via outer slot, not fast path"
    );

    let mut body = resp.into_body();
    let shell = tokio::time::timeout(Duration::from_secs(2), read_next_chunk(&mut body))
        .await
        .expect("shell timeout")
        .expect("shell chunk");
    assert!(shell.contains("nv-slot-outer"), "{shell}");
    assert!(shell.contains("Outer Fallback"), "{shell}");
    assert!(
        !shell.contains("nv-slot-inner"),
        "nested StreamingSuspense must not emit unprojectable nested DSD slot: {shell}"
    );

    inner_gate.notify_waiters();
    let rest = collect_all_html(body).await;
    assert!(rest.contains("slot=\"nv-slot-outer\""), "{rest}");
    assert!(rest.contains("Outer Wrapper"), "{rest}");
    assert!(rest.contains("INNER_RESOLVED"), "{rest}");
}

#[test]
fn for_retain_ssr_and_hydration_match_unretained_visible_rows() {
    use std::cell::RefCell;
    use std::rc::Rc;

    // 1. Initial SSR of a retained list [0, 2] must be byte-for-byte identical to an unretained list.
    let mut retained_init = ReactiveSurface::new(SurfaceId::ROOT, || {
        let items = LocalSignal::new(vec![0u32, 2]);
        Node::new().child(
            For::from_signal(items, |id| *id, |id| {
                Node::new().child(Text(move || format!("Row {}", id.get())))
            })
            .retain(RetainPolicy::new(8)),
        )
    });
    retained_init.reconcile(FrameId(1));

    let backend = web_backend();
    let retained_init_ssr = backend.render_ssr(retained_init.store());

    let mut plain = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new().child(For::new(
            vec![0u32, 2],
            |id| *id,
            |id| Node::new().child(Text(move || format!("Row {}", id.get()))),
        ))
    });
    plain.reconcile(FrameId(1));
    let plain_ssr = backend.render_ssr(plain.store());

    assert_eq!(
        retained_init_ssr.html, plain_ssr.html,
        "initial SSR HTML of retained list must be byte-for-byte identical to unretained list"
    );

    // 2. Retained list starts with [0, 1, 2, 3], then filters to [0, 2] so rows 1 & 3 are hidden.
    let sig_slot = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let sc = Rc::clone(&sig_slot);
    let mut retained = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(vec![0u32, 1, 2, 3]);
        *sc.borrow_mut() = Some(items);
        Node::new().child(
            For::from_signal(items, |id| *id, |id| {
                Node::new().child(Text(move || format!("Row {}", id.get())))
            })
            .retain(RetainPolicy::new(8)),
        )
    });
    retained.reconcile(FrameId(1));
    let items = sig_slot.borrow().expect("items signal");
    retained.run_in_runtime(|| items.set(vec![0, 2]));
    retained.reconcile(FrameId(2));

    let retained_ssr = backend.render_ssr(retained.store());
    assert!(retained_ssr.html.contains("Row 0"));
    assert!(retained_ssr.html.contains("Row 2"));
    assert!(
        !retained_ssr.html.contains("Row 1") && !retained_ssr.html.contains("Row 3"),
        "hidden retained rows must not appear in SSR HTML: {}",
        retained_ssr.html
    );

    // 3. Hydrate a fresh client retained list from the SSR output and confirm 0 mismatches.
    let mut client = ReactiveSurface::new(SurfaceId::ROOT, || {
        let items = LocalSignal::new(vec![0u32, 2]);
        Node::new().child(
            For::from_signal(items, |id| *id, |id| {
                Node::new().child(Text(move || format!("Row {}", id.get())))
            })
            .retain(RetainPolicy::new(8)),
        )
    });
    let mut hydrate_backend = WebBackend::hydrate_from_ssr(&retained_init_ssr);
    client
        .commit_to(FrameId(1), &mut hydrate_backend)
        .expect("hydrate commit");
    let report = hydrate_backend.hydration_report();
    assert!(
        report.mismatches.is_empty(),
        "retained list hydration must produce 0 mismatches: {report:?}"
    );
}
