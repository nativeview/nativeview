//! Zero-allocation steady-state paint & measure guard for `nativeview-select-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_select::{SelectOptionItem, SelectOptions, SelectValue};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaTriState, FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_select_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(10.0 * 16.0));

        let closed = tx.create();
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("us", "United States"),
                SelectOptionItem::new("de", "Germany"),
                SelectOptionItem::new("jp", "Japan"),
            ])),
            selected_index: 1,
            placeholder: "Country".into(),
            disabled: false,
            label: "Country".into(),
            tint: None,
        }
        .write(&mut tx, closed);

        let open = tx.create();
        tx.edit::<Accessibility>(open)
            .expanded(Some(AriaTriState::True));
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("a", "Alpha"),
                SelectOptionItem::new("b", "Beta"),
                SelectOptionItem::new("c", "Gamma"),
                SelectOptionItem::new("d", "Delta"),
            ])),
            selected_index: 2,
            placeholder: "Letter".into(),
            disabled: false,
            label: "Letter".into(),
            tint: None,
        }
        .write(&mut tx, open);

        tx.set_children(NodeId::ROOT, &[closed, open]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(40, 10);
    nativeview_select_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(8192);
    backend.flush(None, &mut ansi);

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..64 {
            backend.paint_with_store(&store);
            ansi.clear();
            black_box(backend.flush(None, &mut ansi));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state SelectTuiSystem paint must not allocate"
    );
}
