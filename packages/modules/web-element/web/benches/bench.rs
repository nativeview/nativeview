//! Criterion micro-benchmarks for `nativeview-web-element-web`: `WebElementWebSystem` SSR emission.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, BenchmarkId, Criterion};
    use nativeview_backend_web::{StyleSheetCache, WebBackend};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_web_element::{WebElement, WebElementAttrs};
    use nativeview_web_element_web::WebElementWebSystem;

    fn bench_web_element_web_ssr(c: &mut Criterion) {
        let attrs = WebElementAttrs::from_pairs(vec![
            ("data-role".into(), "card".into()),
            ("data-variant".into(), "subtle".into()),
            ("slot".into(), "body".into()),
        ]);
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(32);
        for _ in 0..32 {
            let n = tx.create();
            tx.edit::<WebElement>(n)
                .tag("nv-card")
                .attrs(Some(&attrs));
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.table_registry_mut().register(WebElementWebSystem);

        c.bench_function("web_element_web_ssr_render_32_elements", |b| {
            b.iter(|| {
                let html = web.render_html(black_box(&store));
                black_box(html.len())
            });
        });
    }

    /// Include the actual table dispatch, normalization and duplicate checks. Construct
    /// strings and warm the sheet outside the measured loop.
    fn bench_class_tokens(c: &mut Criterion) {
        let mut group = c.benchmark_group("web_element_class_tokens");
        for count in [3, 32, 256, 1024, 4096] {
            let tokens = (0..count).map(|i| format!("item-{i}")).collect::<Vec<_>>().join(" ");
            let mut store = NodeStore::new();
            let mut tx = store.tx();
            let node = tx.create();
            tx.edit::<WebElement>(node).classes(&tokens);
            tx.commit_into(&mut ChangeSet::default());
            let mut web = WebBackend::new();
            web.register_table_system(WebElementWebSystem);
            let systems = web.renderer().registry();
            let mut sheet = StyleSheetCache::new();
            let _ = sheet.resolve_node(&store, node, systems);
            group.bench_function(BenchmarkId::from_parameter(count), |b| {
                b.iter(|| sheet.resolve_node(black_box(&store), node, systems));
            });
        }
        group.finish();
    }

    criterion_group!(benches, bench_web_element_web_ssr, bench_class_tokens);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
