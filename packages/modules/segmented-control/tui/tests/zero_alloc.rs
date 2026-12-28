//! Zero-allocation steady-state paint guard for `nativeview-segmented-control-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size,
};
use nativeview_segmented_control::{
    SegmentIndex, SegmentOptionItem, SegmentedControl, SegmentedOptions,
};
use nativeview_segmented_control_tui::SegmentedControlTuiMeasureHook;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_segmented_control_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let id;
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
        id = tx.create();
        tx.edit::<SegmentedControl>(id).selected_index(SegmentIndex(1));
        tx.set_resource(id, SegmentedControl::OPTIONS, Some(&opts));
        tx.set_children(NodeId::ROOT, &[id]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(36, 6);
    nativeview_segmented_control_tui::register_on(&mut backend);
    let measure_hook = SegmentedControlTuiMeasureHook::new(backend.metrics());
    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(8192);
    backend.flush(None, &mut ansi);

    // Warm selection mutation so scratch buffers are at steady capacity.
    {
        let mut tx = store.tx();
        tx.edit::<SegmentedControl>(id).selected_index(SegmentIndex(0));
        tx.commit_into(&mut changes);
    }
    backend.paint_with_store(&store);
    backend.flush(None, &mut ansi);

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for step in 0..64usize {
            let sel = (step % 3) as i32;
            {
                let mut tx = store.tx();
                tx.edit::<SegmentedControl>(id).selected_index(SegmentIndex(sel));
                tx.commit_into(&mut changes);
            }
            let ctx = LeafMeasureContext {
                store: &store,
                node: id,
                known_dimensions: Size {
                    width: None,
                    height: None,
                },
                available_space: Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::MaxContent,
                },
                text_measurer: &measurer,
                resolved_text: &resolved,
                aspect_ratio: None,
            };
            black_box(measure_hook.measure(&ctx));
            backend.paint_with_store(&store);
            ansi.clear();
            total_dirty += black_box(backend.flush(None, &mut ansi));
        }
    });
    assert!(total_dirty > 0, "zero_alloc guard must flush non-zero dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state SegmentedControlTuiSystem paint+measure+flush must not allocate"
    );
}
