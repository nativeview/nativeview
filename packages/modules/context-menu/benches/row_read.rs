//! Criterion micro-benchmarks for `nativeview-context-menu`: O(1) sparse row reads and
//! zero-copy `ContextMenuSpecView` traversal.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_context_menu::{
        ContextMenu, ContextMenuElementRef, ContextMenuItem, ContextMenuSpec, ContextMenuValue,
        MenuAction, MenuSubmenu, read_context_menu_spec,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_context_menu_hot_paths(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let spec = ContextMenuSpec::new(vec![
            MenuAction::new(1, "Open").icon("arrow.up.right").into(),
            MenuSubmenu::new(
                2,
                "Share",
                vec![
                    MenuAction::new(3, "Copy Link").into(),
                    MenuAction::new(4, "Mail").into(),
                ],
            )
            .into(),
            ContextMenuItem::Separator,
            MenuAction::new(5, "Delete").destructive().into(),
        ])
        .title("File");

        let mut nodes = Vec::with_capacity(64);
        for _ in 0..64 {
            let n = tx.create();
            ContextMenuValue {
                spec: Some(spec.clone()),
                deferred_resolution: None,
                disabled: false,
                label: "File menu".to_owned(),
                dismiss_revision: 0,
            }
            .write(&mut tx, n);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("context_menu_read_64_rows", |b| {
            b.iter(|| {
                let mut sum = 0usize;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<ContextMenu>(black_box(n))
                        && let Some(view) = read_context_menu_spec(&store, row.spec())
                    {
                        for elem in view.items().iter() {
                            if let ContextMenuElementRef::Action { title, .. } = elem {
                                sum += title.len();
                            }
                        }
                    }
                }
                black_box(sum)
            });
        });
    }

    criterion_group!(benches, bench_context_menu_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
