//! Zero-allocation steady-state measure + commit + paint + flush guard for
//! `nativeview-color-picker-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_color_picker::{ColorPicker, ColorPickerValue};
use nativeview_color_picker_tui::ColorPickerTuiMeasureHook;
use nativeview_engine::StoreBackend;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Accessibility, AriaTriState, FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_color_picker_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let palette;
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

        palette = tx.create();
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

    let c1 = Rgba::new(0xEF, 0x44, 0x44, 0x80);
    let c2 = Rgba::new(0x22, 0xC5, 0x5E, 0x80);
    {
        let mut tx = store.tx();
        tx.edit::<ColorPicker>(palette).value(c2);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("warm delta");
    backend.flush(None, &mut ansi);

    let hook = ColorPickerTuiMeasureHook::new();
    let measurer = CellTextMeasurer::default();
    let resolved_text = ResolvedTextStyle::default();

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for i in 0..32 {
            {
                let mut tx = store.tx();
                tx.edit::<ColorPicker>(palette)
                    .value(if i % 2 == 0 { c1 } else { c2 });
                tx.commit_into(&mut changes);
            }
            let ctx = LeafMeasureContext {
                store: &store,
                node: palette,
                known_dimensions: Size {
                    width: None,
                    height: None,
                },
                available_space: Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::MaxContent,
                },
                text_measurer: &measurer,
                resolved_text: &resolved_text,
                aspect_ratio: None,
            };
            black_box(hook.measure(&ctx));
            let _ = backend.commit(&store, &changes);
            ansi.clear();
            total_dirty += backend.flush(None, &mut ansi);
        }
    });
    assert!(total_dirty > 0, "alternating color value must produce dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state ColorPickerTuiSystem measure+commit+paint+flush must not allocate"
    );
}
