//! Real Unix PTY end-to-end tests covering TUI lifecycle, job control (`Ctrl+Z`/`SIGTSTP`/`SIGCONT`),
//! inline scrollback mode (`--inline --max-rows`), live `SIGWINCH` `CSI 16t`/`14t` re-probing,
//! shutdown in-flight query draining, and declarative terminal chrome (`OSC 0`, `OSC 9;4;0`).

use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use crate::common::{self, PtySession};

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// Unique prefix of `DISABLE_INPUT_REPORTING` (`?2031l` immediately followed by `?2004l` without
/// `?2027l`, distinguishing it from `LEAVE_TUI_MODES`). Observing this on the PTY master proves
/// the child has exited the main loop and entered `drain_queries`.
const DISABLE_INPUT_REPORTING_PREFIX: &[u8] = b"\x1b[?2031l\x1b[?2004l";

fn assert_slave_fionread_zero(slave_fd: i32) {
    // Verify cooked mode was restored, then clear `ICANON` so `FIONREAD` exposes even partial
    // non-newline escape fragments queued in the kernel's raw input buffer.
    // SAFETY: `libc::termios` is a plain C struct safe to zero-initialize before `tcgetattr`.
    let mut t: libc::termios = unsafe { core::mem::zeroed() };
    let tcget_rc = {
        // SAFETY: querying termios on the open retained PTY slave fd.
        unsafe { libc::tcgetattr(slave_fd, &mut t) }
    };
    assert_eq!(
        tcget_rc,
        0,
        "tcgetattr on retained PTY slave fd failed: {}",
        std::io::Error::last_os_error()
    );
    assert!(
        (t.c_lflag & libc::ICANON) != 0 && (t.c_lflag & libc::ISIG) != 0,
        "expected cooked mode restored on slave fd after exit (c_lflag={:#x})",
        t.c_lflag
    );
    t.c_lflag &= !libc::ICANON;
    let tcset_rc = {
        // SAFETY: switching retained slave fd to non-canonical mode to inspect raw unread bytes.
        unsafe { libc::tcsetattr(slave_fd, libc::TCSANOW, &t) }
    };
    assert_eq!(
        tcset_rc,
        0,
        "tcsetattr(~ICANON) on retained PTY slave fd failed: {}",
        std::io::Error::last_os_error()
    );

    let mut unread: libc::c_int = -1;
    let ioctl_rc = {
        // SAFETY: `FIONREAD` writes pending unread input bytes on a valid open PTY slave fd.
        unsafe { libc::ioctl(slave_fd, libc::FIONREAD, &mut unread) }
    };
    assert_eq!(
        ioctl_rc,
        0,
        "FIONREAD on retained PTY slave fd failed: {}",
        std::io::Error::last_os_error()
    );
    assert_eq!(
        unread, 0,
        "expected 0 unread bytes remaining on PTY slave fd after clean exit"
    );
}

fn assert_no_absolute_row_csi(raw: &[u8]) {
    let mut i = 0;
    while i + 2 <= raw.len() {
        if raw[i] == 0x1b && raw[i + 1] == b'[' {
            let mut j = i + 2;
            while j < raw.len() && (0x20..=0x3f).contains(&raw[j]) {
                j += 1;
            }
            if j < raw.len() {
                let b = raw[j];
                assert!(
                    b != b'H' && b != b'f' && b != b'd',
                    "forbidden absolute row CSI {:?} in inline PTY output",
                    String::from_utf8_lossy(&raw[i..=j])
                );
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
}

#[derive(Default)]
struct TitleRecorder {
    titles: Vec<String>,
}

impl vt100::Callbacks for TitleRecorder {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.titles.push(String::from_utf8_lossy(title).into_owned());
    }
}

#[test]
fn real_pty_ctrl_z_and_sigtstp_suspend_and_sigcont_resume_cleanly() {
    if let Ok(ctl_fd_str) = std::env::var("NV_PTY_JOB_CTL_FD") {
        common::run_demo_job_leader(ctl_fd_str.parse().expect("valid ctl fd"));
        return;
    }

    let mut job = common::PtyJobSession::spawn_demo(
        88,
        26,
        "lifecycle::real_pty_ctrl_z_and_sigtstp_suspend_and_sigcont_resume_cleanly",
    );
    let pid = job.demo_pid;

    // 1. Answer startup probe with Kitty keyboard + mode 2027 + dark OSC 11.
    job.pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[?1u\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
    );
    assert!(
        job.pty.pump_until(Duration::from_secs(5), |p, _| {
            let text = p.screen().contents();
            text.contains("Native View TUI (Dark)  Count: 0") && text.contains("Esc: Quit")
        }),
        "initial screen missing:\n{}",
        job.pty.parser.screen().contents()
    );

    let check_cooked = |master_fd: i32, expect_cooked: bool| {
        // SAFETY: `libc::termios` is a plain C struct safe to zero-initialize before `tcgetattr`.
        let mut t: libc::termios = unsafe { core::mem::zeroed() };
        let rc = {
            // SAFETY: querying termios on valid PTY master fd.
            unsafe { libc::tcgetattr(master_fd, &mut t) }
        };
        assert_eq!(
            rc,
            0,
            "tcgetattr on PTY master fd failed: {}",
            std::io::Error::last_os_error()
        );
        let is_cooked = (t.c_lflag & libc::ICANON) != 0 && (t.c_lflag & libc::ISIG) != 0;
        assert_eq!(
            is_cooked, expect_cooked,
            "unexpected PTY mode (expect_cooked={expect_cooked}, c_lflag={:#x})",
            t.c_lflag
        );
    };
    let expected_stop = format!("STOPPED:{}", libc::SIGTSTP);

    // 2. Raw-mode Ctrl+Z (`0x1A`) parks TTY cleanly and stops the process via SIGTSTP.
    check_cooked(job.pty.master.as_raw_fd(), false);
    let before_ctrl_z = job.pty.raw_log.len();
    job.pty.write_bytes(b"\x1a");
    let ev1 = job.next_event(Duration::from_secs(3));
    assert_eq!(ev1.as_deref(), Some(expected_stop.as_str()), "Ctrl+Z must stop with SIGTSTP");
    let _ = job.pty.pump_until(Duration::from_millis(50), |_, _| false);

    let park_slice = &job.pty.raw_log[before_ctrl_z..];
    assert!(contains_bytes(park_slice, b"\x1b[<u"), "expected Kitty keyboard pop on Ctrl+Z park");
    assert!(contains_bytes(park_slice, b"\x1b[?2031l"), "expected mode 2031 disable on Ctrl+Z park");
    assert!(
        contains_bytes(park_slice, b"\x1b]9;4;0\x1b\\"),
        "expected OSC 9;4;0 clear on Ctrl+Z park"
    );
    assert!(contains_bytes(park_slice, b"\x1b[0 q"), "expected DECSCUSR 0 reset on Ctrl+Z park");
    assert!(contains_bytes(park_slice, b"\x1b]112\x1b\\"), "expected OSC 112 reset on Ctrl+Z park");
    assert!(contains_bytes(park_slice, b"\x1b[?25h"), "expected cursor show on Ctrl+Z park");
    assert!(contains_bytes(park_slice, b"\x1b[?1049l"), "expected alt-screen exit on Ctrl+Z park");
    check_cooked(job.pty.master.as_raw_fd(), true);

    // 3. Resize while stopped and resume via SIGCONT -> unparks, re-probes 16t/14t, re-emits
    //    OSC 0 title, and repaints wider.
    job.pty.resize(98, 28);
    let before_cont = job.pty.raw_log.len();
    // SAFETY: sending SIGCONT to stopped child process.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGCONT) }, 0);

    let saw_resumed = job.pty.pump_until(Duration::from_secs(3), |p, raw| {
        let tail = &raw[before_cont..];
        let reentered = contains_bytes(tail, b"\x1b[?1049h")
            && contains_bytes(tail, b"\x1b[>3u")
            && contains_bytes(tail, b"\x1b[16t")
            && contains_bytes(tail, b"\x1b[14t")
            && contains_bytes(tail, b"\x1b]0;Native View TUI\x1b\\");
        let repainted_wide = p.screen().contents().lines().any(|line| {
            line.contains('╭') && line.chars().filter(|&c| c == '─').count() >= 90
        });
        reentered && repainted_wide && p.screen().contents().contains("Native View TUI (Dark)")
    });
    assert!(
        saw_resumed,
        "expected full resume + OSC 0 + wider repaint after SIGCONT (raw tail={:?}):\n{}",
        String::from_utf8_lossy(&job.pty.raw_log[before_cont..]),
        job.pty.parser.screen().contents()
    );
    check_cooked(job.pty.master.as_raw_fd(), false);

    // 4. External `kill(pid, SIGTSTP)` while idle in `poll(-1)` also suspends and resumes cleanly.
    let before_ext_tstp = job.pty.raw_log.len();
    // SAFETY: sending external SIGTSTP to running child process.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTSTP) }, 0);
    let ev2 = job.next_event(Duration::from_secs(3));
    assert_eq!(
        ev2.as_deref(),
        Some(expected_stop.as_str()),
        "external SIGTSTP must stop child"
    );
    let _ = job.pty.pump_until(Duration::from_millis(50), |_, _| false);
    let ext_park = &job.pty.raw_log[before_ext_tstp..];
    assert!(
        contains_bytes(ext_park, b"\x1b[<u") && contains_bytes(ext_park, b"\x1b[?1049l"),
        "expected full park escapes on external SIGTSTP"
    );
    check_cooked(job.pty.master.as_raw_fd(), true);

    let before_ext_cont = job.pty.raw_log.len();
    // SAFETY: resuming child via SIGCONT after external SIGTSTP.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGCONT) }, 0);
    assert!(
        job.pty.pump_until(Duration::from_secs(3), |p, raw| {
            let tail = &raw[before_ext_cont..];
            contains_bytes(tail, b"\x1b[?1049h")
                && contains_bytes(tail, b"\x1b[>3u")
                && p.screen().contents().contains("Esc: Quit")
        }),
        "expected resume repaint after second SIGCONT (raw tail={:?}):\n{}",
        String::from_utf8_lossy(&job.pty.raw_log[before_ext_cont..]),
        job.pty.parser.screen().contents()
    );
    check_cooked(job.pty.master.as_raw_fd(), false);

    // 5. Clean Escape exit still works after multiple suspend/resume cycles.
    job.pty.write_bytes(b"\x1b");
    let mut saw_exit_0 = false;
    while let Some(ev) = job.next_event(Duration::from_secs(3)) {
        if ev == "EXITED:0" {
            saw_exit_0 = true;
            break;
        }
    }
    assert!(saw_exit_0, "expected clean exit 0 after Escape");
    assert_eq!(job.demo_pid, 0, "expected PtyJobSession to clear demo_pid once EXITED");
}

#[test]
fn real_pty_inline_mode_omits_alt_screen_bounds_height_and_exits_cleanly_in_scrollback() {
    let mut pty = PtySession::spawn_demo_with_args(88, 26, &["--inline", "--max-rows", "12"]);

    pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[?1u\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
    );

    let saw_inline = pty.pump_until(Duration::from_secs(5), |p, _| {
        let text = p.screen().contents();
        text.contains("Native View TUI (Dark)  Count: 0") && text.contains("Increment")
    });
    assert!(
        saw_inline,
        "inline demo missing expected content:\n{}",
        pty.parser.screen().contents()
    );

    // Rows 12..26 must remain empty because `--max-rows 12` caps the inline region to 12 rows.
    for row in 12..26u16 {
        let mut non_blank = false;
        for col in 0..88u16 {
            let cell = pty.parser.screen().cell(row, col).expect("in-bounds cell");
            if !cell.contents().is_empty() && cell.contents() != " " {
                non_blank = true;
                break;
            }
        }
        assert!(
            !non_blank,
            "row {row} outside --max-rows 12 should remain untouched:\n{}",
            pty.parser.screen().contents()
        );
    }

    // Interactive keyboard focus + activation works inside Inline Mode.
    pty.send_and_wait_frame(b"\t");
    pty.write_bytes(b"\r");
    let saw_count = pty.pump_until(Duration::from_secs(3), |p, _| {
        p.screen().contents().contains("Count: 1")
    });
    assert!(
        saw_count,
        "expected Count: 1 in inline mode:\n{}",
        pty.parser.screen().contents()
    );

    // Live SIGWINCH resize inside inline mode re-probes CSI 16t/14t and redraws wider without CUP/VPA.
    let before_resize = pty.raw_log.len();
    pty.resize(96, 26);
    let saw_inline_resize = pty.pump_until(Duration::from_secs(3), |p, raw| {
        let tail = &raw[before_resize..];
        let repainted_wide = p.screen().contents().lines().any(|line| {
            (line.contains('┌') || line.contains('╭'))
                && line.chars().filter(|&c| c == '─').count() >= 90
        });
        contains_bytes(tail, b"\x1b[16t")
            && contains_bytes(tail, b"\x1b[14t")
            && repainted_wide
            && p.screen().contents().contains("Count: 1")
    });
    assert!(
        saw_inline_resize,
        "expected inline resize CSI 16t/14t re-probe and 96-col redraw:\n{}",
        pty.parser.screen().contents()
    );
    pty.write_bytes(b"\x1b[6;16;8t\x1b[4;416;768t");
    let _ = pty.pump_until(Duration::from_millis(60), |_, _| false);

    // Clean exit on Escape: never enters or exits alt screen, clears chrome, leaves inline view
    // intact, and places cursor at row >= 12 col 0 so a shell prompt never overwrites the UI.
    let teardown = pty.wait_clean_exit(b"\x1b").to_vec();
    assert!(
        contains_bytes(&teardown, b"\x1b]0;\x1b\\"),
        "inline exit must clear OSC 0 window title"
    );
    assert!(
        contains_bytes(&teardown, b"\x1b]9;4;0\x1b\\"),
        "inline exit must clear OSC 9;4 indicator"
    );
    assert!(
        !contains_bytes(&pty.raw_log, b"\x1b[?1049h"),
        "inline mode must never emit \\x1b[?1049h"
    );
    assert!(
        !contains_bytes(&pty.raw_log, b"\x1b[?1049l"),
        "inline mode must never emit \\x1b[?1049l on exit/Drop"
    );
    for mouse in [b"\x1b[?1000h", b"\x1b[?1002h", b"\x1b[?1003h", b"\x1b[?1006h"] {
        assert!(
            !contains_bytes(&pty.raw_log, mouse),
            "inline mode must not enable mouse reporting {:?}",
            String::from_utf8_lossy(mouse)
        );
    }
    assert_no_absolute_row_csi(&pty.raw_log);

    let (exit_row, exit_col) = pty.parser.screen().cursor_position();
    assert!(
        exit_row >= 12 && exit_col == 0,
        "expected cursor cleanly below 12-row inline view after exit, got ({exit_row}, {exit_col})"
    );
    assert!(
        pty.parser.screen().contents().contains("Count: 1"),
        "inline UI should remain preserved in scrollback on exit:\n{}",
        pty.parser.screen().contents()
    );
}

#[test]
fn real_pty_resize_reprobes_cell_pixels_and_drains_in_flight_queries_on_exit() {
    let (mut pty, slave_fd) = PtySession::spawn_demo_with_slave(88, 26);

    pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[?1u\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
    );
    assert!(
        pty.pump_until(Duration::from_secs(5), |p, _| {
            p.screen().contents().contains("Native View TUI (Dark)  Count: 0")
                && p.screen().contents().contains("Esc: Quit")
        }),
        "initial screen missing:\n{}",
        pty.parser.screen().contents()
    );

    // 1. SIGWINCH resize (`88x26` -> `104x30`) emits `CSI 16t` + `CSI 14t` and repaints wider.
    let before_resize1 = pty.raw_log.len();
    pty.resize(104, 30);
    let saw_resize1 = pty.pump_until(Duration::from_secs(3), |p, raw| {
        let tail = &raw[before_resize1..];
        let probed = contains_bytes(tail, b"\x1b[16t") && contains_bytes(tail, b"\x1b[14t");
        let wide = p.screen().contents().lines().any(|line| {
            line.contains('╭') && line.chars().filter(|&c| c == '─').count() >= 90
        });
        probed && wide
    });
    assert!(
        saw_resize1,
        "expected CSI 16t/14t re-probe + wider repaint on SIGWINCH (raw tail={:?}):\n{}",
        String::from_utf8_lossy(&pty.raw_log[before_resize1..]),
        pty.parser.screen().contents()
    );

    // Answer the cell/window pixel re-probe and confirm the session continues handling input.
    pty.write_bytes(b"\x1b[6;20;10t\x1b[4;600;1040t");
    pty.send_and_wait_frame(b"\t");
    pty.write_bytes(b"\r");
    assert!(
        pty.pump_until(Duration::from_secs(3), |p, _| {
            p.screen().contents().contains("Count: 1")
        }),
        "expected Count: 1 after resize re-probe reply:\n{}",
        pty.parser.screen().contents()
    );

    // 2. Trigger a second resize so `CSI 16t` + `CSI 14t` are actively in flight, then exit while
    //    delivering a chunked terminal reply mid-shutdown. Shutdown drain must consume both replies
    //    in raw mode so zero escape fragments echo back after cooked-mode restoration.
    let before_resize2 = pty.raw_log.len();
    pty.resize(96, 28);
    assert!(
        pty.pump_until(Duration::from_secs(3), |_, raw| {
            let tail = &raw[before_resize2..];
            contains_bytes(tail, b"\x1b[16t") && contains_bytes(tail, b"\x1b[14t")
        }),
        "expected second SIGWINCH CSI 16t/14t query pair"
    );

    let pre_exit_len = pty.raw_log.len();
    // Send Ctrl+C (immediate quit) followed by the first half of the CSI 16t reply, then wait
    // deterministically for `DISABLE_INPUT_REPORTING` before delivering the second chunk so the
    // child is guaranteed to be inside `drain_queries` with `decoder.is_mid_sequence()` active.
    pty.write_bytes(b"\x03\x1b[6;18;");
    assert!(
        pty.pump_until(Duration::from_secs(3), |_, raw| {
            contains_bytes(&raw[pre_exit_len..], DISABLE_INPUT_REPORTING_PREFIX)
        }),
        "expected DISABLE_INPUT_REPORTING before sending second query chunk (raw tail={:?})",
        String::from_utf8_lossy(&pty.raw_log[pre_exit_len..])
    );
    pty.write_bytes(b"9t\x1b[4;504;864t");

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut exited = None;
    while Instant::now() < deadline {
        let _ = pty.pump_until(Duration::from_millis(25), |_, _| false);
        if let Some(status) = pty.child.0.try_wait().expect("try_wait") {
            exited = Some(status);
            break;
        }
    }
    let status = exited.expect("child did not exit cleanly after in-flight resize query");
    assert!(status.success(), "expected exit 0, got {status:?}");
    let _ = pty.pump_until(Duration::from_millis(100), |_, raw| {
        contains_bytes(&raw[pre_exit_len..], b"\x1b[?1049l")
    });

    let teardown = &pty.raw_log[pre_exit_len..];
    assert!(
        contains_bytes(teardown, b"\x1b[?1000l") && contains_bytes(teardown, b"\x1b[?1049l"),
        "expected input reporting disable + alt-screen exit on teardown"
    );
    for leaked in [b"6;18;9t".as_slice(), b"4;504;864t", b"18;9t", b"504;864t"] {
        assert!(
            !contains_bytes(teardown, leaked),
            "leaked query reply fragment {:?} in teardown stream: {:?}",
            String::from_utf8_lossy(leaked),
            String::from_utf8_lossy(teardown)
        );
    }

    assert_slave_fionread_zero(slave_fd.as_raw_fd());
}

/// Verifies `OSC 0` title lifecycle (`TuiAppScene` -> `TerminalChrome`), mid-OSC 11 query drain
/// on clean exit, and the unconditional `LEAVE_TUI_MODES` `OSC 9;4;0` indicator teardown clear.
#[test]
fn real_pty_terminal_chrome_osc0_title_and_osc94_teardown_clear() {
    let (mut pty, slave_fd) = PtySession::spawn_demo_with_slave(88, 26);

    pty.answer_probe(
        b"\x1b[?2026;2$y\x1b[?2027;1$y\x1b[?1u\x1b[6;16;8t\x1b]11;rgb:0f0f/1717/2a2a\x1b\\\x1b[?62;4;22c",
    );

    // 1. Startup flushes `OSC 0;Native View TUI ST` through `TuiAppScene` -> `TerminalChrome`.
    let saw_title = pty.pump_until(Duration::from_secs(5), |p, raw| {
        contains_bytes(raw, b"\x1b]0;Native View TUI\x1b\\")
            && p.screen().contents().contains("Native View TUI (Dark)  Count: 0")
    });
    assert!(
        saw_title,
        "expected OSC 0 title in real PTY stream (raw={:?})",
        String::from_utf8_lossy(&pty.raw_log)
    );

    // 2. Push mode 2031 Light so shell emits an in-flight `OSC 11` query (`\x1b]11;?\x1b\\`),
    //    then quit immediately while sending a split `OSC 11` reply to exercise mid-OSC draining.
    let before_mode = pty.raw_log.len();
    pty.write_bytes(b"\x1b[?997;2n");
    assert!(
        pty.pump_until(Duration::from_secs(3), |p, raw| {
            contains_bytes(&raw[before_mode..], b"\x1b]11;?\x1b\\")
                && p.screen().contents().contains("Native View TUI (Light)")
        }),
        "expected OSC 11 re-query after mode 2031 Light"
    );

    let pre_exit_len = pty.raw_log.len();
    pty.write_bytes(b"\x03\x1b]11;rgb:f8f8/fafa/");
    assert!(
        pty.pump_until(Duration::from_secs(3), |_, raw| {
            contains_bytes(&raw[pre_exit_len..], DISABLE_INPUT_REPORTING_PREFIX)
        }),
        "expected DISABLE_INPUT_REPORTING before sending second OSC 11 chunk (raw tail={:?})",
        String::from_utf8_lossy(&pty.raw_log[pre_exit_len..])
    );
    pty.write_bytes(b"fcfc\x1b\\");

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut exited = None;
    while Instant::now() < deadline {
        let _ = pty.pump_until(Duration::from_millis(25), |_, _| false);
        if let Some(status) = pty.child.0.try_wait().expect("try_wait") {
            exited = Some(status);
            break;
        }
    }
    let status = exited.expect("child did not exit cleanly");
    assert!(status.success(), "expected clean exit 0, got {status:?}");
    let _ = pty.pump_until(Duration::from_millis(100), |_, raw| {
        contains_bytes(&raw[pre_exit_len..], b"\x1b[?1049l")
    });

    let teardown = &pty.raw_log[pre_exit_len..];
    assert!(
        contains_bytes(teardown, b"\x1b]0;\x1b\\"),
        "expected OSC 0 title clear on clean exit"
    );
    // Verifies the unconditional `LEAVE_TUI_MODES` teardown clear (`OSC 9;4;0 ST`).
    assert!(
        contains_bytes(teardown, b"\x1b]9;4;0\x1b\\"),
        "expected unconditional LEAVE_TUI_MODES OSC 9;4;0 indicator clear on clean exit"
    );
    assert!(
        contains_bytes(teardown, b"\x1b]112\x1b\\"),
        "expected OSC 112 cursor color reset on clean exit"
    );
    assert!(contains_bytes(teardown, b"\x1b[0 q"), "expected DECSCUSR 0 reset on clean exit");
    assert!(contains_bytes(teardown, b"\x1b[?25h"), "expected cursor show on clean exit");
    assert!(contains_bytes(teardown, b"\x1b[?1049l"), "expected alt-screen exit on clean exit");
    for leaked in [b"rgb:f8f8".as_slice(), b"fafa/fcfc", b"fcfc"] {
        assert!(
            !contains_bytes(teardown, leaked),
            "leaked OSC 11 reply fragment {:?} in teardown: {:?}",
            String::from_utf8_lossy(leaked),
            String::from_utf8_lossy(teardown)
        );
    }
    assert_slave_fionread_zero(slave_fd.as_raw_fd());

    // 3. Replay entire PTY output through `vt100` callbacks to verify exact OSC 0 title lifecycle.
    let mut recorder = vt100::Parser::new_with_callbacks(
        core::num::NonZeroU16::new(26).unwrap(),
        core::num::NonZeroU16::new(88).unwrap(),
        0,
        TitleRecorder::default(),
    );
    recorder.process(&pty.raw_log);
    assert_eq!(
        recorder.callbacks().titles,
        vec!["Native View TUI".to_owned(), String::new()],
        "expected vt100 to observe OSC 0 title set on startup and cleared on exit"
    );
}
