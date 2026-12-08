//! `CountingAlloc` guard: steady-state `nativeview-color-picker` reads, hex formatting/parsing,
//! and `ColorPickerMeasureHook` make zero heap allocations.

use std::hint::black_box;

use nativeview_color_picker::{
    ColorPicker, ColorPickerMeasureHook, ColorPickerValue, format_hex_rgb, format_hex_rgba,
    parse_hex_color,
};
use nativeview_layout::{
    AvailableSpace, HeuristicTextMeasurer, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle,
    Size,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn color_picker_steady_state_reads_hex_codec_and_measure_hook_are_zero_alloc() {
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
        ColorPickerValue {
            value: Rgba::new(0x25, 0x63, 0xEB, 0x80),
            supports_alpha: true,
            disabled: false,
            label: "Accent color".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());
        n
    };

    let (acc, read_allocs) = count_allocs(|| {
        let mut total = 0usize;
        let mut rgb = [0u8; 7];
        let mut rgba = [0u8; 9];
        for _ in 0..64 {
            if let Some(row) = store.try_row::<ColorPicker>(black_box(node)) {
                total += row.label().len();
                let s1 = format_hex_rgb(row.value(), &mut rgb);
                let s2 = format_hex_rgba(row.value(), &mut rgba);
                total += s1.len() + s2.len();
                if let Some(parsed) = parse_hex_color(s2) {
                    total += usize::from(parsed.r());
                }
            }
        }
        total
    });
    assert!(acc > 0);
    assert_eq!(
        read_allocs, 0,
        "`ColorPicker` reads and hex codec must make 0 heap allocations"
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
        count_allocs(|| ColorPickerMeasureHook.measure(black_box(&ctx)));
    let sz = measured.expect("standalone color picker intrinsic size");
    assert!(sz.width > 0.0 && sz.height > 0.0, "{sz:?}");
    assert_eq!(
        measure_allocs, 0,
        "`ColorPickerMeasureHook::measure` must make 0 heap allocations"
    );
}
