//! Zero-allocation steady-state paint guard for `nativeview-color-picker-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_color_picker::ColorPickerValue;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Accessibility, AriaTriState, FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_color_picker_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(30.0 * 8.0))
            .height(Length::points(10.0 * 16.0));

        let compact = tx.create();
        ColorPickerValue {
            value: Rgba::rgb(0x3B, 0x82, 0xF6),
            supports_alpha: false,
            disabled: false,
            label: "Accent".into(),
            tint: None,
        }
        .write(&mut tx, compact);

        let palette = tx.create();
        tx.edit::<Accessibility>(palette)
            .expanded(Some(AriaTriState::True));
        ColorPickerValue {
            value: Rgba::new(0xEF, 0x44, 0x44, 0x80),
            supports_alpha: true,
            disabled: false,
            label: "Palette".into(),
            tint: None,
        }
        .write(&mut tx, palette);

        tx.set_children(NodeId::ROOT, &[compact, palette]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(30, 10);
    nativeview_color_picker_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(16_384);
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
        "steady-state ColorPickerTuiSystem paint must not allocate"
    );
}
