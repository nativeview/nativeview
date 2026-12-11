//! Zero-allocation steady-state paint & measure guard for `nativeview-button-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_button::{ButtonSize, ButtonValue, ButtonVariant};
use nativeview_button_tui::ButtonTuiMeasureHook;
use nativeview_engine::StoreBackend;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Interaction, Layout};
use nativeview_tables::FocusModality;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_button_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let mut b = tx.spawn();
        b.edit::<Interaction>().focusable(true);
        btn = b.id();
        ButtonValue {
            label: "Confirm".into(),
            variant: ButtonVariant::Primary,
            size: ButtonSize::Md,
            ..ButtonValue::default()
        }
        .write(&mut tx, btn);
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(40, 4);
    nativeview_button_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(8192);
    backend.flush(None, &mut ansi);
    // Pre-warm focus transitions so any one-time scratch buffers are already allocated.
    backend.set_focus(&store, Some(btn), FocusModality::Keyboard);
    backend.flush(None, &mut ansi);
    backend.set_focus(&store, None, FocusModality::Programmatic);
    backend.flush(None, &mut ansi);

    let hook = ButtonTuiMeasureHook::new();
    let measurer = CellTextMeasurer::default();
    let resolved_text = ResolvedTextStyle::default();
    let measure_ctx = LeafMeasureContext {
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
        resolved_text: &resolved_text,
        aspect_ratio: None,
    };

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for i in 0..32 {
            black_box(hook.measure(&measure_ctx));
            let target = if i % 2 == 0 { Some(btn) } else { None };
            backend.set_focus(&store, target, FocusModality::Keyboard);
            ansi.clear();
            total_dirty += backend.flush(None, &mut ansi);
        }
    });
    assert!(total_dirty > 0, "alternating focus must produce dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state ButtonTuiSystem measure+paint+flush must not allocate"
    );
}
