//! Criterion micro-benchmarks for `nativeview-gauge-web`: `GaugeWebSystem` SSR emission across mixed
//! linear and circular gauges.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::WebBackend;
    use nativeview_gauge::{Gauge, GaugeStyle};
    use nativeview_gauge_web::GaugeWebSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_gauge_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(32);
        for i in 0..32u8 {
            let n = tx.create();
            tx.edit::<Gauge>(n)
                .value(f32::from(i) * 3.0)
                .min(0.0)
                .max(100.0)
                .style(if i % 2 == 0 {
                    GaugeStyle::Circular
                } else {
                    GaugeStyle::Linear
                })
                .label("Metric")
                .value_text("50%")
                .tint(Some(Rgba::rgb(0, 122, 255)));
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(GaugeWebSystem);

        c.bench_function("gauge_web_ssr_32_gauges", |b| {
            b.iter(|| {
                let html = web.render_html(black_box(&store));
                black_box(html.len())
            });
        });
    }

    criterion_group!(benches, bench_gauge_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
