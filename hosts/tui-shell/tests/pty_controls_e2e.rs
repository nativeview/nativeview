//! Live Unix PTY verification of M3a controls: Dark & Light SGR contrast, uniform focused
//! `SegmentedControl` pill (zero `REVERSE` cutout), SGR 1006 mouse clicks/drags reaching exact
//! Slider 0%/100% endpoints, Stepper/Segmented clicks, and CJK/horizontal-scroll `TextInput`.

#![cfg(unix)]

mod common;

use std::time::Duration;

use common::{assert_text_contrast, find_text_pos, PtySession};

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
    let prog_pos = find_text_pos(screen, "━─");
    assert!(
        prog_pos.is_some(),
        "{mode}: progress fill+track transition '━─' not found:\n{}",
        screen.contents()
    );
    let (pr_r, pr_c) = prog_pos.expect("checked above");
    for (col, label) in [(pr_c, "progress fill"), (pr_c + 1, "progress track")] {
        let cell = screen.cell(pr_r, col).expect("progress cell");
        let fg = match cell.fgcolor() {
            vt100::Color::Rgb(r, g, b) => Some((r, g, b)),
            _ => None,
        };
        let bg = match cell.bgcolor() {
            vt100::Color::Rgb(r, g, b) => Some((r, g, b)),
            _ => None,
        };
        assert!(
            fg.is_some() && bg.is_some(),
            "{mode} {label}: expected RGB fg/bg, got {:?}/{:?}",
            cell.fgcolor(),
            cell.bgcolor()
        );
        let (fg, bg) = (fg.expect("checked"), bg.expect("checked"));
        let ratio = common::wcag_contrast(fg, bg);
        assert!(
            ratio >= 3.0,
            "{mode} {label} contrast too low ({ratio:.2}:1 < 3.0:1; fg={fg:?}, bg={bg:?})"
        );
    }
    assert_text_contrast(screen, "[-]", 3.0, &format!("{mode} stepper dec"));
    assert_text_contrast(screen, "[+]", 3.0, &format!("{mode} stepper inc"));
    assert_text_contrast(screen, "Day", 4.5, &format!("{mode} segmented Day"));
    assert_text_contrast(screen, "Week", 4.5, &format!("{mode} segmented Week"));
}

#[test]
fn real_pty_m3a_dark_light_contrast_uniform_pill_sgr_mouse_and_cjk() {
    let mut pty = PtySession::spawn_demo(88, 26);
    pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
    );

    let saw_dark = pty.pump_until(Duration::from_secs(5), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Dark)")
            && text.contains("Type note...")
            && text.contains("Month")
            && text.contains("[-]")
            && text.contains("Esc: Quit")
    });
    assert!(saw_dark, "expected initial Dark screen:\n{}", pty.parser.screen().contents());

    // 1. Dark mode: check additive border+padding on TextInput (`│ Type note...`) & all M3a contrast.
    assert!(
        pty.parser.screen().contents().contains("│ Type note..."),
        "TextInput border + padding_x(8.0) must leave 1 space inside border:\n{}",
        pty.parser.screen().contents()
    );
    assert_m3a_controls_contrast(pty.parser.screen(), "Dark");

    // 2. Focus SegmentedControl (6 Tabs: Inc -> Reset -> Alerts -> DarkMode -> TextInput -> Segmented)
    //    and verify NO REVERSE cutout inside the active pill and uniform bg across padding + label!
    pty.write_bytes(b"\t\t\t\t\t\t");
    let saw_seg_focus = pty.pump_until(Duration::from_secs(3), |p, _| {
        find_text_pos(p.screen(), "Day").is_some_and(|(r, c)| {
            p.screen().cell(r, c).is_some_and(|cell| cell.underline())
        })
    });
    assert!(saw_seg_focus, "expected focused SegmentedControl underline on 'Day'");
    let (seg_row, day_col) = find_text_pos(pty.parser.screen(), "Day").expect("Day pos");
    let day_cell = pty.parser.screen().cell(seg_row, day_col).expect("Day cell");
    let pad_cell = pty.parser.screen().cell(seg_row, day_col - 1).expect("left padding cell");
    assert!(!day_cell.inverse(), "focused SegmentedControl active pill must NOT use REVERSE");
    assert_eq!(
        day_cell.bgcolor(),
        pad_cell.bgcolor(),
        "focused SegmentedControl label and padding must share one uniform pill bg"
    );
    assert_text_contrast(pty.parser.screen(), "Day", 4.5, "Dark focused SegmentedControl Day");

    // 3. Toggle to Light mode via SGR 1006 mouse click on `(─●) Dark Mode` and re-verify ALL
    //    Light-mode M3a contrasts (Slider track, Progress fill/track, Stepper, SegmentedControl)!
    let (sw_row, sw_col) = find_text_pos(pty.parser.screen(), "Dark Mode").expect("Dark Mode pos");
    pty.send_sgr_click(sw_col, sw_row);
    let saw_light = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Native View TUI (Light)")
    });
    assert!(
        saw_light,
        "expected Light mode after clicking Dark Mode switch:\n{}",
        pty.parser.screen().contents()
    );
    assert_m3a_controls_contrast(pty.parser.screen(), "Light");

    // 4. SGR 1006 mouse click on `Month` in SegmentedControl -> `Mode: month`.
    let (m_row, m_col) = find_text_pos(pty.parser.screen(), "Month").expect("Month pos");
    pty.send_sgr_click(m_col + 1, m_row);
    let saw_month = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Mode: month")
    });
    assert!(saw_month, "expected Mode: month after SGR click:\n{}", pty.parser.screen().contents());

    // 5. SGR 1006 mouse clicks on Slider left edge (col 0) -> 0%, right edge (col 15) -> 100%,
    //    plus drag back to middle!
    let (sl_row, sl_start) = find_text_pos(pty.parser.screen(), "━").expect("slider start");
    let sl_end = sl_start + 15; // demo Slider width = 16 cells
    pty.send_sgr_click(sl_start, sl_row);
    let saw_0 = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Lvl: 0%")
    });
    assert!(saw_0, "clicking Slider cell 0 must reach exact 0%:\n{}", pty.parser.screen().contents());

    pty.send_sgr_click(sl_end, sl_row);
    let saw_100 = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Lvl: 100%")
    });
    assert!(
        saw_100,
        "clicking Slider cell w-1 must reach exact 100%:\n{}",
        pty.parser.screen().contents()
    );

    pty.send_sgr_drag(sl_end, sl_row, sl_start + 7, sl_row);
    let saw_mid = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Lvl: 50%")
    });
    assert!(
        saw_mid,
        "dragging Slider to center must update Lvl: 50%:\n{}",
        pty.parser.screen().contents()
    );

    // 6. SGR 1006 mouse clicks on Stepper `[+]` -> Qty: 3, `[-]` -> Qty: 2.
    let (st_row, plus_col) = find_text_pos(pty.parser.screen(), "[+]").expect("stepper [+]");
    let (_, minus_col) = find_text_pos(pty.parser.screen(), "[-]").expect("stepper [-]");
    pty.send_sgr_click(plus_col + 1, st_row);
    let saw_q3 = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Qty: 3")
    });
    assert!(saw_q3, "clicking Stepper [+] must reach Qty: 3:\n{}", pty.parser.screen().contents());
    pty.send_sgr_click(minus_col + 1, st_row);
    let saw_q2 = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Qty: 2")
    });
    assert!(saw_q2, "clicking Stepper [-] must return to Qty: 2:\n{}", pty.parser.screen().contents());

    // 7. Click TextInput, type wide CJK + long ASCII to verify CJK rendering & horizontal scroll.
    let (ti_row, ti_col) = find_text_pos(pty.parser.screen(), "Type note...").expect("TextInput pos");
    pty.send_sgr_click(ti_col, ti_row);
    let saw_ti_cur = pty.pump_until(Duration::from_secs(3), |p, _| !p.screen().hide_cursor());
    assert!(saw_ti_cur, "clicking TextInput must focus it with visible hardware cursor");
    pty.write_bytes("世界0123456789abcdefghij".as_bytes());
    let saw_scrolled = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("abcdefghij")
    });
    assert!(
        saw_scrolled,
        "expected horizontally scrolled tail 'abcdefghij' in TextInput:\n{}",
        pty.parser.screen().contents()
    );

    // Exit cleanly via Escape and verify exit code 0 + teardown.
    let teardown = pty.wait_clean_exit(b"\x1b");
    assert!(
        teardown.windows(8).any(|w| w == b"\x1b[?1049l"),
        "expected alt-screen leave sequence \\x1b[?1049l on teardown"
    );
}
