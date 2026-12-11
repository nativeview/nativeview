//! `CountingAlloc` guard: steady-state `nativeview-button` reads, policy lookups, and measure hook
//! make zero heap allocations.

mod support;

use std::hint::black_box;

use nativeview_button::policy::{
    button_border_width, button_corner_radius, button_font_size, button_height, button_padding_x,
    button_padding_y, button_variant_border, button_variant_fg, button_variant_fill,
};
use nativeview_button::{Button, ButtonMeasureHook, Pressable};
use nativeview_layout::{
    AvailableSpace, HeuristicTextMeasurer, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle,
    Size,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn button_and_pressable_steady_state_are_zero_alloc() {
    nativeview_tables::tables::register_core_tables();
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let (store, btn, press) = support::store_with_rows();
    let (acc, allocs) = count_allocs(|| {
        let mut total = 0usize;
        for _ in 0..64 {
            if let Some(row) = store.try_row::<Button>(black_box(btn)) {
                total += row.label().len()
                    + row.variant().keyword().len()
                    + row.size().keyword().len()
                    + row.role().keyword().len()
                    + (button_height(row.size()) as usize)
                    + (button_padding_x(row.size()) as usize)
                    + (button_padding_y(row.size()) as usize)
                    + (button_font_size(row.size()) as usize)
                    + (button_corner_radius() as usize)
                    + (button_border_width() as usize)
                    + usize::from(button_variant_fill(row.variant(), false).a())
                    + usize::from(button_variant_fg(row.variant(), true).a())
                    + usize::from(button_variant_border(row.variant(), true).a());
            }
            if let Some(row) = store.try_row::<Pressable>(black_box(press)) {
                total += row.role().keyword().len()
                    + usize::from(row.disabled())
                    + usize::from(row.loading());
            }
        }
        total
    });
    assert!(acc > 0);
    assert_eq!(allocs, 0, "`Button`/`Pressable` steady-state reads must make 0 heap allocations");

    let measurer = HeuristicTextMeasurer;
    let resolved = ResolvedTextStyle::default();
    let ctx = LeafMeasureContext {
        store: &store,
        node: btn,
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
    let (measured, measure_allocs) = count_allocs(|| ButtonMeasureHook.measure(black_box(&ctx)));
    let sz = measured.expect("standalone button intrinsic size");
    assert!(sz.width > 0.0 && sz.height > 0.0);
    assert_eq!(measure_allocs, 0, "`ButtonMeasureHook::measure` must make 0 heap allocations");
}
