//! Criterion micro-benchmark for `nativeview-color-picker-web` SSR rendering.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_web::WebBackend;
    use nativeview_color_picker::ColorPickerValue;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_color_picker_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(16);
        for i in 0..16u8 {
            let n = tx.create();
            ColorPickerValue {
                value: Rgba::rgb(i * 15, 99, 235),
                supports_alpha: false,
                disabled: false,
                label: "Color".to_owned(),
                tint: None,
            }
            .write(&mut tx, n);
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut ChangeSet::default());

        let mut web = WebBackend::new();
        nativeview_color_picker_web::register(web.table_registry_mut());

        c.bench_function("color_picker_web_ssr_16", |b| {
            b.iter(|| black_box(web.render_ssr(black_box(&store))));
        });
    }

    criterion_group!(benches, bench_color_picker_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
