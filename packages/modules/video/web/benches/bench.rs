//! Criterion micro-benchmarks for `nativeview-video-web`: `VideoWebSystem` SSR emission.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::WebBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_video::{VideoPlayer, VideoResizeMode};
    use nativeview_video_web::VideoWebSystem;

    fn bench_video_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(16);
        for _ in 0..16 {
            let n = tx.create();
            tx.edit::<VideoPlayer>(n)
                .session_id(nativeview_video::VideoSessionId(0))
                .fit(VideoResizeMode::Contain)
                .controls(true)
                .poster_uri("https://cdn.nv.dev/poster.jpg")
                .initial_src("https://cdn.nv.dev/demo.mp4");
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.table_registry_mut().register(VideoWebSystem::default());

        c.bench_function("video_web_ssr_render_16_players", |b| {
            b.iter(|| {
                let html = web.render_html(black_box(&store));
                black_box(html.len())
            });
        });
    }

    criterion_group!(benches, bench_video_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
