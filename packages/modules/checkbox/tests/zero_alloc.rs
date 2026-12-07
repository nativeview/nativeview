//! `CountingAlloc` guard: steady-state `nativeview-checkbox` reads and `CheckboxMeasureHook` make
//! zero heap allocations.

use std::hint::black_box;

use nativeview_checkbox::{Checkbox, CheckboxMeasureHook, CheckboxState, CheckboxValue};
use nativeview_layout::{
    AvailableSpace, HeuristicTextMeasurer, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle,
    Size,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn checkbox_steady_state_reads_and_measure_hook_are_zero_alloc() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let mut store = NodeStore::new();
    let (bare, labeled) = {
        let mut tx = store.tx();
        let bare = tx.create();
        let labeled = tx.create();
        tx.set_children(NodeId::ROOT, &[bare, labeled]);
        CheckboxValue {
            state: CheckboxState::Checked,
            disabled: false,
            label: String::new(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, bare);
        CheckboxValue {
            state: CheckboxState::Indeterminate,
            disabled: true,
            label: "Select all".to_owned(),
            tint: None,
        }
        .write(&mut tx, labeled);
        tx.commit_into(&mut ChangeSet::default());
        (bare, labeled)
    };

    let (acc, read_allocs) = count_allocs(|| {
        let mut total = 0usize;
        for _ in 0..64 {
            for node in [bare, labeled] {
                if let Some(row) = store.try_row::<Checkbox>(black_box(node)) {
                    total += usize::from(row.state().is_checked())
                        + usize::from(row.state().is_indeterminate())
                        + usize::from(row.disabled())
                        + row.label().len()
                        + usize::from(row.tint().map_or(0, |c| c.a()));
                }
            }
        }
        total
    });
    assert!(acc > 0);
    assert_eq!(read_allocs, 0, "`Checkbox` steady-state reads must make 0 heap allocations");

    let measurer = HeuristicTextMeasurer;
    let resolved = ResolvedTextStyle::default();
    for node in [bare, labeled] {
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
            count_allocs(|| CheckboxMeasureHook.measure(black_box(&ctx)));
        let sz = measured.expect("standalone checkbox intrinsic size");
        assert!(sz.width >= 20.0 && sz.height >= 20.0, "{sz:?}");
        assert_eq!(
            measure_allocs, 0,
            "`CheckboxMeasureHook::measure` must make 0 heap allocations"
        );
    }
}
