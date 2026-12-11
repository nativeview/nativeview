//! Live Unix PTY verification of M3a controls: Dark & Light SGR contrast, uniform focused
//! `SegmentedControl` pill (zero `REVERSE` cutout), SGR 1006 mouse clicks/drags reaching exact
//! Slider 0%/100% endpoints, Stepper/Segmented clicks, and CJK/horizontal-scroll `TextInput`.

#![cfg(unix)]

mod common;

use std::io::Write;
use std::time::Duration;

use common::{
    assert_text_contrast, find_text_pos, open_pty, pump_until, send_sgr_click, send_sgr_drag,
    spawn_demo_in_pty,
};

fn assert_m3a_controls_contrast(screen: &vt100::Screen, mode: &str) {
    assert_text_contrast(screen, "━", 3.0, &format!("{mode} slider fill"));
    // Check unfilled slider track `'─'` immediately right of thumb `'●'` (not the Card border).
    let pos = find_text_pos(screen, "●─").or_else(|| find_text_pos(screen, "◉─"));
    assert!(
        pos.is_some(),
        "{mode}: slider thumb+track not found:\n{}",
        screen.contents()
    );
    let (sl_r, thumb_c) = pos.expect("checked above");
    let track_cell = screen.cell(sl_r, thumb_c + 1).expect("slider track cell");
    let fg_opt = match track_cell.fgcolor() {
        vt100::Color::Rgb(r, g, b) => Some((r, g, b)),
        _ => None,
    };
    assert!(
        fg_opt.is_some(),
        "{mode} slider track: expected RGB fg, got {:?}",
        track_cell.fgcolor()
    );
    let fg = fg_opt.expect("checked above");
    let bg_opt = match track_cell.bgcolor() {
        vt100::Color::Rgb(r, g, b) => Some((r, g, b)),
        _ => None,
    };
    assert!(
        bg_opt.is_some(),
        "{mode} slider track: expected RGB bg, got {:?}",
        track_cell.bgcolor()
    );
    let bg = bg_opt.expect("checked above");
    let ratio = common::wcag_contrast(fg, bg);
    assert!(
        ratio >= 3.0,
        "{mode} slider track contrast too low ({ratio:.2}:1 < 3.0:1; fg={fg:?}, bg={bg:?})"
    );
    assert_text_contrast(screen, "█", 3.0, &format!("{mode} progress fill"));
    assert_text_contrast(screen, "░", 3.0, &format!("{mode} progress track"));
    assert_text_contrast(screen, "[-]", 3.0, &format!("{mode} stepper dec"));
    assert_text_contrast(screen, "[+]", 3.0, &format!("{mode} stepper inc"));
    assert_text_contrast(screen, "Day", 4.5, &format!("{mode} segmented Day"));
    assert_text_contrast(screen, "Week", 4.5, &format!("{mode} segmented Week"));
}

#[test]
fn real_pty_m3a_dark_light_contrast_uniform_pill_sgr_mouse_and_cjk() {
    let cols = 88u16;
    let rows = 26u16;
    let (mut master, slave) = open_pty(cols, rows).expect("openpty");
    let _child = spawn_demo_in_pty(slave);

    let mut parser = vt100::Parser::new(
        core::num::NonZeroU16::new(rows).expect("rows > 0"),
        core::num::NonZeroU16::new(cols).expect("cols > 0"),
        0,
    );
    let mut raw_log = Vec::new();

    let saw_probe = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |_, raw| {
        raw.windows(3).any(|w| w == b"\x1b[c")
    });
    assert!(saw_probe, "expected DA1 probe");
    master
        .write_all(b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c")
        .expect("write probe reply");
    master.flush().expect("flush probe reply");

    let saw_dark = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(5), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Dark)")
            && text.contains("Type note...")
            && text.contains("Month")
            && text.contains("[-]")
            && text.contains("Esc: Quit")
    });
    assert!(saw_dark, "expected initial Dark screen:\n{}", parser.screen().contents());

    // 1. Dark mode: check additive border+padding on TextInput (`│ Type note...`) & all M3a contrast.
    assert!(
        parser.screen().contents().contains("│ Type note..."),
        "TextInput border + padding_x(8.0) must leave 1 space inside border:\n{}",
        parser.screen().contents()
    );
    assert_m3a_controls_contrast(parser.screen(), "Dark");

    // 2. Focus SegmentedControl (6 Tabs: Inc -> Reset -> Alerts -> DarkMode -> TextInput -> Segmented)
    //    and verify NO REVERSE cutout inside the active pill and uniform bg across padding + label!
    master.write_all(b"\t\t\t\t\t\t").expect("tab to SegmentedControl");
    master.flush().expect("flush tabs");
    let saw_seg_focus = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        find_text_pos(p.screen(), "Day").is_some_and(|(r, c)| {
            p.screen().cell(r, c).is_some_and(|cell| cell.underline())
        })
    });
    assert!(saw_seg_focus, "expected focused SegmentedControl underline on 'Day'");
    let (seg_row, day_col) = find_text_pos(parser.screen(), "Day").expect("Day pos");
    let day_cell = parser.screen().cell(seg_row, day_col).expect("Day cell");
    let pad_cell = parser.screen().cell(seg_row, day_col - 1).expect("left padding cell");
    assert!(!day_cell.inverse(), "focused SegmentedControl active pill must NOT use REVERSE");
    assert_eq!(
        day_cell.bgcolor(),
        pad_cell.bgcolor(),
        "focused SegmentedControl label and padding must share one uniform pill bg"
    );
    assert_text_contrast(parser.screen(), "Day", 4.5, "Dark focused SegmentedControl Day");

    // 3. Toggle to Light mode via SGR 1006 mouse click on `(─●) Dark Mode` and re-verify ALL
    //    Light-mode M3a contrasts (Slider track, Progress fill/track, Stepper, SegmentedControl)!
    let (sw_row, sw_col) = find_text_pos(parser.screen(), "Dark Mode").expect("Dark Mode pos");
    send_sgr_click(&mut master, sw_col, sw_row);
    let saw_light = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Native View TUI (Light)")
    });
    assert!(saw_light, "expected Light mode after clicking Dark Mode switch:\n{}", parser.screen().contents());
    assert_m3a_controls_contrast(parser.screen(), "Light");

    // 4. SGR 1006 mouse click on `Month` in SegmentedControl -> `Mode: month`.
    let (m_row, m_col) = find_text_pos(parser.screen(), "Month").expect("Month pos");
    send_sgr_click(&mut master, m_col + 1, m_row);
    let saw_month = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Mode: month")
    });
    assert!(saw_month, "expected Mode: month after SGR click:\n{}", parser.screen().contents());

    // 5. SGR 1006 mouse clicks on Slider left edge (col 0) -> 0%, right edge (col 15) -> 100%,
    //    plus drag back to middle!
    let (sl_row, sl_start) = find_text_pos(parser.screen(), "━").expect("slider start");
    let sl_end = sl_start + 15; // demo Slider width = 16 cells
    send_sgr_click(&mut master, sl_start, sl_row);
    let saw_0 = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Lvl: 0%")
    });
    assert!(saw_0, "clicking Slider cell 0 must reach exact 0%:\n{}", parser.screen().contents());

    send_sgr_click(&mut master, sl_end, sl_row);
    let saw_100 = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Lvl: 100%")
    });
    assert!(saw_100, "clicking Slider cell w-1 must reach exact 100%:\n{}", parser.screen().contents());

    send_sgr_drag(&mut master, sl_end, sl_row, sl_start + 7, sl_row);
    let saw_mid = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Lvl: 50%")
    });
    assert!(saw_mid, "dragging Slider to center must update Lvl: 50%:\n{}", parser.screen().contents());

    // 6. SGR 1006 mouse clicks on Stepper `[+]` -> Qty: 3, `[-]` -> Qty: 2.
    let (st_row, plus_col) = find_text_pos(parser.screen(), "[+]").expect("stepper [+]");
    let (_, minus_col) = find_text_pos(parser.screen(), "[-]").expect("stepper [-]");
    send_sgr_click(&mut master, plus_col + 1, st_row);
    let saw_q3 = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Qty: 3")
    });
    assert!(saw_q3, "clicking Stepper [+] must reach Qty: 3:\n{}", parser.screen().contents());
    send_sgr_click(&mut master, minus_col + 1, st_row);
    let saw_q2 = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Qty: 2")
    });
    assert!(saw_q2, "clicking Stepper [-] must return to Qty: 2:\n{}", parser.screen().contents());

    // 7. Click TextInput, type wide CJK + long ASCII to verify CJK rendering & horizontal scroll.
    let (ti_row, ti_col) = find_text_pos(parser.screen(), "Type note...").expect("TextInput pos");
    send_sgr_click(&mut master, ti_col, ti_row);
    let saw_ti_cur = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        !p.screen().hide_cursor()
    });
    assert!(saw_ti_cur, "clicking TextInput must focus it with visible hardware cursor");
    master
        .write_all("世界0123456789abcdefghij".as_bytes())
        .expect("type CJK + long text");
    master.flush().expect("flush CJK text");
    let saw_scrolled = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("abcdefghij")
    });
    assert!(
        saw_scrolled,
        "expected horizontally scrolled tail 'abcdefghij' in TextInput:\n{}",
        parser.screen().contents()
    );

    // Exit cleanly via Escape.
    master.write_all(b"\x1b").expect("write Escape");
    master.flush().expect("flush Escape");
}
