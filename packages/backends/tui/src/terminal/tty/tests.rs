//! Unit tests for plausible terminal-size clamping, query tracking / shutdown draining, and Unix
//! async-signal-safe wake-pipe delivery.

use std::time::{Duration, Instant};

use super::*;
use crate::terminal::input::VtInputDecoder;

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
    use crate::terminal::tty::unix::{
        create_wake_pipe, errno_ptr, handle_exit_signal, handle_winch_signal, immortal_wake_pipe,
        read_fd_with_wake, WAKE_PIPE_TX,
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
        // 1. Unsolicited DEC mode 2031 ColorScheme notification must NOT decrement in_flight_queries.
        let (in_rx, in_tx) = create_wake_pipe().expect("in pipe");
        let (wake_rx, _wake_tx) = create_wake_pipe().expect("wake pipe");
        let mut tracker = QueryTracker::default();
        tracker.note_query();
        let mut decoder = VtInputDecoder::new();
        let writer_fd = in_tx.as_raw_fd();
        let writer = thread::spawn(move || {
            write_all_fd(writer_fd, b"\x1b[?997;1n");
            thread::sleep(Duration::from_millis(15));
            write_all_fd(writer_fd, b"\x1b[6;20;10t");
            in_tx
        });
        drain_queries_with(&mut tracker, &mut decoder, Duration::from_millis(80), |buf, ms| {
            read_fd_with_wake(in_rx.as_fd(), wake_rx.as_fd(), buf, ms)
        });
        let _keep_tx = writer.join().expect("writer");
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
        let writer2 = thread::spawn(move || {
            write_all_fd(writer_fd2, b"\x1b[?2026;2$y");
            thread::sleep(Duration::from_millis(10));
            write_all_fd(writer_fd2, b"\x1b[6;20;10t\x1b[?65;4c");
            in_tx2
        });
        drain_queries_with(&mut tracker2, &mut decoder2, Duration::from_millis(80), |buf, ms| {
            read_fd_with_wake(in_rx2.as_fd(), wake_rx2.as_fd(), buf, ms)
        });
        let _keep_tx2 = writer2.join().expect("writer 2");
        assert_eq!(
            read_fd_with_wake(in_rx2.as_fd(), wake_rx2.as_fd(), &mut leftover, 0).expect("poll"),
            TtyRead::Timeout,
            "all 3 late replies must be drained before exiting"
        );
    }
}
