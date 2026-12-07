//! `CountingAlloc` guard: steady-state `nativeview-progress` reads, `fraction_at`, and
//! `ProgressMeasureHook` make zero heap allocations.

use std::hint::black_box;

use nativeview_layout::{
    AvailableSpace, HeuristicTextMeasurer, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle,
    Size,
};
use nativeview_progress::{Progress, ProgressMeasureHook, ProgressValue};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn progress_steady_state_reads_and_measure_hook_are_zero_alloc() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let mut store = NodeStore::new();
    let (det, indet, timer) = {
        let mut tx = store.tx();
        let det = tx.create();
        let indet = tx.create();
        let timer = tx.create();
        tx.set_children(NodeId::ROOT, &[det, indet, timer]);
        ProgressValue {
            value: 35.0,
            total: 100.0,
            tint: Some(Rgba::rgb(0, 122, 255)),
            ..ProgressValue::default()
        }
        .write(&mut tx, det);
        ProgressValue {
            indeterminate: true,
            ..ProgressValue::default()
        }
        .write(&mut tx, indet);
        ProgressValue {
            timer_start_s: 1_700_000_000,
            timer_end_s: 1_700_000_600,
            counts_down: true,
            ..ProgressValue::default()
        }
        .write(&mut tx, timer);
        tx.commit_into(&mut ChangeSet::default());
        (det, indet, timer)
    };

    let (acc, read_allocs) = count_allocs(|| {
        let mut sum = 0.0f32;
        for _ in 0..64 {
            for node in [det, indet, timer] {
                if let Some(row) = store.try_row::<Progress>(black_box(node))
                    && let Some(f) = row.fraction_at(1_700_000_150)
                {
                    sum += f;
                }
            }
        }
        sum
    });
    assert!(acc > 0.0);
    assert_eq!(read_allocs, 0, "`Progress` steady-state reads must make 0 heap allocations");

    let measurer = HeuristicTextMeasurer;
    let resolved = ResolvedTextStyle::default();
    for node in [det, indet, timer] {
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
            count_allocs(|| ProgressMeasureHook.measure(black_box(&ctx)));
        let sz = measured.expect("standalone progress intrinsic size");
        assert!((sz.width - 120.0).abs() < 0.01 && (sz.height - 8.0).abs() < 0.01, "{sz:?}");
        assert_eq!(
            measure_allocs, 0,
            "`ProgressMeasureHook::measure` must make 0 heap allocations"
        );
    }
}
