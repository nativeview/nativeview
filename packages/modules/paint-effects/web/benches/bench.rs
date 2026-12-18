//! Criterion micro-benchmarks for `nativeview-paint-effects-web` SSR stylesheet rendering.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::WebBackend;
    use nativeview_paint_effects::{BackgroundPattern, PatternKind};
    use nativeview_paint_effects_web::register_paint_effects_web;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    const KINDS: [PatternKind; 4] =
        [PatternKind::Dots, PatternKind::Grid, PatternKind::Stripes, PatternKind::Rings];

    fn bench_paint_effects_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(32);
        for i in 0..32usize {
            let n = tx.create();
            tx.edit::<BackgroundPattern>(n)
                .kind(KINDS[i % KINDS.len()])
                .color(Rgba::new(15, 23, 42, 26))
                .spacing(24.0)
                .stroke(1.0)
                .angle_deg(45.0)
                .mask_angle_deg(180.0)
                .mask_end(if i % 2 == 0 { 0.75 } else { 0.0 });
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        let mut web = WebBackend::new();
        register_paint_effects_web(web.table_registry_mut());

        c.bench_function("paint_effects_web_ssr_32", |b| {
            b.iter(|| black_box(web.render_ssr(black_box(&store))));
        });
    }

    criterion_group!(benches, bench_paint_effects_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
