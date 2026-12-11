//! Zero-allocation steady-state paint guard for `nativeview-text-input-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Interaction, Layout, Visual};
use nativeview_tables::FocusModality;
use nativeview_test_support::{measure_allocs, AllocStats};
use nativeview_text_input::{TextInput, TextInputSpan, TextInputSpans};
use nativeview_text_input_tui::{TextInputTuiMeasureHook, TextInputTuiSystem};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_text_input_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (focused_id, preedit_id);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(12.0 * 16.0));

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
        tx.edit::<TextInput>(focused_id).value("hello 世界 👩‍👩‍👧‍👦 tui");
        tx.set_resource(focused_id, TextInput::SPANS, Some(&spans));

        preedit_id = tx.create();
        tx.edit::<Interaction>(preedit_id).focusable(true);
        tx.edit::<Layout>(preedit_id)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(16.0));
        tx.edit::<TextInput>(preedit_id).value("日本語");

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
            .value("line one 世\nline two wrapped text")
            .multiline(true);

        tx.set_children(NodeId::ROOT, &[focused_id, preedit_id, pwd, multi]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(40, 12);
    let sys = TextInputTuiSystem::new();
    let measure_hook = TextInputTuiMeasureHook::new(backend.metrics());
    backend.register_table_system(sys.clone());
    backend.register_measure_hook(
        <TextInput as nativeview_store::NvTable>::slot(),
        Arc::new(TextInputTuiMeasureHook::new(backend.metrics())),
    );
    backend.commit(&store, &changes).expect("warm commit");
    backend.set_focus(&store, Some(focused_id), FocusModality::Keyboard);

    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();
    let mut ansi = Vec::with_capacity(16_384);

    // Warm both selection + IME preedit paths so arena and ANSI scratch buffers are at steady capacity.
    sys.controller().set_ime_preedit(Some("かな".into()), Some((0, 6)));
    backend.paint_with_store(&store);
    let cur = backend.hardware_cursor();
    backend.flush(cur, &mut ansi);
    sys.controller().set_ime_preedit(None, None);
    sys.controller().set_caret_and_selection(&store, 12, 0);
    backend.paint_with_store(&store);
    let cur = backend.hardware_cursor();
    backend.flush(cur, &mut ansi);

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for step in 0..64usize {
            let caret = if step % 2 == 0 { 6 } else { 12 };
            let anchor = if step % 2 == 0 { 0 } else { 6 };
            sys.controller().set_caret_and_selection(&store, caret, anchor);
            let ctx = LeafMeasureContext {
                store: &store,
                node: focused_id,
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
            black_box(measure_hook.measure(&ctx));
            backend.paint_with_store(&store);
            let cur = backend.hardware_cursor();
            ansi.clear();
            total_dirty += black_box(backend.flush(cur, &mut ansi));
        }
    });
    assert!(total_dirty > 0, "zero_alloc guard must flush non-zero dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state TextInputTuiSystem paint+measure+flush must not allocate"
    );
}
