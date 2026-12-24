//! Criterion micro-benchmark for `nativeview-context-menu-skia` popup layout & hit-testing.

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
    use nativeview_context_menu_skia::ContextMenuPopupState;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_skia_context_menu(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        let spec = ContextMenuSpec::new(vec![
            MenuAction::new(1, "Open").into(),
            MenuSubmenu::new(2, "Share", vec![MenuAction::new(3, "Copy").into()]).into(),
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

        let mut ev = EventBatchBuf::new();
        let popup = ContextMenuPopupState::open(
            &store,
            n,
            40.0,
            40.0,
            1280.0,
            720.0,
            SurfaceId::ROOT,
            TimestampUs(1),
            &mut ev,
        )
        .expect("popup");

        c.bench_function("context_menu_skia_hit_test", |b| {
            b.iter(|| black_box(popup.hit_test(black_box(80.0), black_box(90.0))));
        });
    }

    criterion_group!(benches, bench_skia_context_menu);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
