//! Criterion micro-benchmarks for `nativeview-accessibility-web` SSR attribute emission and dirty-word
//! live-DOM `commit` dispatch.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_accessibility::{AriaSortDirection, AriaTableIndex, TableSemantics};
    use nativeview_accessibility_web::{install_accessibility_web, TableSemanticsWebSystem};
    use nativeview_backend_web::{WebBackend, WebTableSystem};
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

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
                        .row_index(AriaTableIndex(i))
                        .col_index(AriaTableIndex((i % 6) + 1))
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

        let mut web = WebBackend::new();
        install_accessibility_web(&mut web);
        web.commit(&store, &changes).expect("initial commit");

        let target = nodes[0];
        // Prime steady-state String capacity on `aria-sort` ("descending" len 10 >= "ascending" len 9).
        {
            let mut tx = store.tx();
            tx.edit::<TableSemantics>(target)
                .sort(Some(AriaSortDirection::Descending));
            tx.commit_into(&mut changes);
        }
        web.commit(&store, &changes).expect("prime sort commit");

        let mut asc = false;
        c.bench_function("table_semantics_web_commit_dirty_sort", |b| {
            b.iter(|| {
                asc = !asc;
                let dir = if asc {
                    AriaSortDirection::Ascending
                } else {
                    AriaSortDirection::Descending
                };
                {
                    let mut tx = store.tx();
                    tx.edit::<TableSemantics>(target).sort(Some(dir));
                    tx.commit_into(&mut changes);
                }
                let applied = web.commit(&store, &changes).expect("dirty sort commit");
                black_box(applied)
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
