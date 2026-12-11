//! Live interactive cell-grid and `vt100` ANSI rendering/contrast tests for Milestone M3b
//! popup & picker TUI leaves (`select`, `date-picker`, `time-picker`, `color-picker`) plus
//! `nativeview-ui` top-layer `OverlayLayer::Popover` layering, keyboard navigation, and `Esc`
//! close-request light-dismiss.

use nativeview_abi::{
    ColorRgba, Dimension, EventBatchBuf, EventFlags, FocusMove, FrameId, KeyEventInput, NodeId,
    SurfaceId, TimestampUs, CLOSE_KEY_ESCAPE,
};
use nativeview_backend_tui::{ColorDepth, TuiBackend};
use nativeview_color_picker::ColorPickerValue;
use nativeview_date_picker::{pack_date, DatePickerValue};
use nativeview_engine::StoreBackend;
use nativeview_i18n::{CalendarDate, CalendarTime};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_select::{SelectOptionItem, SelectOptions, SelectValue};
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Accessibility, AlignItems, AriaTriState, ColorSchemeHint, FlexDirection, Layout, Visual,
};
use nativeview_time_picker::{pack_time, TimePickerValue, TIME_NONE};
use nativeview_ui::{
    ListOption, NativeColorPicker, NativeDatePicker, NativeSelect, NativeTimePicker, PlatformLook,
    Select, Theme, ThemeProvider,
};
use nativeview_view::{view, ReactiveSurface};
use nv_runtime::dispatch_with_close_request;

fn register_popup_leaves(backend: &mut TuiBackend) {
    nativeview_button_tui::register_on(backend);
    nativeview_checkbox_tui::register_on(backend);
    nativeview_toggle_tui::register_on(backend);
    nativeview_select_tui::register_on(backend);
    nativeview_date_picker_tui::register_on(backend);
    nativeview_time_picker_tui::register_on(backend);
    nativeview_color_picker_tui::register_on(backend);
}

fn render_into_vt100(backend: &mut TuiBackend, parser: &mut vt100::Parser) -> Vec<u8> {
    let mut ansi = Vec::with_capacity(16_384);
    backend.flush(None, &mut ansi);
    parser.process(&ansi);
    ansi
}

fn send_key(
    surface: &mut ReactiveSurface,
    backend: &mut TuiBackend,
    key: &str,
    code: &str,
    ts_us: u64,
) {
    let target = backend.focused_node().unwrap_or(NodeId::ROOT);
    let mut batch = EventBatchBuf::new();
    let mut close_buf = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: target,
        timestamp: TimestampUs(ts_us),
        key,
        code,
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    let _ = dispatch_with_close_request(backend.scene(), batch.as_validated(), &mut close_buf, |part| {
        let d = surface.dispatch_events(part);
        let close = surface.take_close_request();
        let outcome = surface.take_key_outcome();
        (d, close, outcome)
    });
}

#[test]
fn composed_select_popover_layers_above_backdrop_navigates_and_dismisses_on_esc() {
    let cols = 64u16;
    let rows = 18u16;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let selected = Signal::new(Some("us".to_owned()));
        let opts = vec![
            ListOption::new("us", "United States"),
            ListOption::new("de", "Germany"),
            ListOption::new("jp", "Japan"),
            ListOption::new("br", "Brazil"),
        ];
        view! {
            ThemeProvider(theme: move || Theme::DARK.with_platform_look(PlatformLook::Terminal)) {
                Node(
                    test_id: "popup-stage",
                    style: move || {
                        TypedStyle::new()
                            .flex_col()
                            .width(Dimension::Percent(100.0))
                            .height(Dimension::Percent(100.0))
                            .padding(8.0)
                            .gap(8.0)
                            .bg(ColorRgba::rgb(15, 23, 42))
                    },
                ) {
                    Select(
                        options: opts,
                        value: move || selected.get(),
                        placeholder: "Choose country",
                        on_change: move |v| selected.set(Some(v)),
                    )
                    Text("BACKDROP_LINE_ALPHA_UNDERNEATH_POPUP")
                    Text("BACKDROP_LINE_BETA_UNDERNEATH_POPUP")
                    Text("BACKDROP_LINE_GAMMA_UNDERNEATH_POPUP")
                    Text(move || format!("Selected: {}", selected.get().unwrap_or_default()))
                }
            }
        }
    });

    let mut backend = TuiBackend::new(cols, rows);
    register_popup_leaves(&mut backend);
    let mut parser = vt100::Parser::new(
        core::num::NonZeroU16::new(rows).expect("rows > 0"),
        core::num::NonZeroU16::new(cols).expect("cols > 0"),
        0,
    );

    // 1. Initial closed frame: trigger shows United States, backdrop is visible, options hidden.
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let _ = render_into_vt100(&mut backend, &mut parser);
    let closed_screen = parser.screen().contents();
    assert!(
        closed_screen.contains("United States") && closed_screen.contains("Selected: us"),
        "expected closed select trigger:\n{closed_screen}"
    );
    assert!(
        closed_screen.contains("BACKDROP_LINE_ALPHA_UNDERNEATH_POPUP"),
        "expected visible backdrop when closed:\n{closed_screen}"
    );
    assert!(
        !closed_screen.contains("Germany"),
        "popup option must stay closed initially:\n{closed_screen}"
    );

    // 2. Focus trigger and press Enter -> top-layer OverlayLayer::Popover opens over backdrop.
    assert!(
        backend.traverse_focus(surface.store(), FocusMove::Next).is_some(),
        "expected focusable Select trigger"
    );
    send_key(&mut surface, &mut backend, "Enter", "Enter", 100);
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert!(
        backend.scene().close_request_target().is_some(),
        "open Select popover must register a close-request target"
    );
    let _ = render_into_vt100(&mut backend, &mut parser);
    let open_screen = parser.screen().contents();
    assert!(
        open_screen.contains("Germany")
            && open_screen.contains("Japan")
            && open_screen.contains("Brazil"),
        "expected open popover options above backdrop:\n{open_screen}"
    );

    // 3. Navigate with ArrowDown + Enter -> selects Germany and closes popover.
    send_key(&mut surface, &mut backend, "ArrowDown", "ArrowDown", 200);
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    send_key(&mut surface, &mut backend, "Enter", "Enter", 300);
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    let _ = render_into_vt100(&mut backend, &mut parser);
    let after_select = parser.screen().contents();
    assert!(
        after_select.contains("Selected: de") && after_select.contains("Germany"),
        "expected Germany selected after ArrowDown + Enter:\n{after_select}"
    );
    assert!(
        !after_select.contains("Brazil"),
        "popover should close after committing selection:\n{after_select}"
    );
    assert!(
        after_select.contains("BACKDROP_LINE_ALPHA_UNDERNEATH_POPUP"),
        "backdrop should reappear after popover closes:\n{after_select}"
    );

    // 4. Re-open with Enter, move highlight with ArrowDown, then Escape light-dismisses via
    //    CLOSE_KEY_ESCAPE without changing selection!
    send_key(&mut surface, &mut backend, "Enter", "Enter", 400);
    surface.commit_to(FrameId(5), &mut backend).expect("frame 5");
    assert!(
        backend.scene().close_request_target().is_some(),
        "re-opened popover must register close-request target"
    );
    send_key(&mut surface, &mut backend, "ArrowDown", "ArrowDown", 450);
    surface.commit_to(FrameId(6), &mut backend).expect("frame 6");
    send_key(
        &mut surface,
        &mut backend,
        CLOSE_KEY_ESCAPE,
        "Escape",
        500,
    );
    surface.commit_to(FrameId(7), &mut backend).expect("frame 7");
    let _ = render_into_vt100(&mut backend, &mut parser);
    let after_esc = parser.screen().contents();
    assert!(
        backend.scene().close_request_target().is_none(),
        "Escape must light-dismiss the open popover"
    );
    assert!(
        after_esc.contains("Selected: de") && !after_esc.contains("Brazil"),
        "Escape dismiss must keep previous selection and hide popover:\n{after_esc}"
    );
}

#[test]
fn native_pickers_trigger_keyboard_stepping_and_vt100_ansi_contrast() {
    let cols = 56u16;
    let rows = 14u16;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sel_val = Signal::new(Some("de".to_owned()));
        let date_val =
            LocalSignal::new(Some(CalendarDate::new(2026, 12, 11).expect("valid date")));
        let time24_val =
            LocalSignal::new(Some(CalendarTime::new(14, 30, 0).expect("valid time")));
        let time12_val =
            LocalSignal::new(Some(CalendarTime::new(14, 30, 0).expect("valid time")));
        let color_val = LocalSignal::new(ColorRgba::rgb(0x3B, 0x82, 0xF6));
        let opts = vec![
            ListOption::new("us", "United States"),
            ListOption::new("de", "Germany"),
            ListOption::new("jp", "Japan"),
        ];
        view! {
            ThemeProvider(theme: move || Theme::DARK.with_platform_look(PlatformLook::Terminal)) {
                Node(
                    test_id: "native-pickers-stage",
                    style: move || {
                        TypedStyle::new()
                            .flex_col()
                            .align_items(AlignItems::FlexStart.into())
                            .width(Dimension::Percent(100.0))
                            .height(Dimension::Percent(100.0))
                            .bg(ColorRgba::rgb(15, 23, 42))
                    },
                ) {
                    NativeSelect(
                        options: opts,
                        value: move || sel_val.get(),
                        on_change: move |v| sel_val.set(Some(v)),
                    )
                    NativeDatePicker(
                        value: move || date_val.get(),
                        on_change: move |d| date_val.set(d),
                    )
                    NativeTimePicker(
                        value: move || time24_val.get(),
                        use_24h: true,
                        on_change: move |t| time24_val.set(t),
                    )
                    NativeTimePicker(
                        value: move || time12_val.get(),
                        use_24h: false,
                        on_change: move |t| time12_val.set(t),
                    )
                    NativeColorPicker(
                        value: move || color_val.get(),
                        on_change: move |c| color_val.set(c),
                    )
                }
            }
        }
    });

    let mut backend = TuiBackend::new(cols, rows);
    register_popup_leaves(&mut backend);
    let mut parser = vt100::Parser::new(
        core::num::NonZeroU16::new(rows).expect("rows > 0"),
        core::num::NonZeroU16::new(cols).expect("cols > 0"),
        0,
    );

    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let ansi = render_into_vt100(&mut backend, &mut parser);
    let screen = parser.screen().contents();
    assert!(screen.contains("[ Germany       ▾ ]"), "expected NativeSelect trigger:\n{screen}");
    assert!(screen.contains("[ 2026-12-11 ▾ ]"), "expected NativeDatePicker trigger:\n{screen}");
    assert!(screen.contains("[ 14:30 ▾ ]"), "expected 24h NativeTimePicker trigger:\n{screen}");
    assert!(screen.contains("[ 2:30 PM  ▾ ]"), "expected 12h NativeTimePicker trigger:\n{screen}");
    assert!(screen.contains("[ ██ #3B82F6 ]"), "expected NativeColorPicker trigger:\n{screen}");

    // Verify truecolor ANSI swatch cell color & contrast inside parsed vt100 screen.
    let swatch_cell = parser.screen().cell(4, 2).expect("color swatch cell");
    assert_eq!(
        swatch_cell.fgcolor(),
        vt100::Color::Rgb(0x3B, 0x82, 0xF6),
        "expected truecolor RGB swatch in vt100; ansi={:?}",
        String::from_utf8_lossy(&ansi)
    );
    let hex_cell = parser.screen().cell(4, 5).expect("hex readout cell");
    assert_ne!(
        hex_cell.fgcolor(),
        hex_cell.bgcolor(),
        "hex text fg/bg must maintain visible contrast"
    );

    // Step each picker via live keyboard events after focusing it with Tab.
    // 1. NativeSelect: ArrowDown -> Japan
    assert!(backend.traverse_focus(surface.store(), FocusMove::Next).is_some());
    send_key(&mut surface, &mut backend, "ArrowDown", "ArrowDown", 100);
    // 2. NativeDatePicker: ArrowUp -> 2026-12-12
    assert!(backend.traverse_focus(surface.store(), FocusMove::Next).is_some());
    send_key(&mut surface, &mut backend, "ArrowUp", "ArrowUp", 200);
    // 3. NativeTimePicker (24h): ArrowUp -> 14:31
    assert!(backend.traverse_focus(surface.store(), FocusMove::Next).is_some());
    send_key(&mut surface, &mut backend, "ArrowUp", "ArrowUp", 300);
    // 4. NativeTimePicker (12h): ArrowDown -> 2:29 PM
    assert!(backend.traverse_focus(surface.store(), FocusMove::Next).is_some());
    send_key(&mut surface, &mut backend, "ArrowDown", "ArrowDown", 400);
    // 5. NativeColorPicker: ArrowRight -> hue nudge changes #3B82F6
    assert!(backend.traverse_focus(surface.store(), FocusMove::Next).is_some());
    send_key(&mut surface, &mut backend, "ArrowRight", "ArrowRight", 500);

    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    let _ = render_into_vt100(&mut backend, &mut parser);
    let updated = parser.screen().contents();
    assert!(updated.contains("Japan"), "expected NativeSelect stepped to Japan:\n{updated}");
    assert!(updated.contains("2026-12-12"), "expected NativeDatePicker stepped to 2026-12-12:\n{updated}");
    assert!(updated.contains("14:31"), "expected 24h NativeTimePicker stepped to 14:31:\n{updated}");
    assert!(updated.contains("2:29 PM"), "expected 12h NativeTimePicker stepped to 2:29 PM:\n{updated}");
    assert!(
        !updated.contains("#3B82F6") && updated.contains("██ #"),
        "expected NativeColorPicker hue stepped from #3B82F6:\n{updated}"
    );

    // Verify 256-color and 16-color quantization parses cleanly in vt100.
    for depth in [ColorDepth::Ansi256, ColorDepth::Ansi16] {
        backend.set_color_depth(depth);
        backend.paint_with_store(surface.store());
        let _ = render_into_vt100(&mut backend, &mut parser);
        let q = parser.screen().contents();
        assert!(q.contains("2026-12-12") && q.contains("14:31"), "{depth:?} render:\n{q}");
    }
}

#[test]
fn expanded_standalone_popups_render_cleanly_through_vt100() {
    let cols = 78u16;
    let rows = 16u16;
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(f32::from(cols) * 8.0))
            .height(Length::points(f32::from(rows) * 16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .color_scheme(ColorSchemeHint::Dark);

        let sel = tx.create();
        tx.edit::<Accessibility>(sel)
            .expanded(Some(AriaTriState::True));
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("us", "United States"),
                SelectOptionItem::new("de", "Germany"),
                SelectOptionItem::new("jp", "Japan"),
            ])),
            selected_index: 1,
            placeholder: "".into(),
            disabled: false,
            label: "Country".into(),
            tint: None,
        }
        .write(&mut tx, sel);

        let dp = tx.create();
        tx.edit::<Accessibility>(dp)
            .expanded(Some(AriaTriState::True));
        DatePickerValue {
            value: pack_date(2026, 12, 11).expect("valid date"),
            min: pack_date(2026, 12, 5).expect("valid min"),
            max: pack_date(2026, 12, 25).expect("valid max"),
            disabled: false,
            placeholder: "".into(),
            label: "Date".into(),
            tint: None,
        }
        .write(&mut tx, dp);

        let tp = tx.create();
        tx.edit::<Accessibility>(tp)
            .expanded(Some(AriaTriState::True));
        TimePickerValue {
            value: pack_time(14, 30, 0).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: false,
            disabled: false,
            placeholder: "".into(),
            label: "Time".into(),
            tint: None,
        }
        .write(&mut tx, tp);

        let cp = tx.create();
        tx.edit::<Accessibility>(cp)
            .expanded(Some(AriaTriState::True));
        ColorPickerValue {
            value: Rgba::rgb(0x3B, 0x82, 0xF6),
            supports_alpha: false,
            disabled: false,
            label: "Color".into(),
            tint: None,
        }
        .write(&mut tx, cp);

        tx.set_children(NodeId::ROOT, &[sel, dp, tp, cp]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(cols, rows);
    register_popup_leaves(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let mut parser = vt100::Parser::new(
        core::num::NonZeroU16::new(rows).expect("rows > 0"),
        core::num::NonZeroU16::new(cols).expect("cols > 0"),
        0,
    );
    let _ = render_into_vt100(&mut backend, &mut parser);
    let screen = parser.screen().contents();
    assert!(screen.contains("▸ Germany"), "expected select popup:\n{screen}");
    assert!(screen.contains("December 2026") && screen.contains("Mo Tu We Th Fr Sa Su"), "expected calendar popup:\n{screen}");
    assert!(screen.contains("2:30 PM") && screen.contains('▲') && screen.contains('▼'), "expected time stepper popup:\n{screen}");
    assert!(screen.contains("#3B82F6") && screen.contains("▸██") && screen.contains("H:217 "), "expected color palette popup:\n{screen}");
}
