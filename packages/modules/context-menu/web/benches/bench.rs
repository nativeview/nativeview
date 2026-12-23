//! Criterion micro-benchmark for `nativeview-context-menu-web` menu HTML rendering & nav.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_context_menu::{
        ContextMenu, ContextMenuItem, ContextMenuSpec, ContextMenuValue, MenuAction, MenuItemState,
        MenuSubmenu, read_context_menu_spec,
    };
    use nativeview_context_menu_web::{CachedMenuSpec, MenuNavState, render_menu_html};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_web_context_menu(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        let spec = ContextMenuSpec::new(vec![
            MenuAction::new(1, "Pin").state(MenuItemState::On).into(),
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

        let row = store.try_row::<ContextMenu>(n).expect("row");
        let cached = CachedMenuSpec::from_views(
            read_context_menu_spec(&store, row.spec()).expect("spec"),
            None,
        );
        let nav = MenuNavState::open(&cached, 100.0, 100.0, 220.0, 160.0, 1280.0, 720.0);

        c.bench_function("context_menu_web_render_html", |b| {
            let mut buf = String::with_capacity(1024);
            b.iter(|| {
                buf.clear();
                render_menu_html(black_box(&cached), black_box(&nav), &mut buf);
                black_box(buf.len())
            });
        });
    }

    criterion_group!(benches, bench_web_context_menu);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
