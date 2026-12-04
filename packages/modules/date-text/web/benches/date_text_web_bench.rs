//! Criterion micro-benchmarks for `nativeview-date-text-web`: `DateTextWebSystem` SSR emission across
//! 32 `<time>` nodes.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::WebBackend;
    use nativeview_date_text::{DateText, DateTextMode};
    use nativeview_date_text_web::DateTextWebSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_date_text_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(32);
        for i in 0..32i64 {
            let n = tx.create();
            tx.edit::<DateText>(n)
                .start_epoch_s(1_700_000_000)
                .target_epoch_s(1_700_000_120 + i * 30)
                .mode(if i % 2 == 0 {
                    DateTextMode::BoundedCountdown
                } else {
                    DateTextMode::Relative
                });
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(DateTextWebSystem::with_fixed_now(1_700_000_060));

        c.bench_function("date_text_web_ssr_32_timers", |b| {
            b.iter(|| {
                let html = web.render_html(black_box(&store));
                black_box(html.len())
            });
        });
    }

    criterion_group!(benches, bench_date_text_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
