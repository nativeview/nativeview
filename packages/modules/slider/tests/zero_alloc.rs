//! `CountingAlloc` guard: steady-state `nativeview-slider` reads and `SliderMeasureHook` make
//! zero heap allocations.

use std::hint::black_box;

use nativeview_layout::{
    AvailableSpace, HeuristicTextMeasurer, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle,
    Size,
};
use nativeview_slider::{
    Slider, SliderMeasureHook, SliderValue, quantize_slider_value, slider_fraction,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn slider_steady_state_reads_math_and_measure_hook_are_zero_alloc() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let mut store = NodeStore::new();
    let (horiz, vert) = {
        let mut tx = store.tx();
        let horiz = tx.create();
        let vert = tx.create();
        tx.set_children(NodeId::ROOT, &[horiz, vert]);
        SliderValue {
            value: 50.0,
            min: 0.0,
            max: 100.0,
            step: 5.0,
            disabled: false,
            vertical: false,
            label: "Volume".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, horiz);
        SliderValue {
            value: 25.0,
            min: 0.0,
            max: 100.0,
            step: 0.0,
            disabled: true,
            vertical: true,
            label: "Pitch".to_owned(),
            tint: None,
        }
        .write(&mut tx, vert);
        tx.commit_into(&mut ChangeSet::default());
        (horiz, vert)
    };

    let (acc, read_allocs) = count_allocs(|| {
        let mut total = 0.0f32;
        for _ in 0..64 {
            for node in [horiz, vert] {
                if let Some(row) = store.try_row::<Slider>(black_box(node)) {
                    let q = quantize_slider_value(row.value(), row.min(), row.max(), row.step());
                    total += slider_fraction(q, row.min(), row.max()) + row.label().len() as f32;
                }
            }
        }
        total
    });
    assert!(acc > 0.0);
    assert_eq!(read_allocs, 0, "`Slider` steady-state reads and math must make 0 heap allocations");

    let measurer = HeuristicTextMeasurer;
    let resolved = ResolvedTextStyle::default();
    for node in [horiz, vert] {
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
            count_allocs(|| SliderMeasureHook.measure(black_box(&ctx)));
        let sz = measured.expect("standalone slider intrinsic size");
        assert!(sz.width > 0.0 && sz.height > 0.0, "{sz:?}");
        assert_eq!(
            measure_allocs, 0,
            "`SliderMeasureHook::measure` must make 0 heap allocations"
        );
    }
}
