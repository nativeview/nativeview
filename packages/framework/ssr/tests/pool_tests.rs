//! `SsrLocalPool` scheduling guarantees independent of the rendered tree: CSPRNG CSP nonces,
//! non-panicking bounded backpressure (`SsrError::PoolOverloaded`), contained render-task panics
//! (`SsrError::Render`, worker survives), and non-blocking `Drop` that lets in-flight streams drain.

mod support;

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use core::time::Duration;
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use nativeview_abi::SurfaceId;
use nativeview_reactive::{SuspenseContext, spawn, try_use_context};
use nativeview_ssr::{
    SsrError, SsrLocalPool, SsrLocalPoolConfig, SsrPageOptions, StreamPlan, StreamingSuspense,
    generate_csp_nonce,
};
use nativeview_view::{LazyChildren, Node, ReactiveSurface, Text};
use tokio::sync::oneshot;

use support::{collect_all_html, web_backend};

fn tiny_surface(id: SurfaceId) -> ReactiveSurface {
    ReactiveSurface::new(id, || Node::new().child(Text("ok")))
}

fn single_worker_pool(queue_capacity: usize) -> SsrLocalPool {
    SsrLocalPool::with_config(
        SsrLocalPoolConfig::default()
            .with_worker_count(1)
            .with_queue_capacity_per_worker(queue_capacity),
    )
    .expect("pool init")
}

#[test]
fn csp_nonce_is_24_char_base64_of_16_random_bytes_and_unique() {
    let n1 = generate_csp_nonce().unwrap();
    let n2 = generate_csp_nonce().unwrap();
    assert_eq!(n1.len(), 24);
    assert_eq!(BASE64_STANDARD.decode(&n1).unwrap().len(), 16);
    assert_ne!(n1, n2);
}

#[tokio::test]
async fn saturated_worker_returns_pool_overloaded_without_panicking() {
    let pool = single_worker_pool(2);
    assert_eq!(pool.worker_count(), 1);
    assert_eq!(pool.queue_capacity_per_worker(), 2);

    let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel::<()>(1);
    let (unblock_tx, unblock_rx) = std::sync::mpsc::sync_channel::<()>(1);

    let p1 = pool.clone();
    let holder = tokio::spawn(async move {
        p1.render_reactive_streaming(
            SsrPageOptions::new("block", web_backend),
            StreamPlan::default(),
            move || {
                let _ = entered_tx.send(());
                let _ = unblock_rx.recv();
                tiny_surface(SurfaceId::ROOT)
            },
        )
        .await
    });

    // Worker 0 is now blocked inside `holder`'s build_surface.
    tokio::task::spawn_blocking(move || entered_rx.recv().unwrap())
        .await
        .unwrap();

    // `render_reactive_streaming` dispatches synchronously before awaiting headers, so one poll
    // deterministically occupies the remaining render slot.
    let mut queued = Box::pin(pool.render_reactive_streaming(
        SsrPageOptions::new("q", web_backend),
        StreamPlan::default(),
        || tiny_surface(SurfaceId::new(2, 0)),
    ));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        matches!(Pin::as_mut(&mut queued).poll(&mut cx), Poll::Pending),
        "queued job must enter the bounded worker channel and wait for the blocked holder"
    );

    let overload = pool
        .render_reactive_streaming(
            SsrPageOptions::new("over", web_backend),
            StreamPlan::default(),
            || tiny_surface(SurfaceId::new(3, 0)),
        )
        .await
        .expect_err("bounded worker queue must reject the third render");
    assert_eq!(overload, SsrError::PoolOverloaded);

    let _ = unblock_tx.send(());
    let held = holder.await.unwrap().expect("holder render");
    assert!(collect_all_html(held.into_body()).await.contains("ok"));
    let queued = queued.await.expect("queued render");
    assert!(collect_all_html(queued.into_body()).await.contains("ok"));

    // Capacity is released once renders finish: the pool accepts work again.
    let again = pool
        .render_reactive_streaming(
            SsrPageOptions::new("again", web_backend),
            StreamPlan::default(),
            || tiny_surface(SurfaceId::new(4, 0)),
        )
        .await
        .expect("released render slots accept new renders");
    assert!(collect_all_html(again.into_body()).await.contains("ok"));
}

#[tokio::test]
async fn panicking_render_task_is_a_render_error_and_worker_survives() {
    let pool = single_worker_pool(2);
    let res = pool
        .render_reactive_streaming(
            SsrPageOptions::new("Panic", web_backend),
            StreamPlan::default(),
            || panic!("build_surface exploded"),
        )
        .await;
    match res {
        Err(SsrError::Render(msg)) => assert!(msg.contains("panicked"), "{msg}"),
        other => panic!("expected SsrError::Render, got {:?}", other.map(|_| ())),
    }

    let resp = pool
        .render_reactive_streaming(
            SsrPageOptions::new("After", web_backend),
            StreamPlan::default(),
            || tiny_surface(SurfaceId::ROOT),
        )
        .await
        .expect("render after a contained panic");
    let html = collect_all_html(resp.into_body()).await;
    assert!(html.contains("</html>") && html.contains("ok"), "{html}");
}

#[tokio::test]
async fn dropping_pool_in_async_context_never_blocks_and_in_flight_stream_drains() {
    let pool = single_worker_pool(4);
    let (release_tx, release_rx) = oneshot::channel::<()>();

    let resp = pool
        .render_reactive_streaming(
            SsrPageOptions::new("Drop Drain", web_backend),
            StreamPlan::default().with_total_deadline(Duration::from_secs(10)),
            move || {
                ReactiveSurface::new(SurfaceId::ROOT, move || {
                    Node::new().child(StreamingSuspense::new(
                        "slow",
                        LazyChildren::new(move || {
                            if let Some(susp) = try_use_context::<SuspenseContext>() {
                                let guard = susp.suspend();
                                spawn(async move {
                                    let _ = release_rx.await;
                                    drop(guard);
                                });
                            }
                            Text("Finished After Pool Drop")
                        }),
                        || Text("Waiting..."),
                    ))
                })
            },
        )
        .await
        .expect("streaming response");

    let t0 = Instant::now();
    drop(pool);
    assert!(
        t0.elapsed() < Duration::from_millis(50),
        "SsrLocalPool::drop must never block inside async context"
    );

    let _ = release_tx.send(());
    let html = collect_all_html(resp.into_body()).await;
    assert!(
        html.contains("Finished After Pool Drop") && html.contains("data-nv-stream-end"),
        "already-dispatched stream must drain cleanly after pool drop: {html}"
    );
}
