//! Unit tests for plausible terminal-size clamping, query tracking / shutdown draining, and Unix
//! async-signal-safe wake-pipe delivery.

use std::time::{Duration, Instant};

use super::*;

#[test]
fn terminal_size_clamping_enforces_dim_and_cell_budget() {
    let normal = TerminalSize {
        cols: 80,
        rows: 24,
        pixel_width: 800,
        pixel_height: 480,
    };
    assert!(normal.is_plausible());
    assert_eq!(normal.clamp_plausible(), normal);

    // Exact 1 Mi cell boundary: 1024 * 1024 = 1_048_576.
    let exact_1m = TerminalSize {
        cols: 1024,
        rows: 1024,
        pixel_width: 0,
        pixel_height: 0,
    };
    assert!(exact_1m.is_plausible());
    assert_eq!(exact_1m.clamp_plausible(), exact_1m);

    // Just over 1 Mi cells: 1025 * 1024 > 1_048_576 -> rows clamped to 1023.
    let over_1m = TerminalSize {
        cols: 1025,
        rows: 1024,
        pixel_width: 0,
        pixel_height: 0,
    };
    assert!(!over_1m.is_plausible());
    let clamped_over = over_1m.clamp_plausible();
    assert_eq!((clamped_over.cols, clamped_over.rows), (1025, 1023));
    assert!(clamped_over.is_plausible());

    // 4096 x 4096 = 16 Mi cells -> clamped to 4096 x 256 = 1 Mi cells.
    let huge_square = TerminalSize {
        cols: MAX_TERMINAL_DIM,
        rows: MAX_TERMINAL_DIM,
        pixel_width: 100,
        pixel_height: 200,
    };
    assert!(!huge_square.is_plausible());
    let clamped_square = huge_square.clamp_plausible();
    assert_eq!(clamped_square.cols, MAX_TERMINAL_DIM);
    assert_eq!(clamped_square.rows, 256);
    assert_eq!(
        usize::from(clamped_square.cols) * usize::from(clamped_square.rows),
        MAX_TERMINAL_CELLS
    );
    assert_eq!((clamped_square.pixel_width, clamped_square.pixel_height), (100, 200));
    assert!(clamped_square.is_plausible());

    // Zero and u16::MAX edge cases.
    let zero = TerminalSize {
        cols: 0,
        rows: 0,
        pixel_width: 0,
        pixel_height: 0,
    };
    assert!(!zero.is_plausible());
    assert_eq!(
        (zero.clamp_plausible().cols, zero.clamp_plausible().rows),
        (1, 1)
    );

    let u16_max = TerminalSize {
        cols: u16::MAX,
        rows: u16::MAX,
        pixel_width: 0,
        pixel_height: 0,
    };
    assert!(!u16_max.is_plausible());
    assert_eq!(clamp_terminal_dims(u16::MAX, u16::MAX), (MAX_TERMINAL_DIM, 256));

    // Narrow & tall: 1 x 5000 -> 1 x 4096 (capped by MAX_TERMINAL_DIM, well within 1 Mi cells).
    assert_eq!(clamp_terminal_dims(1, 5000), (1, MAX_TERMINAL_DIM));
    assert_eq!(clamp_terminal_dims(5000, 1), (MAX_TERMINAL_DIM, 1));
}

#[test]
fn query_tracker_expires_stale_queries_after_150ms() {
    let mut tracker = QueryTracker::default();
    let t0 = Instant::now();
    assert!(!tracker.has_in_flight_at(t0));

    tracker.note_query_at(t0);
    tracker.note_query_at(t0);
    assert!(tracker.has_in_flight_at(t0 + Duration::from_millis(100)));

    tracker.note_query_reply_at(t0 + Duration::from_millis(110));
    assert!(tracker.has_in_flight_at(t0 + Duration::from_millis(150)));

    // Past 150ms expiry, stale count clears automatically.
    assert!(!tracker.has_in_flight_at(t0 + QUERY_EXPIRY + Duration::from_millis(1)));

    // New query after expiry starts at 1 (stale count was cleared before incrementing).
    let t1 = t0 + Duration::from_millis(300);
    tracker.note_query_at(t1);
    tracker.note_query_reply_at(t1 + Duration::from_millis(5));
    assert!(!tracker.has_in_flight_at(t1 + Duration::from_millis(5)));
}

#[cfg(unix)]
mod unix_tests {
    use std::os::fd::{AsFd, AsRawFd};
    use std::sync::atomic::Ordering;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::terminal::input::VtInputDecoder;
    use crate::terminal::tty::unix::{
        create_wake_pipe, errno_ptr, handle_exit_signal, handle_tstp_signal, handle_winch_signal,
        immortal_wake_pipe, read_fd_with_wake, WAKE_PIPE_TX,
    };

    fn write_all_fd(fd: i32, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            // SAFETY: writing test bytes to valid owned pipe write fd.
            let n = unsafe { libc::write(fd, bytes.as_ptr().cast::<libc::c_void>(), bytes.len()) };
            if n > 0 {
                bytes = &bytes[n as usize..];
            } else {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn unix_signal_handlers_wake_infinite_poll_and_preserve_errno() {
        let (in_rx, _in_tx) = create_wake_pipe().expect("input pipe");
        let pipe = immortal_wake_pipe().expect("immortal wake pipe");
        let pipe_again = immortal_wake_pipe().expect("immortal wake pipe reuse");
        assert_eq!(pipe.rx.as_raw_fd(), pipe_again.rx.as_raw_fd());
        assert_eq!(pipe.tx.as_raw_fd(), pipe_again.tx.as_raw_fd());
        let wake_rx = pipe.rx.as_fd();
        let wake_tx = pipe.tx.as_fd();

        struct ResetGuard(libc::sigaction);
        impl Drop for ResetGuard {
            fn drop(&mut self) {
                // SAFETY: restoring previous SIGWINCH sigaction and clearing global wake fd.
                unsafe {
                    libc::sigaction(libc::SIGWINCH, &self.0, core::ptr::null_mut());
                }
                WAKE_PIPE_TX.store(-1, Ordering::Release);
                SIG_EXIT.store(false, Ordering::Release);
                SIG_RESIZE.store(false, Ordering::Release);
            }
        }

        // Install `handle_winch_signal` for SIGWINCH with `WAKE_PIPE_TX` pointed at `wake_tx`.
        WAKE_PIPE_TX.store(wake_tx.as_raw_fd(), Ordering::Release);
        SIG_EXIT.store(false, Ordering::Release);
        SIG_RESIZE.store(false, Ordering::Release);

        // SAFETY: installing our async-signal-safe SIGWINCH handler and saving the prior action.
        let prev = unsafe {
            let mut act: libc::sigaction = core::mem::zeroed();
            act.sa_sigaction = handle_winch_signal as *const () as usize;
            libc::sigemptyset(&mut act.sa_mask);
            act.sa_flags = 0;
            let mut prev: libc::sigaction = core::mem::zeroed();
            libc::sigaction(libc::SIGWINCH, &act, &mut prev);
            prev
        };
        let _guard = ResetGuard(prev);

        // 1. Verify errno is preserved verbatim across both signal handlers.
        // SAFETY: setting and reading thread-local errno around direct signal-handler calls.
        unsafe {
            *errno_ptr() = libc::EINVAL;
            handle_winch_signal(libc::SIGWINCH);
            assert_eq!(*errno_ptr(), libc::EINVAL, "handle_winch_signal clobbered errno");
            assert!(resize_pending());
            assert!(take_resize_flag());
            assert!(!resize_pending());

            *errno_ptr() = libc::EPERM;
            handle_exit_signal(libc::SIGTERM);
            assert_eq!(*errno_ptr(), libc::EPERM, "handle_exit_signal clobbered errno");
            assert!(exit_requested());
            SIG_EXIT.store(false, Ordering::Release);

            *errno_ptr() = libc::EBUSY;
            handle_tstp_signal(libc::SIGTSTP);
            assert_eq!(*errno_ptr(), libc::EBUSY, "handle_tstp_signal clobbered errno");
            assert!(suspend_pending());
            assert!(take_suspend_flag());
            assert!(!suspend_pending());
        }

        // Drain bytes written above before blocking in infinite poll.
        let mut buf = [0u8; 32];
        let _ = read_fd_with_wake(in_rx.as_fd(), wake_rx.as_fd(), &mut buf, 0);

        // 2. Real SIGWINCH delivered while blocked in `poll(None)` (`timeout_ms = -1`) wakes promptly.
        let sender = thread::spawn(|| {
            thread::sleep(Duration::from_millis(15));
            // SAFETY: delivering SIGWINCH to our own process.
            unsafe {
                libc::kill(libc::getpid(), libc::SIGWINCH);
            }
        });
        let t0 = Instant::now();
        let res = read_fd_with_wake(in_rx.as_fd(), wake_rx.as_fd(), &mut buf, -1).expect("poll");
        sender.join().expect("sender thread");
        assert_eq!(res, TtyRead::Timeout);
        assert!(take_resize_flag(), "SIGWINCH must set resize flag");
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "infinite poll did not wake promptly on SIGWINCH: {:?}",
            t0.elapsed()
        );
    }

    #[test]
    fn fake_pipe_shutdown_query_drain_handles_complete_split_and_stalled_streams() {
        // 1. Fast path: zero queries in flight and not mid-sequence -> returns without reading.
        let mut tracker = QueryTracker::default();
        let mut decoder = VtInputDecoder::new();
        let mut called = false;
        drain_queries_with(&mut tracker, &mut decoder, DEFAULT_QUERY_DRAIN_WAIT, |_, _| {
            called = true;
            Ok(TtyRead::Timeout)
        });
        assert!(!called, "idle drain_queries must not poll");

        // 2. Real pipe: two replies (CSI 16t + CSI 14t) arrive quickly and are drained early.
        let (in_rx, in_tx) = create_wake_pipe().expect("in pipe");
        let (wake_rx, _wake_tx) = create_wake_pipe().expect("wake pipe");
        let mut tracker = QueryTracker::default();
        tracker.note_query();
        tracker.note_query();
        let mut decoder = VtInputDecoder::new();
        let writer_fd = in_tx.as_raw_fd();
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(5));
            write_all_fd(writer_fd, b"\x1b[6;20;10t\x1b[4;480;800t");
            in_tx
        });
        let t0 = Instant::now();
        drain_queries_with(&mut tracker, &mut decoder, Duration::from_millis(80), |buf, ms| {
            read_fd_with_wake(in_rx.as_fd(), wake_rx.as_fd(), buf, ms)
        });
        let elapsed = t0.elapsed();
        let _keep_tx = writer.join().expect("writer");
        assert!(!tracker.has_in_flight());
        assert!(!decoder.is_mid_sequence());
        assert!(
            elapsed < Duration::from_millis(75),
            "drain should exit as soon as replies arrive, took {elapsed:?}"
        );

        // 3. Split CSI sequence straddling `max_wait` gets extended by +25ms and finishes cleanly.
        let (in_rx2, in_tx2) = create_wake_pipe().expect("in pipe 2");
        let (wake_rx2, _wake_tx2) = create_wake_pipe().expect("wake pipe 2");
        let mut tracker2 = QueryTracker::default();
        tracker2.note_query();
        let mut decoder2 = VtInputDecoder::new();
        let writer_fd2 = in_tx2.as_raw_fd();
        let writer2 = thread::spawn(move || {
            thread::sleep(Duration::from_millis(5));
            write_all_fd(writer_fd2, b"\x1b[6;16;");
            thread::sleep(Duration::from_millis(25));
            write_all_fd(writer_fd2, b"8t");
            in_tx2
        });
        drain_queries_with(&mut tracker2, &mut decoder2, Duration::from_millis(20), |buf, ms| {
            read_fd_with_wake(in_rx2.as_fd(), wake_rx2.as_fd(), buf, ms)
        });
        let _keep_tx2 = writer2.join().expect("writer 2");
        assert!(!decoder2.is_mid_sequence(), "extended drain must finish split CSI reply");
        assert!(!tracker2.has_in_flight());

        // 4. Stalled unterminated OSC must still exit within bounded hard cap (~100ms).
        let (in_rx3, in_tx3) = create_wake_pipe().expect("in pipe 3");
        let (wake_rx3, _wake_tx3) = create_wake_pipe().expect("wake pipe 3");
        let mut tracker3 = QueryTracker::default();
        tracker3.note_query();
        let mut decoder3 = VtInputDecoder::new();
        write_all_fd(in_tx3.as_raw_fd(), b"\x1b]11;rgb:1234/");
        let t_stall = Instant::now();
        drain_queries_with(&mut tracker3, &mut decoder3, DEFAULT_QUERY_DRAIN_WAIT, |buf, ms| {
            read_fd_with_wake(in_rx3.as_fd(), wake_rx3.as_fd(), buf, ms)
        });
        let stall_elapsed = t_stall.elapsed();
        assert!(decoder3.is_mid_sequence());
        assert!(
            stall_elapsed >= Duration::from_millis(75) && stall_elapsed < Duration::from_millis(300),
            "stalled mid-sequence drain must extend and cap cleanly, took {stall_elapsed:?}"
        );
    }

    #[test]
    fn drain_queries_ignores_unsolicited_color_scheme_and_drains_all_multi_queries() {
        // Feed follow-up chunks on the next read callback rather than sleeping on a helper thread,
        // so scheduling jitter on a busy runner can never trip `QUERY_EXPIRY` (150ms) before the
        // second write lands in the pipe.
        const LIMIT: Duration = Duration::from_secs(30);

        // 1. Unsolicited DEC mode 2031 ColorScheme notification must NOT decrement in_flight_queries.
        let (in_rx, in_tx) = create_wake_pipe().expect("in pipe");
        let (wake_rx, _wake_tx) = create_wake_pipe().expect("wake pipe");
        let mut tracker = QueryTracker::default();
        tracker.note_query();
        let mut decoder = VtInputDecoder::new();
        let writer_fd = in_tx.as_raw_fd();
        let mut stage = 0usize;
        drain_queries_with(&mut tracker, &mut decoder, LIMIT, |buf, ms| {
            match stage {
                0 => write_all_fd(writer_fd, b"\x1b[?997;1n"),
                1 => write_all_fd(writer_fd, b"\x1b[6;20;10t"),
                _ => {}
            }
            stage += 1;
            read_fd_with_wake(in_rx.as_fd(), wake_rx.as_fd(), buf, ms)
        });
        assert_eq!(stage, 2, "must poll a second time after unsolicited ColorScheme");
        // Verify the real CSI 16t reply was actually consumed (not left unread in the pipe).
        let mut leftover = [0u8; 64];
        assert_eq!(
            read_fd_with_wake(in_rx.as_fd(), wake_rx.as_fd(), &mut leftover, 0).expect("poll"),
            TtyRead::Timeout,
            "CSI 16t reply after unsolicited ColorScheme must have been drained"
        );

        // 2. Multi-query batch (e.g. startup probe timeout with 3 remaining replies) does not exit
        //    after the very first late reply arrives.
        let (in_rx2, in_tx2) = create_wake_pipe().expect("in pipe 2");
        let (wake_rx2, _wake_tx2) = create_wake_pipe().expect("wake pipe 2");
        let mut tracker2 = QueryTracker::default();
        tracker2.note_queries(3);
        let mut decoder2 = VtInputDecoder::new();
        let writer_fd2 = in_tx2.as_raw_fd();
        let mut stage2 = 0usize;
        drain_queries_with(&mut tracker2, &mut decoder2, LIMIT, |buf, ms| {
            match stage2 {
                0 => write_all_fd(writer_fd2, b"\x1b[?2026;2$y"),
                1 => write_all_fd(writer_fd2, b"\x1b[6;20;10t\x1b[?65;4c"),
                _ => {}
            }
            stage2 += 1;
            read_fd_with_wake(in_rx2.as_fd(), wake_rx2.as_fd(), buf, ms)
        });
        assert_eq!(stage2, 2, "must keep draining until all 3 replies arrive");
        assert_eq!(
            read_fd_with_wake(in_rx2.as_fd(), wake_rx2.as_fd(), &mut leftover, 0).expect("poll"),
            TtyRead::Timeout,
            "all 3 late replies must be drained before exiting"
        );
    }

    fn stdin_is_raw() -> bool {
        // SAFETY: `libc::termios` is a plain C struct safe to zero-initialize before `tcgetattr`.
        let mut t: libc::termios = unsafe { core::mem::zeroed() };
        // SAFETY: querying termios on valid STDIN_FILENO.
        assert_eq!(unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut t) }, 0);
        (t.c_lflag & (libc::ICANON | libc::ECHO | libc::ISIG)) == 0
    }

    fn run_exec_interactive_pty_child() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::Command;

        let mut tty = TtyDriver::enter().expect("TtyDriver::enter in PTY child");
        assert!(!tty.is_parked());
        assert!(GUARD_ACTIVE.load(Ordering::Acquire));
        assert!(stdin_is_raw(), "stdin must be raw after TtyDriver::enter");

        let caps = crate::terminal::probe::TerminalCaps {
            mode_2027: true,
            kitty_keyboard: true,
            ..Default::default()
        };
        mark_kitty_keyboard_pushed(true);
        tty.write_all(KITTY_KB_PUSH).expect("push kitty kb");

        let mut decoder = VtInputDecoder::new();

        // 1. Strip OSC7577_TOKEN and verify child runs cleanly in cooked mode and TTY restores.
        let mut cmd1 = Command::new("/bin/sh");
        cmd1.args([
            "-c",
            r#"printf "CHILD1:%s\n" "${OSC7577_TOKEN:-STRIPPED}"; test -z "$OSC7577_TOKEN""#,
        ]);
        let st1 = tty
            .exec_interactive(&mut cmd1, true, &caps, &mut decoder, true)
            .expect("exec_interactive stripped");
        assert!(st1.success(), "stripped child failed: {st1:?}");
        assert!(!tty.is_parked());
        assert!(GUARD_ACTIVE.load(Ordering::Acquire));
        assert!(KITTY_KB_ACTIVE.load(Ordering::Acquire));
        assert!(stdin_is_raw(), "stdin must return to raw mode after exec_interactive");

        // 2. Preserve OSC7577_TOKEN when strip_resume_token == false.
        let mut cmd2 = Command::new("/bin/sh");
        cmd2.args(["-c", r#"printf "CHILD2:%s\n" "${OSC7577_TOKEN:-MISSING}""#]);
        let st2 = tty
            .exec_interactive(&mut cmd2, true, &caps, &mut decoder, false)
            .expect("exec_interactive unstripped");
        assert!(st2.success(), "unstripped child failed: {st2:?}");

        // 3. Parent survives SIGINT sent via Ctrl+C while child is running; child is terminated.
        let mut cmd3 = Command::new("/bin/sh");
        cmd3.args(["-c", r#"printf "WAIT_SIGINT\n"; exec sleep 10"#]);
        let st3 = tty
            .exec_interactive(&mut cmd3, true, &caps, &mut decoder, true)
            .expect("exec_interactive sigint wait");
        assert!(
            !st3.success() && (st3.signal() == Some(libc::SIGINT) || st3.code() == Some(130)),
            "expected child interrupted by SIGINT, got {st3:?}"
        );
        assert!(!exit_requested(), "parent must ignore SIGINT during child wait");
        assert!(!tty.is_parked());
        assert!(GUARD_ACTIVE.load(Ordering::Acquire));
        assert!(KITTY_KB_ACTIVE.load(Ordering::Acquire));
        assert!(stdin_is_raw(), "stdin must return to raw mode after interrupted child");

        // 4. Spawn failure still unparks via RAII UnparkGuard.
        let mut bad_cmd = Command::new("/nonexistent/nv-exec-interactive-missing-bin");
        let err = tty.exec_interactive(&mut bad_cmd, true, &caps, &mut decoder, true);
        assert!(err.is_err(), "expected spawn error for nonexistent binary");
        assert!(!tty.is_parked());
        assert!(GUARD_ACTIVE.load(Ordering::Acquire));
        assert!(KITTY_KB_ACTIVE.load(Ordering::Acquire));
        assert!(stdin_is_raw(), "RAII UnparkGuard must restore raw mode on spawn error");

        tty.write_all(b"EXEC_INTERACTIVE_ALL_OK\n")
            .expect("write final marker");
    }

    #[test]
    fn real_pty_exec_interactive_strips_resume_token_survives_sigint_and_restores_tty() {
        use std::fs::File;
        use std::io::{Read, Write};
        use std::os::fd::{FromRawFd, OwnedFd, RawFd};
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};

        if std::env::var_os("NV_TTY_EXEC_INTERACTIVE_CHILD").is_some() {
            run_exec_interactive_pty_child();
            return;
        }

        let mut master_fd: RawFd = -1;
        let mut slave_fd: RawFd = -1;
        let mut ws = libc::winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 640,
            ws_ypixel: 384,
        };
        // SAFETY: `openpty` initializes master and slave fds on success.
        let rc = unsafe {
            libc::openpty(
                &mut master_fd,
                &mut slave_fd,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                &mut ws,
            )
        };
        assert_eq!(rc, 0, "openpty failed: {}", io::Error::last_os_error());
        // SAFETY: freshly created valid fds from `openpty`.
        let (master_owned, slave_owned) =
            unsafe { (OwnedFd::from_raw_fd(master_fd), OwnedFd::from_raw_fd(slave_fd)) };
        // SAFETY: configure CLOEXEC and non-blocking reads on PTY master.
        unsafe {
            let _ = libc::fcntl(master_owned.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
            let _ = libc::fcntl(slave_owned.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
            let fl = libc::fcntl(master_owned.as_raw_fd(), libc::F_GETFL);
            if fl >= 0 {
                let _ = libc::fcntl(master_owned.as_raw_fd(), libc::F_SETFL, fl | libc::O_NONBLOCK);
            }
        }
        let mut master = File::from(master_owned);
        let slave_in = slave_owned.try_clone().expect("clone slave in");
        let slave_out = slave_owned.try_clone().expect("clone slave out");

        let exe = std::env::current_exe().expect("current_exe");
        let mut cmd = Command::new(exe);
        cmd.args([
            "--exact",
            "terminal::tty::tests::unix_tests::real_pty_exec_interactive_strips_resume_token_survives_sigint_and_restores_tty",
            "--nocapture",
        ])
        .env("NV_TTY_EXEC_INTERACTIVE_CHILD", "1")
        .env("OSC7577_TOKEN", "secret-parent-token")
        .stdin(Stdio::from(slave_in))
        .stdout(Stdio::from(slave_out))
        .stderr(Stdio::from(slave_owned));
        // SAFETY: `setsid` and `ioctl(0, TIOCSCTTY, 0)` are async-signal-safe.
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
        struct ChildGuard(std::process::Child);
        impl Drop for ChildGuard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut child = ChildGuard(cmd.spawn().expect("spawn PTY child test"));

        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        let mut sent_sigint = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut exit_status = None;

        while Instant::now() < deadline {
            match master.read(&mut buf) {
                Ok(0) => {}
                Ok(n) => raw.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => {}
            }
            if !sent_sigint && raw.windows(11).any(|w| w == b"WAIT_SIGINT") {
                // Verify cooked mode (ICANON + ISIG) is active while child owns the PTY,
                // then deliver Ctrl+C (`0x03`) through the PTY line discipline.
                // SAFETY: `libc::termios` is a plain C struct safe to zero-initialize.
                let mut t: libc::termios = unsafe { core::mem::zeroed() };
                // SAFETY: querying termios on valid PTY master fd.
                if unsafe { libc::tcgetattr(master.as_raw_fd(), &mut t) } == 0 {
                    assert!(
                        (t.c_lflag & libc::ICANON) != 0 && (t.c_lflag & libc::ISIG) != 0,
                        "expected cooked mode (ICANON|ISIG) while child owns PTY, lflag={:#x}",
                        t.c_lflag
                    );
                }
                master.write_all(b"\x03").expect("write Ctrl+C to PTY");
                master.flush().expect("flush Ctrl+C");
                sent_sigint = true;
            }
            if let Some(st) = child.0.try_wait().expect("try_wait") {
                exit_status = Some(st);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        // Drain any trailing output.
        for _ in 0..10 {
            match master.read(&mut buf) {
                Ok(n) if n > 0 => raw.extend_from_slice(&buf[..n]),
                _ => break,
            }
        }
        drop(child);
        let text = String::from_utf8_lossy(&raw);
        let status = exit_status.unwrap_or_else(|| panic!("PTY child timed out; output:\n{text}"));
        assert!(status.success(), "PTY child failed ({status:?}); output:\n{text}");
        assert!(sent_sigint, "never reached WAIT_SIGINT; output:\n{text}");
        assert!(text.contains("CHILD1:STRIPPED"), "OSC7577_TOKEN was not stripped:\n{text}");
        assert!(
            text.contains("CHILD2:secret-parent-token"),
            "OSC7577_TOKEN should be preserved when strip_resume_token=false:\n{text}"
        );
        assert!(
            text.contains("EXEC_INTERACTIVE_ALL_OK"),
            "missing completion marker:\n{text}"
        );

        // Verify teardown escapes occurred before CHILD1 and re-entry escapes occurred after CHILD1.
        let child1_pos = text.find("CHILD1:STRIPPED").expect("CHILD1 pos");
        let before_child1 = &raw[..child1_pos];
        let after_child1 = &raw[child1_pos..];
        assert!(
            before_child1.windows(4).any(|w| w == KITTY_KB_POP),
            "expected Kitty keyboard pop before child ran"
        );
        assert!(
            before_child1.windows(8).any(|w| w == b"\x1b[?1049l"),
            "expected alt-screen leave before child ran"
        );
        assert!(
            after_child1.windows(8).any(|w| w == b"\x1b[?1049h"),
            "expected alt-screen re-entry after child exited"
        );
        assert!(
            after_child1.windows(5).any(|w| w == KITTY_KB_PUSH),
            "expected Kitty keyboard re-push after child exited"
        );
        assert!(
            after_child1.windows(8).any(|w| w == MODE_2027_ENABLE),
            "expected DEC mode 2027 re-enable after child exited"
        );
    }
}
