//! Zero-allocation steady-state paint guard for `nativeview-text-input-tui`.

use std::hint::black_box;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Interaction, Layout, Visual};
use nativeview_tables::FocusModality;
use nativeview_test_support::{measure_allocs, AllocStats};
use nativeview_text_input::{TextInput, TextInputSpan, TextInputSpans};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_text_input_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let focused_id;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(10.0 * 16.0));

        let mut spans = TextInputSpans::new();
        spans.push(
            TextInputSpan::new(0, 5)
                .with_color(ColorRgba::rgb(96, 165, 250))
                .with_font_weight(700),
        );
        focused_id = tx.create();
        tx.edit::<Interaction>(focused_id).focusable(true);
        tx.edit::<Layout>(focused_id)
            .width(Length::points(30.0 * 8.0))
            .height(Length::points(3.0 * 16.0));
        tx.edit::<Visual>(focused_id).border_width(1.0);
        tx.edit::<TextInput>(focused_id).value("hello world from tui");
        tx.set_resource(focused_id, TextInput::SPANS, Some(&spans));

        let pwd = tx.create();
        tx.edit::<Layout>(pwd)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(16.0));
        tx.edit::<TextInput>(pwd)
            .value("supersecret")
            .secure(true);

        let multi = tx.create();
        tx.edit::<Layout>(multi)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<TextInput>(multi)
            .value("line one\nline two wrapped text")
            .multiline(true);

        tx.set_children(NodeId::ROOT, &[focused_id, pwd, multi]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(40, 10);
    nativeview_text_input_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("warm commit");
    backend.set_focus(&store, Some(focused_id), FocusModality::Keyboard);
    let mut ansi = Vec::with_capacity(16_384);
    let cur = backend.hardware_cursor();
    backend.flush(cur, &mut ansi);

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..64 {
            backend.paint_with_store(&store);
            let cur = backend.hardware_cursor();
            ansi.clear();
            black_box(backend.flush(cur, &mut ansi));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state TextInputTuiSystem paint must not allocate"
    );
}
