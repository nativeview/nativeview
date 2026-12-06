//! Criterion micro/macro benchmarks for `nativeview-ssr` on `nativeview-view` trees:
//! 1. Fast-path Light-DOM SSR (`HttpBody::Full`, zero suspended slots).
//! 2. Out-of-order DSD streaming SSR (`HttpBody::Stream`, 2 `StreamingSuspense` slots resolved by
//!    `!Send` tasks on the `LocalSet` worker, per-slot deltas + CSS dedup).

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use http_body_util::BodyExt as _;
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_http_hyper::HttpBody;
use nativeview_reactive::{SuspenseContext, spawn, try_use_context};
use nativeview_ssr::{
    SsrLocalPool, SsrLocalPoolConfig, SsrPageOptions, StreamPlan, StreamingSuspense,
};
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, IntoAnyView as _, LazyChildren, Node, ReactiveSurface, Text};

fn panel(label: &'static str) -> Node {
    Node::new()
        .style(TypedStyle::new().bg(ColorRgba::rgb(24, 34, 52)).radius(8.0))
        .child(Text(label))
}

/// A slot whose content resolves after one scheduler yield on the worker (`streaming = true`) or
/// synchronously (`streaming = false`, adaptive fast path).
fn slot(id: &'static str, label: &'static str, streaming: bool) -> AnyView {
    if !streaming {
        return panel(label).into_any_view();
    }
    StreamingSuspense::new(
        id,
        LazyChildren::new(move || {
            if let Some(susp) = try_use_context::<SuspenseContext>() {
                let guard = susp.suspend();
                spawn(async move {
                    tokio::task::yield_now().await;
                    drop(guard);
                });
            }
            panel(label)
        }),
        || Text("Loading..."),
    )
    .into_any_view()
}

fn bench_surface(streaming: bool) -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .child(Text("Bench Header"))
            .child(slot("stats", "Stats", streaming))
            .child(slot("comments", "Comments", streaming))
    })
}

fn bench_nv_ssr(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");

    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(2))
        .expect("pool init");
    let page = SsrPageOptions::new("Bench SSR", || {
        let mut backend = WebBackend::new();
        nativeview_web_html_web::register_web_html_systems(backend.table_registry_mut());
        backend
    })
    .with_style_nonce("benchNonce1234567890==")
    .with_modulepreload_src("/app.js")
    .with_async_boot_src("/app.js");

    for (name, streaming) in [
        ("nv_ssr_fast_path_light_dom", false),
        ("nv_ssr_streaming_shell_and_2_slot_deltas", true),
    ] {
        c.bench_function(name, |b| {
            b.iter(|| {
                let bytes = rt.block_on(async {
                    let resp = pool
                        .render_reactive_streaming(
                            black_box(page.clone()),
                            StreamPlan::default(),
                            move || bench_surface(streaming),
                        )
                        .await
                        .expect("render streaming");
                    debug_assert_eq!(matches!(resp.body(), HttpBody::Stream(_)), streaming);
                    resp.into_body().collect().await.unwrap().to_bytes()
                });
                black_box(bytes.len())
            });
        });
    }
}

criterion_group!(benches, bench_nv_ssr);
criterion_main!(benches);
