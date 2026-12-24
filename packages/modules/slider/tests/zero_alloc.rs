//! `CountingAlloc` guard: steady-state `nativeview-slider` reads and `SliderMeasureHook` make
//! zero heap allocations.

use std::hint::black_box;

use nativeview_layout::{
    AvailableSpace, HeuristicTextMeasurer, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle,
    Size,
};
use nativeview_slider::{
    Slider, SliderMeasureHook, SliderStyle, SliderValue, fluid_icon_nudge, fluid_track_thickness,
    quantize_slider_ticks, rubber_band_stretch, slider_fill_span, slider_fraction,
    slider_neutral_fraction,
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
            style: SliderStyle::Fluid,
            neutral_value: Some(50.0),
            tick_count: 5,
            snap_to_ticks: false,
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
            ..Default::default()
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
                    let q = quantize_slider_ticks(
                        row.value(),
                        row.min(),
                        row.max(),
                        row.step(),
                        row.tick_count(),
                        row.snap_to_ticks(),
                    );
                    let f = slider_fraction(q, row.min(), row.max());
                    let nf = slider_neutral_fraction(row.neutral_value(), row.min(), row.max());
                    let (s0, s1) = slider_fill_span(f, nf);
                    let stretch = rubber_band_stretch(8.0, 17.0);
                    let thick = fluid_track_thickness(7.0, 14.0, 1.0, stretch / 17.0);
                    let nudge = fluid_icon_nudge(stretch, 17.0, 8.0);
                    total += s0 + s1 + thick + nudge + row.label().len() as f32;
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
