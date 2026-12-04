//! Criterion micro-benchmark for `nve-accessibility-web` SSR attribute emission.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nve_accessibility::{AriaSortDirection, TableSemantics};
    use nve_accessibility_web::TableSemanticsWebSystem;
    use nve_backend_web::WebTableSystem;
    use nve_store::{ChangeSet, NodeId, NodeStore};

    fn bench_table_semantics_web(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let nodes: Vec<NodeId> = {
            let mut tx = store.tx();
            let ids: Vec<NodeId> = (1..=64u32)
                .map(|i| {
                    let id = tx.create();
                    tx.edit::<TableSemantics>(id)
                        .row_count(64)
                        .col_count(6)
                        .row_index(i)
                        .col_index((i % 6) + 1)
                        .row_span(if i % 8 == 0 { 2 } else { 1 })
                        .col_span(if i % 10 == 0 { 2 } else { 1 })
                        .sort(if i == 1 {
                            Some(AriaSortDirection::Ascending)
                        } else {
                            None
                        });
                    id
                })
                .collect();
            tx.set_children(NodeId::ROOT, &ids);
            tx.commit_into(&mut changes);
            ids
        };

        let sys = TableSemanticsWebSystem::new();
        let mut buf = String::with_capacity(512);
        c.bench_function("table_semantics_web_ssr_64_nodes", |b| {
            b.iter(|| {
                let mut total = 0usize;
                for &id in black_box(&nodes) {
                    buf.clear();
                    sys.write_ssr_attrs(&store, id, None, &mut buf);
                    total += buf.len();
                }
                black_box(total)
            });
        });
    }

    criterion_group!(benches, bench_table_semantics_web);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
