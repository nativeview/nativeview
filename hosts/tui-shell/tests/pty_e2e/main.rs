//! Real Unix PTY end-to-end tests spawning the compiled `nativeview-tui-shell --demo` binary
//! inside a real kernel PTY (`libc::openpty`) and parsing its live ANSI stream through
//! `vt100::Parser`.

#![cfg(unix)]

#[path = "../common/mod.rs"]
mod common;
mod lifecycle;

use std::time::{Duration, Instant};

use common::{assert_text_contrast, PtySession};

#[test]
fn real_pty_demo_renders_focuses_activates_scrolls_resizes_and_restores_cleanly() {
    let mut pty = PtySession::spawn_demo(88, 26);

    // 1. Wait for startup probe (DA1 query `\x1b[c`) and answer with realistic terminal replies.
    pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[?1u\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
    );

    // 2. Verify initial rendered screen + dark-mode ANSI contrast in vt100.
    let saw_initial = pty.pump_until(Duration::from_secs(5), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Dark)  Count: 0")
            && text.contains("Increment")
            && text.contains("[ ] Alerts")
            && text.contains("(─●) Dark Mode")
            && text.contains("Type note...")
            && text.contains("Day")
            && text.contains("Week")
            && text.contains("Month")
            && text.contains("[-]")
            && text.contains("[+]")
            && text.contains("Row 01")
            && text.contains("Esc: Quit")
    });
    assert!(
        saw_initial,
        "initial screen missing expected demo content:\n{}",
        pty.parser.screen().contents()
    );
    let initial = pty.parser.screen().contents();
    assert!(initial.contains('╭'), "expected rounded box border:\n{initial}");
    assert!(initial.contains('┃'), "expected overlay scrollbar thumb:\n{initial}");
    assert!(
        pty.raw_log.windows(8).any(|w| w == b"\x1b[?2026h"),
        "expected DEC mode 2026 synchronized output framing"
    );
    assert!(
        pty.raw_log.windows(8).any(|w| w == b"\x1b[?2031h"),
        "expected DEC mode 2031 enable \\x1b[?2031h on startup"
    );
    assert!(
        pty.raw_log.windows(7).any(|w| w == b"\x1b[?996n"),
        "expected DEC mode 2031 DSR query \\x1b[?996n in startup probe"
    );
    assert_text_contrast(pty.parser.screen(), "Row 01", 4.5, "dark scroll row");
    assert_text_contrast(pty.parser.screen(), "Esc: Quit", 4.5, "dark footer");

    // 3. Send Tab onto Increment and verify visible focus styling change before Enter.
    pty.send_and_wait_frame(b"\t");
    pty.write_bytes(b"\r");
    let saw_increment = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Count: 1")
    });
    assert!(
        saw_increment,
        "expected Count: 1 after Tab + Enter:\n{}",
        pty.parser.screen().contents()
    );

    // 3b. Tab twice (past Reset onto Alerts NativeCheckbox) + Space -> `[✓] Alerts`.
    pty.send_and_wait_frame(b"\t");
    pty.send_and_wait_frame(b"\t");
    pty.write_bytes(b" ");
    let saw_checkbox = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("[✓] Alerts")
    });
    assert!(
        saw_checkbox,
        "expected `[✓] Alerts`:\n{}",
        pty.parser.screen().contents()
    );

    // 3c. Tab once onto Dark Mode NativeSwitch + Space -> `(○─) Dark Mode` + Light contrast check.
    pty.send_and_wait_frame(b"\t");
    pty.write_bytes(b" ");
    let saw_toggle = pty.pump_until(Duration::from_secs(3), |p, _| {
        let text = p.screen().contents();
        text.contains("(○─) Dark Mode") && text.contains("Native View TUI (Light)")
    });
    assert!(
        saw_toggle,
        "expected Light theme:\n{}",
        pty.parser.screen().contents()
    );
    assert_text_contrast(pty.parser.screen(), "Row 01", 4.5, "light scroll row");
    assert_text_contrast(pty.parser.screen(), "Esc: Quit", 4.5, "light footer");

    // 3d. Tab onto TextInput -> verify hardware cursor visible, type, backspace, arrow+edit, paste.
    pty.write_bytes(b"\t");
    let saw_cursor = pty.pump_until(Duration::from_secs(3), |p, _| !p.screen().hide_cursor());
    assert!(
        saw_cursor,
        "expected visible hardware cursor when TextInput is focused:\n{}",
        pty.parser.screen().contents()
    );
    let (caret_row0, caret_col0) = pty.parser.screen().cursor_position();

    // Type "hi!" then Backspace -> "hi", then ArrowLeft + 'X' -> "hXi", then End + bracketed paste " ok" -> "hXi ok".
    pty.write_bytes(b"hi!\x7f\x1b[DX\x1b[F\x1b[200~ ok\x1b[201~");
    let saw_edited = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("hXi ok")
    });
    assert!(
        saw_edited,
        "expected 'hXi ok' in TextInput after typing, backspace, arrow, and paste:\n{}",
        pty.parser.screen().contents()
    );
    let (caret_row1, caret_col1) = pty.parser.screen().cursor_position();
    assert_eq!(caret_row1, caret_row0, "single-line caret must remain on the same row");
    assert_eq!(
        caret_col1,
        caret_col0 + 6,
        "hardware cursor must advance 6 cells for 'hXi ok' (was {caret_col0}, now {caret_col1})"
    );

    // 3e. Tab onto NativeSegmentedControl -> hardware cursor hides, ArrowRight moves Day -> Week.
    pty.write_bytes(b"\t");
    assert!(
        pty.pump_until(Duration::from_secs(3), |p, _| p.screen().hide_cursor()),
        "expected hardware cursor to hide after blurring TextInput:\n{}",
        pty.parser.screen().contents()
    );
    pty.write_bytes(b"\x1b[C");
    let saw_seg = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Mode: week") && p.screen().hide_cursor()
    });
    assert!(
        saw_seg,
        "expected Mode: week and hidden hardware cursor after blurring TextInput:\n{}",
        pty.parser.screen().contents()
    );

    // 3f. Tab onto NativeSlider -> ArrowRight bumps 50% -> 60% (updating Progress bar too).
    pty.send_and_wait_frame(b"\t");
    pty.write_bytes(b"\x1b[C");
    let saw_slider = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Lvl: 60%")
    });
    assert!(
        saw_slider,
        "expected Lvl: 60% after Slider ArrowRight:\n{}",
        pty.parser.screen().contents()
    );

    // 3g. Tab onto NativeStepper -> '+' and ArrowUp bump Qty: 2 -> 4.
    pty.send_and_wait_frame(b"\t");
    pty.write_bytes(b"+\x1b[A");
    let saw_stepper = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Qty: 4")
    });
    assert!(
        saw_stepper,
        "expected Qty: 4 after Stepper '+' and ArrowUp:\n{}",
        pty.parser.screen().contents()
    );

    // 4. Send PageDown (`\x1b[6~`) to scroll the list container -> later rows appear.
    pty.write_bytes(b"\x1b[6~");
    let saw_scroll = pty.pump_until(Duration::from_secs(3), |p, _| {
        let text = p.screen().contents();
        text.contains("Row 12") || text.contains("Row 13") || text.contains("Row 14")
    });
    assert!(
        saw_scroll,
        "expected scrolled rows after PageDown:\n{}",
        pty.parser.screen().contents()
    );

    // 4b. Live SIGWINCH resize (`88x26` -> `104x30`) must repaint a wider box border (> 88 cols).
    pty.resize(104, 30);
    let saw_resize = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().lines().any(|line| {
            line.contains('╭') && line.chars().filter(|&c| c == '─').count() >= 90
        })
    });
    assert!(
        saw_resize,
        "expected wider border after SIGWINCH resize to 104x30:\n{}",
        pty.parser.screen().contents()
    );

    // 5. Send bare Escape (`\x1b`) and verify clean exit + full terminal restoration incl. Kitty pop.
    let teardown = pty.wait_clean_exit(b"\x1b");
    assert!(
        teardown.windows(4).any(|w| w == b"\x1b[<u"),
        "expected Kitty keyboard pop \\x1b[<u on teardown"
    );
    assert!(
        teardown.windows(8).any(|w| w == b"\x1b[?2031l"),
        "expected DEC mode 2031 disable \\x1b[?2031l on teardown"
    );
    assert!(
        teardown.windows(8).any(|w| w == b"\x1b[?1049l"),
        "expected alt-screen leave sequence \\x1b[?1049l on teardown"
    );
    assert!(
        teardown.windows(6).any(|w| w == b"\x1b[?25h"),
        "expected cursor show sequence \\x1b[?25h on teardown"
    );
}

#[test]
fn real_pty_retina_csi_16t_and_eof_exit_cleanly_without_spin() {
    let mut pty = PtySession::spawn_demo(88, 26);

    // macOS Retina 2x physical cell pixels: `18×36` (`CSI 6;36;18t`).
    pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[?1u\x1b[6;36;18t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
    );

    let saw_retina = pty.pump_until(Duration::from_secs(5), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Dark)  Count: 0")
            && text.contains("Increment")
            && text.contains("Row 01")
            && text.contains("Row 05")
            && text.contains("Esc: Quit")
    });
    assert!(
        saw_retina,
        "Retina CSI 16t (18x36) broke U1 layout:\n{}",
        pty.parser.screen().contents()
    );

    // Close PTY master to simulate terminal hangup/EOF: child must exit cleanly instead of spinning.
    let PtySession { master, mut child, .. } = pty;
    drop(master);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut exited = None;
    while Instant::now() < deadline {
        if let Some(status) = child.0.try_wait().expect("try_wait") {
            exited = Some(status);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let status = exited.expect("child hung/spun instead of exiting on PTY EOF");
    assert!(status.success(), "expected clean exit 0 on PTY EOF, got {status:?}");
}

#[test]
fn real_pty_osc52_copy_cut_paste_and_read_timeout_fallback() {
    let mut pty = PtySession::spawn_demo(88, 26);

    // Answer startup probe.
    pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
    );

    let saw_initial = pty.pump_until(Duration::from_secs(5), |p, _| {
        p.screen().contents().contains("Type note...")
    });
    assert!(
        saw_initial,
        "expected demo screen:\n{}",
        pty.parser.screen().contents()
    );

    // Tab 5 times to focus TextInput (Increment -> Reset -> Alerts -> Dark Mode -> TextInput).
    pty.write_bytes(b"\t\t\t\t\t");
    let saw_cursor = pty.pump_until(Duration::from_secs(3), |p, _| !p.screen().hide_cursor());
    assert!(saw_cursor, "expected TextInput focused with visible cursor");

    // Type "hello osc52", Select All (Ctrl+A = 0x01), Copy (Ctrl+C = 0x03).
    // Must emit ST-terminated OSC 52 and MUST NOT quit because text is selected.
    let before_copy_len = pty.raw_log.len();
    pty.write_bytes(b"hello osc52\x01\x03");
    let expected_osc52 = b"\x1b]52;c;aGVsbG8gb3NjNTI=\x1b\\";
    let saw_copy_seq = pty.pump_until(Duration::from_secs(3), |_, raw| {
        raw[before_copy_len..]
            .windows(expected_osc52.len())
            .any(|w| w == expected_osc52)
    });
    assert!(
        saw_copy_seq,
        "expected OSC 52 write sequence for 'hello osc52', raw tail: {:?}",
        String::from_utf8_lossy(&pty.raw_log[before_copy_len..])
    );
    assert!(
        pty.child.0.try_wait().expect("try_wait").is_none(),
        "Ctrl+C with active TextInput selection must copy rather than quit"
    );

    // Cut (Ctrl+X = 0x18) removes the selection and re-emits OSC 52 bytes on the wire.
    let before_cut_len = pty.raw_log.len();
    pty.write_bytes(b"\x18");
    let saw_cleared_and_cut_osc52 = pty.pump_until(Duration::from_secs(3), |p, raw| {
        p.screen().contents().contains("Type note...")
            && raw[before_cut_len..]
                .windows(expected_osc52.len())
                .any(|w| w == expected_osc52)
    });
    assert!(
        saw_cleared_and_cut_osc52,
        "expected TextInput cleared and OSC 52 re-emitted after Ctrl+X:\n{}",
        pty.parser.screen().contents()
    );

    // Paste (Ctrl+V = 0x16): shell emits OSC 52 query `\x1b]52;c;?\x1b\\`.
    // Send an unrelated primary-selection (`p`) OSC 52 reply AND an interleaved user keystroke
    // (`!`) BEFORE the real clipboard (`c`) reply to prove target filtering + zero dropped input.
    let before_query_len = pty.raw_log.len();
    pty.write_bytes(b"\x16");
    let query_seq = b"\x1b]52;c;?\x1b\\";
    let saw_query = pty.pump_until(Duration::from_secs(2), |_, raw| {
        raw[before_query_len..]
            .windows(query_seq.len())
            .any(|w| w == query_seq)
    });
    assert!(saw_query, "expected OSC 52 read query on Ctrl+V");
    pty.write_bytes(b"\x1b]52;p;d3Jvbmc=\x1b\\!\x1b]52;c;ZnJvbSB0ZXJtaW5hbA==\x1b\\");

    let saw_pasted = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("from terminal!")
    });
    assert!(
        saw_pasted,
        "expected 'from terminal!' (OSC 52 clipboard reply + interleaved '!', ignoring primary 'wrong'):\n{}",
        pty.parser.screen().contents()
    );

    // Ctrl+Shift+C (Kitty CSI 99:67;6u) must NOT exit the shell even with no selection.
    pty.write_bytes(b"\x1b[99:67;6u");
    let _ = pty.pump_until(Duration::from_millis(120), |_, _| false);
    assert!(
        pty.child.0.try_wait().expect("try_wait").is_none(),
        "Ctrl+Shift+C must not exit the shell"
    );

    // Clear text and trigger Ctrl+V again WITHOUT answering OSC 52 query -> bounded timeout falls
    // back to cached "from terminal" cleanly without hanging.
    pty.write_bytes(b"\x01\x7f");
    let saw_empty = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Type note...")
    });
    assert!(saw_empty, "expected cleared TextInput before fallback paste");

    pty.write_bytes(b"\x16");
    let saw_fallback = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("from terminal")
    });
    assert!(
        saw_fallback,
        "expected local fallback paste after OSC 52 read timeout:\n{}",
        pty.parser.screen().contents()
    );

    // Now Ctrl+C with NO selection in TextInput must exit cleanly.
    let _ = pty.wait_clean_exit(b"\x03");
}

#[test]
fn real_pty_osc11_light_startup_and_mode_2031_live_dark_light_switching() {
    let mut pty = PtySession::spawn_demo(88, 26);

    // 1. Wait for startup probe (including mode 2031 enable + OSC 11 + DA1) and answer with a
    //    LIGHT OSC 11 terminal background (`#f8fafc`).
    pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[6;16;8t\x1b]11;rgb:f8f8/fafa/fcfc\x1b\\\x1b[?62;4;22c",
    );
    assert!(
        pty.raw_log.windows(8).any(|w| w == b"\x1b[?2031h"),
        "expected DEC mode 2031 enable \\x1b[?2031h on startup"
    );
    assert!(
        pty.raw_log.windows(7).any(|w| w == b"\x1b[?996n"),
        "expected DEC mode 2031 DSR query \\x1b[?996n in startup probe"
    );

    // 2. Demo must boot directly into Light mode derived from OSC 11 luminance!
    let saw_light = pty.pump_until(Duration::from_secs(5), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Light)")
            && text.contains("(○─) Dark Mode")
            && text.contains("Row 01")
            && text.contains("Esc: Quit")
    });
    assert!(
        saw_light,
        "expected Light initial mode from OSC 11 background:\n{}",
        pty.parser.screen().contents()
    );
    assert_text_contrast(pty.parser.screen(), "Row 01", 4.5, "osc11 initial light row");

    // 3. Push unsolicited DEC mode 2031 DARK notification (`CSI ? 997 ; 1 n`) live -> zero-restart
    //    switch to Dark mode + fresh OSC 11 background re-query (`\x1b]11;?\x1b\\`).
    let before_dark_len = pty.raw_log.len();
    pty.write_bytes(b"\x1b[?997;1n");
    let saw_dark = pty.pump_until(Duration::from_secs(3), |p, raw| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Dark)")
            && text.contains("(─●) Dark Mode")
            && text.contains("Row 01")
            && text.contains("Esc: Quit")
            && raw[before_dark_len..]
                .windows(8)
                .any(|w| w == b"\x1b]11;?\x1b\\")
    });
    assert!(
        saw_dark,
        "expected live Dark switch + OSC 11 re-query on CSI ? 997 ; 1 n:\n{}",
        pty.parser.screen().contents()
    );
    assert_text_contrast(pty.parser.screen(), "Row 01", 4.5, "mode-2031 live dark row");

    // 3b. A late LIGHT OSC 11 reply must NOT clobber the authoritative DEC mode 2031 Dark polarity.
    pty.write_bytes(b"\x1b]11;rgb:f8f8/fafa/fcfc\x1b\\");
    let _ = pty.pump_until(Duration::from_millis(120), |_, _| false);
    assert!(
        pty.parser.screen().contents().contains("Native View TUI (Dark)"),
        "late OSC 11 must not clobber authoritative DEC mode 2031 Dark polarity:\n{}",
        pty.parser.screen().contents()
    );

    // 4. Push unsolicited DEC mode 2031 LIGHT notification (`CSI ? 997 ; 2 n`) live -> back to Light.
    pty.write_bytes(b"\x1b[?997;2n");
    let saw_light_again = pty.pump_until(Duration::from_secs(3), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Light)")
            && text.contains("(○─) Dark Mode")
            && text.contains("Row 01")
            && text.contains("Esc: Quit")
    });
    assert!(
        saw_light_again,
        "expected live Light switch on CSI ? 997 ; 2 n:\n{}",
        pty.parser.screen().contents()
    );

    // 5. Exit cleanly with Escape and verify `CSI ? 2031 l` is emitted in the RAII teardown.
    let teardown = pty.wait_clean_exit(b"\x1b");
    assert!(
        teardown.windows(8).any(|w| w == b"\x1b[?2031l"),
        "expected DEC mode 2031 disable \\x1b[?2031l on RAII teardown"
    );
}

#[test]
fn real_pty_startup_mode_2031_takes_precedence_over_conflicting_osc11() {
    let mut pty = PtySession::spawn_demo(88, 26);

    // Answer startup probe with LIGHT OSC 11 (`#f8fafc`) AND explicit DARK mode-2031 (`CSI ? 997 ; 1 n`).
    // Mode 2031 must win over OSC 11 luminance.
    pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[6;16;8t\x1b]11;rgb:f8f8/fafa/fcfc\x1b\\\x1b[?997;1n\x1b[?62;4;22c",
    );
    assert!(
        pty.raw_log.windows(7).any(|w| w == b"\x1b[?996n"),
        "expected CSI ? 996 n in startup probe"
    );

    let saw_dark = pty.pump_until(Duration::from_secs(5), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Dark)") && text.contains("(─●) Dark Mode")
    });
    assert!(
        saw_dark,
        "explicit startup DEC mode 2031 Dark must take precedence over Light OSC 11:\n{}",
        pty.parser.screen().contents()
    );

    let _ = pty.wait_clean_exit(b"\x1b");
}
