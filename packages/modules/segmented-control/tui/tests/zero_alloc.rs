//! Zero-allocation steady-state paint guard for `nativeview-segmented-control-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_segmented_control::{SegmentOptionItem, SegmentedControl, SegmentedOptions};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_segmented_control_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(36.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let opts = SegmentedOptions::new(vec![
            SegmentOptionItem::new("day", "Day"),
            SegmentOptionItem::new("week", "Week"),
            SegmentOptionItem::new("month", "Month"),
        ]);
        let id = tx.create();
        tx.edit::<SegmentedControl>(id).selected_index(1);
        tx.set_resource(id, SegmentedControl::OPTIONS, Some(&opts));
        tx.set_children(NodeId::ROOT, &[id]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(36, 6);
    nativeview_segmented_control_tui::register_on(&mut backend);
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
        "steady-state SegmentedControlTuiSystem paint must not allocate"
    );
}
