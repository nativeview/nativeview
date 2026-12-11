//! Real Unix PTY end-to-end test spawning the compiled `nativeview-tui-shell --demo` binary inside
//! a real kernel PTY and parsing its live ANSI stream through `vt100::Parser`.

#![cfg(unix)]

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[repr(C)]
struct Winsize {
    ws_row: u16,
    ws_col: u16,
    ws_xpixel: u16,
    ws_ypixel: u16,
}

unsafe extern "C" {
    fn openpty(
        amaster: *mut i32,
        aslave: *mut i32,
        name: *mut i8,
        termp: *const core::ffi::c_void,
        winp: *const Winsize,
    ) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

#[cfg(target_os = "macos")]
const F_GETFL: i32 = 3;
#[cfg(target_os = "macos")]
const F_SETFL: i32 = 4;
#[cfg(target_os = "macos")]
const O_NONBLOCK: i32 = 0x0004;

#[cfg(target_os = "linux")]
const F_GETFL: i32 = 3;
#[cfg(target_os = "linux")]
const F_SETFL: i32 = 4;
#[cfg(target_os = "linux")]
const O_NONBLOCK: i32 = 0o4000;

fn open_pty(cols: u16, rows: u16) -> io::Result<(File, OwnedFd)> {
    let mut master: RawFd = -1;
    let mut slave: RawFd = -1;
    let ws = Winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: cols.saturating_mul(8),
        ws_ypixel: rows.saturating_mul(16),
    };
    // SAFETY: `openpty` writes two valid file descriptors when returning 0.
    let rc = unsafe {
        openpty(
            &mut master,
            &mut slave,
            core::ptr::null_mut(),
            core::ptr::null(),
            &ws,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    // Set master non-blocking so we can pump output with explicit timeouts.
    // SAFETY: `master` is a valid open fd returned by `openpty`.
    unsafe {
        let flags = fcntl(master, F_GETFL);
        if flags >= 0 {
            let _ = fcntl(master, F_SETFL, flags | O_NONBLOCK);
        }
        Ok((File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)))
    }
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

#[test]
fn real_pty_demo_renders_focuses_activates_scrolls_and_restores_cleanly() {
    let cols = 88u16;
    let rows = 26u16;
    let (mut master, slave) = open_pty(cols, rows).expect("openpty");

    let slave_in = slave.try_clone().expect("clone slave stdin");
    let slave_out = slave.try_clone().expect("clone slave stdout");
    let slave_err = slave;

    struct ChildGuard(std::process::Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let mut child = ChildGuard(
        Command::new(env!("CARGO_BIN_EXE_nativeview-tui-shell"))
            .arg("--demo")
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .stdin(Stdio::from(slave_in))
            .stdout(Stdio::from(slave_out))
            .stderr(Stdio::from(slave_err))
            .spawn()
            .expect("spawn nativeview-tui-shell"),
    );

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

    // 2. Verify initial rendered screen inside vt100.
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
        "initial screen missing expected demo content:\n{}\nraw_log ({} bytes): {:?}",
        parser.screen().contents(),
        raw_log.len(),
        String::from_utf8_lossy(&raw_log),
    );
    let initial = parser.screen().contents();
    assert!(initial.contains('╭'), "expected rounded box border:\n{initial}");
    assert!(initial.contains('┃'), "expected overlay scrollbar thumb:\n{initial}");
    assert!(
        raw_log.windows(8).any(|w| w == b"\x1b[?2026h"),
        "expected DEC mode 2026 synchronized output framing"
    );

    // 3. Send Tab + Enter to focus and press the Increment NativeButton -> Count: 1.
    master.write_all(b"\t").expect("write Tab");
    master.flush().expect("flush Tab");
    std::thread::sleep(Duration::from_millis(60));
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
    assert!(
        saw_checkbox,
        "expected `[✓] Alerts` after Tab x2 + Space:\n{}",
        parser.screen().contents()
    );

    // 3c. Tab once onto Dark Mode NativeSwitch + Space -> `(○─) Dark Mode` and `(Light)`.
    master.write_all(b"\t").expect("write Tab");
    master.flush().expect("flush Tab");
    std::thread::sleep(Duration::from_millis(60));
    master.write_all(b" ").expect("write Space");
    master.flush().expect("flush Space");

    let saw_toggle = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_secs(3), |p, _| {
        let text = p.screen().contents();
        text.contains("(○─) Dark Mode") && text.contains("Native View TUI (Light)")
    });
    assert!(
        saw_toggle,
        "expected `(○─) Dark Mode` and `(Light)` after Tab + Space:\n{}",
        parser.screen().contents()
    );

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
    assert!(
        saw_scroll,
        "expected scrolled rows after PageDown:\n{}",
        parser.screen().contents()
    );

    // 5. Send bare Escape (`\x1b`) and verify clean exit + terminal restoration.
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

    // Drain any final teardown bytes from master.
    let _ = pump_until(&mut master, &mut parser, &mut raw_log, Duration::from_millis(100), |_, _| false);
    let teardown = &raw_log[pre_exit_len..];
    assert!(
        teardown.windows(8).any(|w| w == b"\x1b[?1049l"),
        "expected alt-screen leave sequence \\x1b[?1049l on teardown"
    );
    assert!(
        teardown.windows(6).any(|w| w == b"\x1b[?25h"),
        "expected cursor show sequence \\x1b[?25h on teardown"
    );
    let _ = master.as_raw_fd();
}
