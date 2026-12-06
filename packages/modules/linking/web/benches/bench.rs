//! Criterion micro-benchmark for `nativeview-linking-web`: the per-link `nv.link` SSR attribute
//! emission of [`LinkWebSystem`] (sanitized `href`, `target`, `rel`).

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::WebTableSystem;
    use nativeview_linking::{Link, LinkRel, LinkTarget};
    use nativeview_linking_web::LinkWebSystem;
    use nativeview_store::{NodeId, NodeStore};

    fn bench_linking_web(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let node = {
            let mut tx = store.tx();
            let node = tx.create();
            tx.set_children(NodeId::ROOT, &[node]);
            tx.edit::<Link>(node)
                .href("https://nv.dev/docs")
                .target(LinkTarget::Blank)
                .rel(LinkRel::NOFOLLOW);
            node
        };
        let mut out = String::with_capacity(256);
        c.bench_function("linking_web_link_ssr_attrs", |b| {
            b.iter(|| {
                out.clear();
                LinkWebSystem.write_ssr_attrs(black_box(&store), black_box(node), None, &mut out);
                black_box(out.len())
            });
        });
    }

    criterion_group!(benches, bench_linking_web);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
