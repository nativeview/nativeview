//! `CountingAlloc` guard: steady-state `nativeview-segmented-control` reads,
//! `SegmentedOptionsView` lookups/iteration, and `SegmentedControlMeasureHook` make zero heap
//! allocations.

use std::hint::black_box;

use nativeview_layout::{
    AvailableSpace, HeuristicTextMeasurer, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle,
    Size,
};
use nativeview_segmented_control::{
    SegmentIndex, SegmentOptionItem, SegmentedControl, SegmentedControlMeasureHook,
    SegmentedControlValue, SegmentedOptions, read_segmented_options,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn segmented_control_steady_state_reads_and_measure_hook_are_zero_alloc() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        let options = SegmentedOptions::new(vec![
            SegmentOptionItem::new("day", "Day"),
            SegmentOptionItem::new("week", "Week").disabled(true),
            SegmentOptionItem::new("month", "Month"),
        ]);
        SegmentedControlValue {
            sizing_labels: options.sizing_labels(),
            options: Some(options),
            selected_index: SegmentIndex(2),
            disabled: false,
            label: "Period".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());
        n
    };

    let (acc, read_allocs) = count_allocs(|| {
        let mut total = 0usize;
        for _ in 0..64 {
            if let Some(row) = store.try_row::<SegmentedControl>(black_box(node)) {
                total += row.label().len();
                if let Some(view) = read_segmented_options(&store, row.options()) {
                    if let Some(sel) = row.selected_index().as_usize().and_then(|i| view.get(i)) {
                        total += sel.value.len() + sel.label.len();
                    }
                    for opt in view.iter() {
                        total += opt.value.len() + opt.label.len() + usize::from(opt.disabled);
                    }
                }
            }
        }
        total
    });
    assert!(acc > 0);
    assert_eq!(
        read_allocs, 0,
        "`SegmentedControl` reads and `SegmentedOptionsView` get/iter must make 0 heap allocations"
    );

    let measurer = HeuristicTextMeasurer;
    let resolved = ResolvedTextStyle::default();
    let ctx = LeafMeasureContext {
        store: &store,
        node,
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
    let (measured, measure_allocs) =
        count_allocs(|| SegmentedControlMeasureHook.measure(black_box(&ctx)));
    let sz = measured.expect("standalone segmented control intrinsic size");
    assert!(sz.width > 0.0 && sz.height > 0.0, "{sz:?}");
    assert_eq!(
        measure_allocs, 0,
        "`SegmentedControlMeasureHook::measure` must make 0 heap allocations"
    );
}
