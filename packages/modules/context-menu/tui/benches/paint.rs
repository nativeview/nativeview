//! Criterion micro-benchmark for `nativeview-context-menu-tui` menu open and navigation.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
    use nativeview_context_menu::{
        ContextMenuItem, ContextMenuSpec, ContextMenuValue, MenuAction, MenuSubmenu,
    };
    use nativeview_context_menu_tui::ContextMenuTuiState;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_tui_context_menu(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        let spec = ContextMenuSpec::new(vec![
            MenuAction::new(1, "Pin").into(),
            MenuSubmenu::new(2, "Share", vec![MenuAction::new(3, "Copy Link").into()]).into(),
            ContextMenuItem::Separator,
            MenuAction::new(4, "Delete").destructive().into(),
        ])
        .title("Actions");
        ContextMenuValue {
            spec: Some(spec),
            deferred_resolution: None,
            disabled: false,
            label: "Menu".to_owned(),
            dismiss_revision: 0,
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("context_menu_tui_open_and_nav", |b| {
            b.iter(|| {
                let mut ev = EventBatchBuf::new();
                let mut st = ContextMenuTuiState::open(
                    black_box(&store),
                    black_box(n),
                    SurfaceId::ROOT,
                    TimestampUs(1),
                    &mut ev,
                )
                .expect("open");
                let _ = st.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(2), &mut ev);
                black_box(st.active_row)
            });
        });
    }

    criterion_group!(benches, bench_tui_context_menu);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
