//! Real Unix PTY end-to-end tests spawning the compiled `nativeview-tui-shell --demo` binary
//! inside a real kernel PTY (`libc::openpty`) and parsing its live ANSI stream through
//! `vt100::Parser`.

#![cfg(unix)]

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn open_pty(cols: u16, rows: u16) -> io::Result<(File, OwnedFd)> {
    let mut master: RawFd = -1;
    let mut slave: RawFd = -1;
    let mut ws = libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: cols.saturating_mul(8),
        ws_ypixel: rows.saturating_mul(16),
    };
    // SAFETY: `libc::openpty` writes two valid file descriptors when returning 0.
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            &mut ws,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `master` and `slave` are valid open fds returned by `openpty`.
    // Set `FD_CLOEXEC` on both so parallel tests spawning sibling children never leak `master`
    // into another child process (which would prevent EOF/POLLHUP when this test drops `master`).
    unsafe {
        let _ = libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
        let _ = libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC);
        let flags = libc::fcntl(master, libc::F_GETFL);
        if flags >= 0 {
            let _ = libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        Ok((File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)))
    }
}

fn resize_pty(master: &File, cols: u16, rows: u16) -> io::Result<()> {
    let ws = libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: cols.saturating_mul(8),
        ws_ypixel: rows.saturating_mul(16),
    };
    // SAFETY: `TIOCSWINSZ` updates the PTY window size and sends `SIGWINCH` to its foreground group.
    let rc = unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &ws) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

struct ChildGuard(std::process::Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn_demo_in_pty(slave: OwnedFd) -> ChildGuard {
    use std::os::unix::process::CommandExt;
    let slave_in = slave.try_clone().expect("clone slave stdin");
    let slave_out = slave.try_clone().expect("clone slave stdout");
    let slave_err = slave;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_nativeview-tui-shell"));
    cmd.arg("--demo")
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .stdin(Stdio::from(slave_in))
        .stdout(Stdio::from(slave_out))
        .stderr(Stdio::from(slave_err));
    // SAFETY: `setsid` and `ioctl(0, TIOCSCTTY, 0)` are async-signal-safe and attach the child
    // to its own PTY session so kernel `TIOCSWINSZ` delivers real `SIGWINCH` to the child.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            if libc::ioctl(libc::STDIN_FILENO, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    ChildGuard(cmd.spawn().expect("spawn nativeview-tui-shell"))
}

fn pump_until<F>(
    master: &mut File,
    parser: &mut vt100::Parser,
    raw_log: &mut Vec<u8>,
    timeout: Duration,
    mut pred: F,
) -> bool
where
    F: FnMut(&vt100::Parser, &[u8]) -> bool,
{
    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 4096];
    while Instant::now() < deadline {
        match master.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw_log.extend_from_slice(&buf[..n]);
                parser.process(&buf[..n]);
                if pred(parser, raw_log) {
                    return true;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if pred(parser, raw_log) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break,
        }
    }
    pred(parser, raw_log)
}

fn srgb_lum(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn wcag_contrast(fg: (u8, u8, u8), bg: (u8, u8, u8)) -> f64 {
    let l1 = 0.2126 * srgb_lum(fg.0) + 0.7152 * srgb_lum(fg.1) + 0.0722 * srgb_lum(fg.2);
    let l2 = 0.2126 * srgb_lum(bg.0) + 0.7152 * srgb_lum(bg.1) + 0.0722 * srgb_lum(bg.2);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// Locates `needle` inside `screen` and asserts its first non-space glyph has explicit RGB fg/bg
/// with WCAG contrast ratio `>= min_ratio`.
fn assert_text_contrast(screen: &vt100::Screen, needle: &str, min_ratio: f64, label: &str) {
    let (rows, cols) = screen.size();
    let rows = rows.get();
    let cols = cols.get();
    for r in 0..rows {
        let mut line = String::with_capacity(usize::from(cols));
        for c in 0..cols {
            let cell = screen.cell(r, c).expect("in-bounds cell");
            let s = cell.contents();
            if s.is_empty() {
                line.push(' ');
            } else {
                line.push_str(s);
            }
        }
        if let Some(byte_idx) = line.find(needle) {
            let col = line[..byte_idx].chars().count() as u16;
            let cell = screen.cell(r, col).expect("needle cell");
            let fg = match cell.fgcolor() {
                vt100::Color::Rgb(r, g, b) => (r, g, b),
                other => panic!("{label}: expected RGB fg on '{needle}', got {other:?}"),
            };
            let bg = match cell.bgcolor() {
                vt100::Color::Rgb(r, g, b) => (r, g, b),
                other => panic!("{label}: expected RGB bg on '{needle}', got {other:?}"),
            };
            let ratio = wcag_contrast(fg, bg);
            assert!(
                ratio >= min_ratio,
                "{label}: contrast on '{needle}' too low ({ratio:.2}:1 < {min_ratio:.1}:1; fg={fg:?}, bg={bg:?})"
            );
            return;
        }
    }
    panic!("{label}: '{needle}' not found in screen:\n{}", screen.contents());
}

#[test]
fn real_pty_demo_renders_focuses_activates_scrolls_resizes_and_restores_cleanly() {
    let cols = 88u16;
    let rows = 26u16;
    let (mut master, slave) = open_pty(cols, rows).expect("openpty");
    let mut child = spawn_demo_in_pty(slave);

    let mut parser = vt100::Parser::new(
        core::num::NonZeroU16::new(rows).expect("rows > 0"),
        core::num::NonZeroU16::new(cols).expect("cols > 0"),
        0,
    );
    let mut raw_log = Vec::new();

    // 1. Wait for startup probe (DA1 query `\x1b[c`) and answer with realistic terminal replies.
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

    // 2. Verify initial rendered screen + dark-mode ANSI contrast in vt100.
    let saw_initial = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(5), |p, _| {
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
        parser.screen().contents()
    );
    let initial = parser.screen().contents();
    assert!(initial.contains('╭'), "expected rounded box border:\n{initial}");
    assert!(initial.contains('┃'), "expected overlay scrollbar thumb:\n{initial}");
    assert!(
        raw_log.windows(8).any(|w| w == b"\x1b[?2026h"),
        "expected DEC mode 2026 synchronized output framing"
    );
    assert!(
        raw_log.windows(8).any(|w| w == b"\x1b[?2031h"),
        "expected DEC mode 2031 enable \\x1b[?2031h on startup"
    );
    assert_text_contrast(parser.screen(), "Row 01", 4.5, "dark scroll row");
    assert_text_contrast(parser.screen(), "Esc: Quit", 4.5, "dark footer");

    // 3. Send Tab onto Increment and verify visible focus styling change before Enter.
    let pre_tab_raw_len = raw_log.len();
    master.write_all(b"\t").expect("write Tab");
    master.flush().expect("flush Tab");
    let saw_focus_paint = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(2), |_, raw| {
        raw.len() > pre_tab_raw_len
    });
    assert!(saw_focus_paint, "expected focus repaint after Tab onto Increment");

    master.write_all(b"\r").expect("write Enter");
    master.flush().expect("flush Enter");
    let saw_increment = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Count: 1")
    });
    assert!(
        saw_increment,
        "expected Count: 1 after Tab + Enter:\n{}",
        parser.screen().contents()
    );

    // 3b. Tab twice (past Reset onto Alerts NativeCheckbox) + Space -> `[✓] Alerts`.
    master.write_all(b"\t\t").expect("write Tab x2");
    master.flush().expect("flush Tab x2");
    std::thread::sleep(Duration::from_millis(60));
    master.write_all(b" ").expect("write Space");
    master.flush().expect("flush Space");
    let saw_checkbox = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("[✓] Alerts")
    });
    assert!(saw_checkbox, "expected `[✓] Alerts`:\n{}", parser.screen().contents());

    // 3c. Tab once onto Dark Mode NativeSwitch + Space -> `(○─) Dark Mode` + Light contrast check.
    master.write_all(b"\t").expect("write Tab");
    master.flush().expect("flush Tab");
    std::thread::sleep(Duration::from_millis(60));
    master.write_all(b" ").expect("write Space");
    master.flush().expect("flush Space");
    let saw_toggle = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        let text = p.screen().contents();
        text.contains("(○─) Dark Mode") && text.contains("Native View TUI (Light)")
    });
    assert!(saw_toggle, "expected Light theme:\n{}", parser.screen().contents());
    assert_text_contrast(parser.screen(), "Row 01", 4.5, "light scroll row");
    assert_text_contrast(parser.screen(), "Esc: Quit", 4.5, "light footer");

    // 3d. Tab onto TextInput -> verify hardware cursor visible, type, backspace, arrow+edit, paste.
    master.write_all(b"\t").expect("write Tab to TextInput");
    master.flush().expect("flush Tab");
    let saw_cursor = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        !p.screen().hide_cursor()
    });
    assert!(
        saw_cursor,
        "expected visible hardware cursor when TextInput is focused:\n{}",
        parser.screen().contents()
    );
    let (caret_row0, caret_col0) = parser.screen().cursor_position();

    // Type "hi!" then Backspace -> "hi", then ArrowLeft + 'X' -> "hXi", then End + bracketed paste " ok" -> "hXi ok".
    master.write_all(b"hi!\x7f\x1b[DX\x1b[F\x1b[200~ ok\x1b[201~").expect("write text edits");
    master.flush().expect("flush text edits");
    let saw_edited = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("hXi ok")
    });
    assert!(
        saw_edited,
        "expected 'hXi ok' in TextInput after typing, backspace, arrow, and paste:\n{}",
        parser.screen().contents()
    );
    let (caret_row1, caret_col1) = parser.screen().cursor_position();
    assert_eq!(caret_row1, caret_row0, "single-line caret must remain on the same row");
    assert_eq!(
        caret_col1,
        caret_col0 + 6,
        "hardware cursor must advance 6 cells for 'hXi ok' (was {caret_col0}, now {caret_col1})"
    );

    // 3e. Tab onto NativeSegmentedControl -> hardware cursor hides, ArrowRight moves Day -> Week.
    master.write_all(b"\t").expect("write Tab to SegmentedControl");
    master.flush().expect("flush Tab");
    std::thread::sleep(Duration::from_millis(60));
    master.write_all(b"\x1b[C").expect("write ArrowRight");
    master.flush().expect("flush ArrowRight");
    let saw_seg = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Mode: week") && p.screen().hide_cursor()
    });
    assert!(
        saw_seg,
        "expected Mode: week and hidden hardware cursor after blurring TextInput:\n{}",
        parser.screen().contents()
    );

    // 3f. Tab onto NativeSlider -> ArrowRight bumps 50% -> 60% (updating Progress bar too).
    master.write_all(b"\t").expect("write Tab to Slider");
    master.flush().expect("flush Tab");
    std::thread::sleep(Duration::from_millis(60));
    master.write_all(b"\x1b[C").expect("write ArrowRight");
    master.flush().expect("flush ArrowRight");
    let saw_slider = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Lvl: 60%")
    });
    assert!(
        saw_slider,
        "expected Lvl: 60% after Slider ArrowRight:\n{}",
        parser.screen().contents()
    );

    // 3g. Tab onto NativeStepper -> '+' and ArrowUp bump Qty: 2 -> 4.
    master.write_all(b"\t").expect("write Tab to Stepper");
    master.flush().expect("flush Tab");
    std::thread::sleep(Duration::from_millis(60));
    master.write_all(b"+\x1b[A").expect("write + and ArrowUp");
    master.flush().expect("flush + and ArrowUp");
    let saw_stepper = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Qty: 4")
    });
    assert!(
        saw_stepper,
        "expected Qty: 4 after Stepper '+' and ArrowUp:\n{}",
        parser.screen().contents()
    );

    // 4. Send PageDown (`\x1b[6~`) to scroll the list container -> later rows appear.
    master.write_all(b"\x1b[6~").expect("write PageDown");
    master.flush().expect("flush PageDown");
    let saw_scroll = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        let text = p.screen().contents();
        text.contains("Row 12") || text.contains("Row 13") || text.contains("Row 14")
    });
    assert!(saw_scroll, "expected scrolled rows after PageDown:\n{}", parser.screen().contents());

    // 4b. Live SIGWINCH resize (`88x26` -> `104x30`) must repaint a wider box border (> 88 cols).
    let new_cols = 104u16;
    let new_rows = 30u16;
    parser.set_size(
        core::num::NonZeroU16::new(new_rows).expect("new_rows > 0"),
        core::num::NonZeroU16::new(new_cols).expect("new_cols > 0"),
    );
    resize_pty(&master, new_cols, new_rows).expect("TIOCSWINSZ");
    let saw_resize = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().lines().any(|line| {
            line.contains('╭') && line.chars().filter(|&c| c == '─').count() >= 90
        })
    });
    assert!(
        saw_resize,
        "expected wider border after SIGWINCH resize to 104x30:\n{}",
        parser.screen().contents()
    );

    // 5. Send bare Escape (`\x1b`) and verify clean exit + full terminal restoration incl. Kitty pop.
    let pre_exit_len = raw_log.len();
    master.write_all(b"\x1b").expect("write Escape");
    master.flush().expect("flush Escape");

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
    assert!(exited, "nativeview-tui-shell did not exit after Escape");

    let _ = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_millis(100), |_, _| false);
    let teardown = &raw_log[pre_exit_len..];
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
    let cols = 88u16;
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
    assert!(saw_probe, "expected DA1 probe");

    // macOS Retina 2x physical cell pixels: `18×36` (`CSI 6;36;18t`).
    master
        .write_all(
            b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[?1u\x1b[6;36;18t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
        )
        .expect("write Retina probe reply");
    master.flush().expect("flush");

    let saw_retina = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(5), |p, _| {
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
        parser.screen().contents()
    );

    // Close PTY master to simulate terminal hangup/EOF: child must exit cleanly instead of spinning.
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
    let cols = 88u16;
    let rows = 26u16;
    let (mut master, slave) = open_pty(cols, rows).expect("openpty");
    let mut child = spawn_demo_in_pty(slave);

    let mut parser = vt100::Parser::new(
        core::num::NonZeroU16::new(rows).expect("rows > 0"),
        core::num::NonZeroU16::new(cols).expect("cols > 0"),
        0,
    );
    let mut raw_log = Vec::new();

    // Answer startup probe.
    let saw_probe = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |_, raw| {
        raw.windows(3).any(|w| w == b"\x1b[c")
    });
    assert!(saw_probe, "expected DA1 startup probe");
    master
        .write_all(b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c")
        .expect("write probe reply");
    master.flush().expect("flush probe reply");

    let saw_initial = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(5), |p, _| {
        p.screen().contents().contains("Type note...")
    });
    assert!(saw_initial, "expected demo screen:\n{}", parser.screen().contents());

    // Tab 5 times to focus TextInput (Increment -> Reset -> Alerts -> Dark Mode -> TextInput).
    master.write_all(b"\t\t\t\t\t").expect("tab to TextInput");
    master.flush().expect("flush tabs");
    let saw_cursor = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        !p.screen().hide_cursor()
    });
    assert!(saw_cursor, "expected TextInput focused with visible cursor");

    // Type "hello osc52", Select All (Ctrl+A = 0x01), Copy (Ctrl+C = 0x03).
    // Must emit ST-terminated OSC 52 and MUST NOT quit because text is selected.
    let before_copy_len = raw_log.len();
    master.write_all(b"hello osc52\x01\x03").expect("type + select all + copy");
    master.flush().expect("flush copy");
    let expected_osc52 = b"\x1b]52;c;aGVsbG8gb3NjNTI=\x1b\\";
    let saw_copy_seq = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |_, raw| {
        raw[before_copy_len..]
            .windows(expected_osc52.len())
            .any(|w| w == expected_osc52)
    });
    assert!(
        saw_copy_seq,
        "expected OSC 52 write sequence for 'hello osc52', raw tail: {:?}",
        String::from_utf8_lossy(&raw_log[before_copy_len..])
    );
    assert!(
        child.0.try_wait().expect("try_wait").is_none(),
        "Ctrl+C with active TextInput selection must copy rather than quit"
    );

    // Cut (Ctrl+X = 0x18) removes the selection and re-emits OSC 52.
    master.write_all(b"\x18").expect("cut selection");
    master.flush().expect("flush cut");
    let saw_cleared = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Type note...")
    });
    assert!(saw_cleared, "expected TextInput cleared after Ctrl+X:\n{}", parser.screen().contents());

    // Paste (Ctrl+V = 0x16): shell emits OSC 52 query `\x1b]52;c;?\x1b\\`, PTY answers with
    // base64("from terminal") -> appears in TextInput.
    let before_query_len = raw_log.len();
    master.write_all(b"\x16").expect("paste Ctrl+V");
    master.flush().expect("flush Ctrl+V");
    let query_seq = b"\x1b]52;c;?\x1b\\";
    let saw_query = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(2), |_, raw| {
        raw[before_query_len..]
            .windows(query_seq.len())
            .any(|w| w == query_seq)
    });
    assert!(saw_query, "expected OSC 52 read query on Ctrl+V");
    master
        .write_all(b"\x1b]52;c;ZnJvbSB0ZXJtaW5hbA==\x1b\\")
        .expect("write OSC 52 reply");
    master.flush().expect("flush OSC 52 reply");

    let saw_pasted = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("from terminal")
    });
    assert!(
        saw_pasted,
        "expected 'from terminal' pasted from OSC 52 reply:\n{}",
        parser.screen().contents()
    );

    // Clear text and trigger Ctrl+V again WITHOUT answering OSC 52 query -> bounded timeout falls
    // back to cached "from terminal" cleanly without hanging.
    master.write_all(b"\x01\x7f").expect("clear input");
    master.flush().expect("flush clear");
    let saw_empty = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Type note...")
    });
    assert!(saw_empty, "expected cleared TextInput before fallback paste");

    master.write_all(b"\x16").expect("fallback Ctrl+V");
    master.flush().expect("flush fallback Ctrl+V");
    let saw_fallback = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("from terminal")
    });
    assert!(
        saw_fallback,
        "expected local fallback paste after OSC 52 read timeout:\n{}",
        parser.screen().contents()
    );

    // Now Ctrl+C with NO selection in TextInput must exit cleanly.
    master.write_all(b"\x03").expect("Ctrl+C exit");
    master.flush().expect("flush Ctrl+C");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut exited = None;
    while Instant::now() < deadline {
        let _ = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_millis(30), |_, _| false);
        if let Some(status) = child.0.try_wait().expect("try_wait") {
            exited = Some(status);
            break;
        }
    }
    let status = exited.expect("expected clean exit on Ctrl+C with empty selection");
    assert!(status.success(), "expected exit 0, got {status:?}");
}

#[test]
fn real_pty_osc11_light_startup_and_mode_2031_live_dark_light_switching() {
    let cols = 88u16;
    let rows = 26u16;
    let (mut master, slave) = open_pty(cols, rows).expect("openpty");
    let mut child = spawn_demo_in_pty(slave);

    let mut parser = vt100::Parser::new(
        core::num::NonZeroU16::new(rows).expect("rows > 0"),
        core::num::NonZeroU16::new(cols).expect("cols > 0"),
        0,
    );
    let mut raw_log = Vec::new();

    // 1. Wait for startup probe (including mode 2031 enable + OSC 11 + DA1) and answer with a
    //    LIGHT OSC 11 terminal background (`#f8fafc`).
    let saw_probe = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |_, raw| {
        raw.windows(3).any(|w| w == b"\x1b[c")
    });
    assert!(saw_probe, "expected DA1 startup probe");
    assert!(
        raw_log.windows(8).any(|w| w == b"\x1b[?2031h"),
        "expected DEC mode 2031 enable \\x1b[?2031h on startup"
    );
    master
        .write_all(b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[6;16;8t\x1b]11;rgb:f8f8/fafa/fcfc\x1b\\\x1b[?62;4;22c")
        .expect("write light OSC 11 probe reply");
    master.flush().expect("flush probe reply");

    // 2. Demo must boot directly into Light mode derived from OSC 11 luminance!
    let saw_light = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(5), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Light)")
            && text.contains("(○─) Dark Mode")
            && text.contains("Row 01")
            && text.contains("Esc: Quit")
    });
    assert!(
        saw_light,
        "expected Light initial mode from OSC 11 background:\n{}",
        parser.screen().contents()
    );
    assert_text_contrast(parser.screen(), "Row 01", 4.5, "osc11 initial light row");

    // 3. Push unsolicited DEC mode 2031 DARK notification (`CSI ? 997 ; 1 n`) live -> zero-restart
    //    switch to Dark mode.
    master.write_all(b"\x1b[?997;1n").expect("write mode 2031 dark");
    master.flush().expect("flush mode 2031 dark");
    let saw_dark = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Dark)")
            && text.contains("(─●) Dark Mode")
            && text.contains("Row 01")
            && text.contains("Esc: Quit")
    });
    assert!(
        saw_dark,
        "expected live Dark switch on CSI ? 997 ; 1 n:\n{}",
        parser.screen().contents()
    );
    assert_text_contrast(parser.screen(), "Row 01", 4.5, "mode-2031 live dark row");

    // 4. Push unsolicited DEC mode 2031 LIGHT notification (`CSI ? 997 ; 2 n`) live -> back to Light.
    master.write_all(b"\x1b[?997;2n").expect("write mode 2031 light");
    master.flush().expect("flush mode 2031 light");
    let saw_light_again = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Light)")
            && text.contains("(○─) Dark Mode")
            && text.contains("Row 01")
            && text.contains("Esc: Quit")
    });
    assert!(
        saw_light_again,
        "expected live Light switch on CSI ? 997 ; 2 n:\n{}",
        parser.screen().contents()
    );

    // 5. Exit cleanly with Escape and verify `CSI ? 2031 l` is emitted in the RAII teardown.
    let pre_exit_len = raw_log.len();
    master.write_all(b"\x1b").expect("write Escape");
    master.flush().expect("flush Escape");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut exited = None;
    while Instant::now() < deadline {
        let _ = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_millis(30), |_, _| false);
        if let Some(status) = child.0.try_wait().expect("try_wait") {
            exited = Some(status);
            break;
        }
    }
    let status = exited.expect("expected clean exit on Escape");
    assert!(status.success(), "expected exit 0, got {status:?}");
    let _ = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_millis(100), |_, _| false);
    assert!(
        raw_log[pre_exit_len..].windows(8).any(|w| w == b"\x1b[?2031l"),
        "expected DEC mode 2031 disable \\x1b[?2031l on RAII teardown"
    );
}
