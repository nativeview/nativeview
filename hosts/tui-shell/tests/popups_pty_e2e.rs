//! In-process cell-grid + `vt100` ANSI rendering/WCAG contrast tests AND real Unix `openpty`
//! end-to-end PTY tests for Milestone M3b popup & picker TUI leaves (`select`, `date-picker`,
//! `time-picker`, `color-picker`) plus `nativeview-ui` top-layer `OverlayLayer::Popover`
//! layering, backdrop occlusion, keyboard navigation, and `Esc` close-request light-dismiss.

mod common;

use common::{register_popup_leaves, render_into_vt100};
use nativeview_abi::{
    ColorRgba, Dimension, EventBatchBuf, EventFlags, FocusMove, FrameId, KeyEventInput, NodeId,
    SurfaceId, TimestampUs, CLOSE_KEY_ESCAPE,
};
use nativeview_backend_tui::{ColorDepth, TuiBackend};
use nativeview_i18n::{CalendarDate, CalendarTime};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AlignItems;
use nativeview_ui::{
    ListOption, NativeColorPicker, NativeDatePicker, NativeSelect, NativeTimePicker, PlatformLook,
    Select, Theme, ThemeProvider,
};
use nativeview_view::{view, ReactiveSurface};
use nv_runtime::dispatch_with_close_request;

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
fn in_process_composed_select_popover_layers_occludes_backdrop_and_dismisses_on_esc() {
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
    assert!(
        !open_screen.contains("BACKDROP_LINE_ALPHA_UNDERNEATH_POPUP")
            || !open_screen.contains("BACKDROP_LINE_BETA_UNDERNEATH_POPUP"),
        "open OverlayLayer::Popover must occlude underlying backdrop cells:\n{open_screen}"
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
fn in_process_native_pickers_trigger_keyboard_stepping_and_vt100_ansi_contrast() {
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

#[cfg(unix)]
#[test]
fn real_pty_demo_exercises_select_popover_and_native_pickers() {
    use std::io::Write;
    use std::time::{Duration, Instant};

    use common::{open_pty, pump_until, spawn_demo_in_pty};

    let cols = 92u16;
    let rows = 26u16;
    let (mut master, slave) = open_pty(cols, rows).expect("openpty");
    let mut child = spawn_demo_in_pty(slave);

    let mut parser = vt100::Parser::new(
        core::num::NonZeroU16::new(rows).expect("rows > 0"),
        core::num::NonZeroU16::new(cols).expect("cols > 0"),
        0,
    );
    let mut raw_log = Vec::new();

    let saw_probe = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |_, raw| {
        raw.windows(3).any(|w| w == b"\x1b[c")
    });
    assert!(saw_probe, "expected DA1 startup probe in PTY output");
    master
        .write_all(
            b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[?1u\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
        )
        .expect("write probe reply");
    master.flush().expect("flush probe reply");

    let saw_initial = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(5), |p, _| {
        let text = p.screen().contents();
        text.contains("Berlin")
            && text.contains("2026-12-11")
            && text.contains("14:30")
            && text.contains("#3B82F6")
            && text.contains("Row 01")
    });
    assert!(saw_initial, "initial PTY screen missing picker row:\n{}", parser.screen().contents());

    // Tab 9 times onto `Select`, then Enter opens OverlayLayer::Popover.
    for _ in 0..9 {
        master.write_all(b"\t").expect("write Tab");
        master.flush().expect("flush Tab");
        std::thread::sleep(Duration::from_millis(20));
    }
    master.write_all(b"\r").expect("Enter to open Select popover");
    master.flush().expect("flush Enter");
    assert!(
        pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
            let text = p.screen().contents();
            text.contains("Tokyo") && text.contains("Zurich")
        }),
        "expected Select OverlayLayer::Popover options over live PTY:\n{}",
        parser.screen().contents()
    );

    // ArrowDown + Enter selects Tokyo and closes popover.
    master.write_all(b"\x1b[B").expect("ArrowDown");
    master.flush().expect("flush");
    std::thread::sleep(Duration::from_millis(50));
    master.write_all(b"\r").expect("Enter to commit Tokyo");
    master.flush().expect("flush");
    assert!(
        pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
            let text = p.screen().contents();
            text.contains("Tokyo") && !text.contains("Zurich")
        }),
        "expected Tokyo selected and popover closed:\n{}",
        parser.screen().contents()
    );

    // Re-open with Enter, then bare Escape light-dismisses popover WITHOUT quitting shell.
    master.write_all(b"\r").expect("re-open Select popover");
    master.flush().expect("flush");
    assert!(
        pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
            p.screen().contents().contains("Zurich")
        }),
        "expected re-opened popover:\n{}",
        parser.screen().contents()
    );
    master.write_all(b"\x1b").expect("Escape to dismiss popover");
    master.flush().expect("flush");
    assert!(
        pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
            let text = p.screen().contents();
            text.contains("Tokyo") && !text.contains("Zurich")
        }),
        "expected Escape to light-dismiss popover:\n{}",
        parser.screen().contents()
    );
    assert!(
        child.0.try_wait().expect("try_wait").is_none(),
        "Escape dismissing an open popover must not exit nativeview-tui-shell"
    );

    // Tab through NativeDatePicker, NativeTimePicker, NativeColorPicker and step each via VT keys.
    for (key, expected) in [
        (b"\t\x1b[A".as_slice(), "2026-12-12"),
        (b"\t\x1b[A".as_slice(), "14:31"),
    ] {
        master.write_all(&key[..1]).expect("Tab");
        master.flush().expect("flush");
        std::thread::sleep(Duration::from_millis(40));
        master.write_all(&key[1..]).expect("ArrowUp");
        master.flush().expect("flush");
        assert!(
            pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
                p.screen().contents().contains(expected)
            }),
            "expected '{expected}' over live PTY:\n{}",
            parser.screen().contents()
        );
    }
    master.write_all(b"\t").expect("Tab to ColorPicker");
    master.flush().expect("flush");
    std::thread::sleep(Duration::from_millis(40));
    master.write_all(b"\x1b[C").expect("ArrowRight on ColorPicker");
    master.flush().expect("flush");
    assert!(
        pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
            let text = p.screen().contents();
            !text.contains("#3B82F6") && text.contains("██ #")
        }),
        "expected ColorPicker hue step over live PTY:\n{}",
        parser.screen().contents()
    );

    // Bare Escape with no open popover exits cleanly with code 0.
    master.write_all(b"\x1b").expect("Escape to exit");
    master.flush().expect("flush");
    let mut exited = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let _ = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_millis(30), |_, _| false);
        if let Some(status) = child.0.try_wait().expect("try_wait") {
            assert!(status.success(), "expected clean exit 0, got {status:?}");
            exited = true;
            break;
        }
    }
    assert!(exited, "nativeview-tui-shell did not exit cleanly after bare Escape");
}
