//! Shared Unix PTY harness, `vt100` popup helpers, and WCAG SGR contrast helpers for
//! `nativeview-tui-shell` integration tests.

#![allow(dead_code)]

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{contrast_ratio, xterm256_to_rgb, TuiBackend};

/// Constructs a `vt100::Parser` with zero scrollback for `cols × rows` (`cols, rows >= 1`).
pub fn new_vt_parser(cols: u16, rows: u16) -> vt100::Parser {
    vt100::Parser::new(
        core::num::NonZeroU16::new(rows).expect("rows > 0"),
        core::num::NonZeroU16::new(cols).expect("cols > 0"),
        0,
    )
}

/// Registers all standard TUI table systems and measure hooks on `backend`.
pub fn register_popup_leaves(backend: &mut TuiBackend) {
    nativeview::tui::register_standard_tui_table_systems(backend);
}

/// Flushes `backend` into an ANSI byte buffer and feeds it into `parser`.
pub fn render_into_vt100(backend: &mut TuiBackend, parser: &mut vt100::Parser) -> Vec<u8> {
    let mut ansi = Vec::with_capacity(16_384);
    backend.flush(None, &mut ansi);
    parser.process(&ansi);
    ansi
}

/// Resolves a `vt100::Color` (truecolor, 256/16 indexed palette, or terminal default) to sRGB.
pub fn resolve_vt_color(c: vt100::Color, fallback: (u8, u8, u8)) -> (u8, u8, u8) {
    match c {
        vt100::Color::Rgb(r, g, b) => (r, g, b),
        vt100::Color::Idx(i) => xterm256_to_rgb(i),
        vt100::Color::Default => fallback,
    }
}

/// Finds the first `(row, col)` (0-based) where `needle` appears on `screen`.
pub fn find_text_pos(screen: &vt100::Screen, needle: &str) -> Option<(u16, u16)> {
    let (rows, cols) = screen.size();
    let rows = rows.get();
    let cols = cols.get();
    for r in 0..rows {
        let mut line = String::with_capacity(usize::from(cols));
        let mut col_map = Vec::with_capacity(usize::from(cols));
        for c in 0..cols {
            let cell = screen.cell(r, c).expect("in-bounds cell");
            if cell.is_wide_continuation() {
                continue;
            }
            let s = cell.contents();
            col_map.push((line.len(), c));
            if s.is_empty() {
                line.push(' ');
            } else {
                line.push_str(s);
            }
        }
        if let Some(byte_idx) = line.find(needle)
            && let Some(&(_, col)) = col_map.iter().find(|&&(b, _)| b == byte_idx)
        {
            return Some((r, col));
        }
    }
    None
}

/// WCAG 2.1 contrast ratio (`1.0..=21.0`) between two RGB triples.
pub fn wcag_contrast(fg: (u8, u8, u8), bg: (u8, u8, u8)) -> f64 {
    f64::from(contrast_ratio(
        ColorRgba::rgb(fg.0, fg.1, fg.2),
        ColorRgba::rgb(bg.0, bg.1, bg.2),
    ))
}

/// Locates `needle` inside `screen` and asserts its first glyph has explicit RGB fg/bg with WCAG
/// contrast ratio `>= min_ratio`.
pub fn assert_text_contrast(screen: &vt100::Screen, needle: &str, min_ratio: f64, label: &str) {
    let pos = find_text_pos(screen, needle);
    assert!(
        pos.is_some(),
        "{label}: '{needle}' not found in screen:\n{}",
        screen.contents()
    );
    let (r, col) = pos.expect("checked above");
    let cell = screen.cell(r, col).expect("needle cell");
    let fg_opt = match cell.fgcolor() {
        vt100::Color::Rgb(r, g, b) => Some(ColorRgba::rgb(r, g, b)),
        _ => None,
    };
    assert!(
        fg_opt.is_some(),
        "{label}: expected RGB fg on '{needle}', got {:?}",
        cell.fgcolor()
    );
    let fg = fg_opt.expect("checked above");
    let bg_opt = match cell.bgcolor() {
        vt100::Color::Rgb(r, g, b) => Some(ColorRgba::rgb(r, g, b)),
        _ => None,
    };
    assert!(
        bg_opt.is_some(),
        "{label}: expected RGB bg on '{needle}', got {:?}",
        cell.bgcolor()
    );
    let bg = bg_opt.expect("checked above");
    let ratio = f64::from(contrast_ratio(fg, bg));
    assert!(
        ratio >= min_ratio,
        "{label}: contrast on '{needle}' too low ({ratio:.2}:1 < {min_ratio:.1}:1; fg={fg:?}, bg={bg:?})"
    );
}

/// Locates `needle` on `screen` and asserts its first non-space glyph meets `min_ratio` WCAG
/// contrast (handling `Rgb`, `Idx` 256/16 palettes, and `inverse()` cells). Returns the cell.
pub fn assert_vt_text_contrast<'a>(
    screen: &'a vt100::Screen,
    needle: &str,
    min_ratio: f32,
    default_fg: (u8, u8, u8),
    default_bg: (u8, u8, u8),
    label: &str,
) -> &'a vt100::Cell {
    let pos = find_text_pos(screen, needle);
    assert!(
        pos.is_some(),
        "{label}: '{needle}' not found in screen:\n{}",
        screen.contents()
    );
    let (r, start_col) = pos.expect("checked above");
    let offset = needle
        .chars()
        .position(|ch| !ch.is_whitespace())
        .unwrap_or(0) as u16;
    let cell = screen.cell(r, start_col + offset).expect("needle cell");
    let mut fg = resolve_vt_color(cell.fgcolor(), default_fg);
    let mut bg = resolve_vt_color(cell.bgcolor(), default_bg);
    if cell.inverse() {
        core::mem::swap(&mut fg, &mut bg);
    }
    let ratio = contrast_ratio(
        ColorRgba::rgb(fg.0, fg.1, fg.2),
        ColorRgba::rgb(bg.0, bg.1, bg.2),
    );
    assert!(
        ratio >= min_ratio,
        "{label}: contrast on '{needle}' too low ({ratio:.2}:1 < {min_ratio:.1}:1; fg={fg:?}, bg={bg:?}, inv={})\n{}",
        cell.inverse(),
        screen.contents()
    );
    cell
}

#[cfg(unix)]
mod unix_pty {
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    pub fn open_pty(cols: u16, rows: u16) -> io::Result<(File, OwnedFd)> {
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
                &raw mut ws,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `master` and `slave` are valid freshly opened fds from `openpty`; wrap in
        // `OwnedFd` immediately so no panic/error path can leak either descriptor.
        let (master_fd, slave_fd) =
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        // SAFETY: configuring `FD_CLOEXEC` and `O_NONBLOCK` on valid owned fds.
        unsafe {
            let _ = libc::fcntl(master_fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
            let _ = libc::fcntl(slave_fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
            let flags = libc::fcntl(master_fd.as_raw_fd(), libc::F_GETFL);
            if flags >= 0 {
                let _ = libc::fcntl(master_fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }
        Ok((File::from(master_fd), slave_fd))
    }

    pub fn resize_pty(master: &File, cols: u16, rows: u16) -> io::Result<()> {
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

    pub struct ChildGuard(pub std::process::Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn spawn_in_pty(slave: OwnedFd, args: &[&str], attach_ctty: bool) -> ChildGuard {
        use std::os::unix::process::CommandExt;
        let (slave_in, slave_out) = (slave.try_clone().expect("stdin"), slave.try_clone().expect("stdout"));
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_nativeview-tui-shell"));
        cmd.args(args)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .stdin(Stdio::from(slave_in))
            .stdout(Stdio::from(slave_out))
            .stderr(Stdio::from(slave));
        if attach_ctty {
            // SAFETY: `setsid` and `ioctl(0, TIOCSCTTY, 0)` are async-signal-safe.
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setsid() == -1 || libc::ioctl(libc::STDIN_FILENO, libc::TIOCSCTTY as _, 0) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        ChildGuard(cmd.spawn().expect("spawn nativeview-tui-shell"))
    }

    pub fn pump_until<F>(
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
                    let wait_ms = deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(10))
                        .as_millis() as libc::c_int;
                    let mut pfd = libc::pollfd {
                        fd: master.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    // SAFETY: `pfd` points to one valid `pollfd` for `master`'s open file descriptor.
                    let _ = unsafe { libc::poll(&mut pfd, 1, wait_ms.max(1)) };
                }
                Err(_) => break,
            }
        }
        pred(parser, raw_log)
    }

    /// Sends an SGR 1006 primary mouse click (`Down` + `Up`) at 0-based `(col, row)`.
    pub fn send_sgr_click(master: &mut File, col: u16, row: u16) {
        let seq = format!(
            "\x1b[<0;{};{}M\x1b[<0;{};{}m",
            col + 1,
            row + 1,
            col + 1,
            row + 1
        );
        master.write_all(seq.as_bytes()).expect("write SGR click");
        master.flush().expect("flush SGR click");
    }

    /// Sends an SGR 1006 primary mouse drag (`Down` at start -> `Drag` to end -> `Up` at end).
    pub fn send_sgr_drag(master: &mut File, x0: u16, y0: u16, x1: u16, y1: u16) {
        let seq = format!(
            "\x1b[<0;{};{}M\x1b[<32;{};{}M\x1b[<0;{};{}m",
            x0 + 1,
            y0 + 1,
            x1 + 1,
            y1 + 1,
            x1 + 1,
            y1 + 1
        );
        master.write_all(seq.as_bytes()).expect("write SGR drag");
        master.flush().expect("flush SGR drag");
    }

    /// Bundled live Unix PTY E2E session managing master FD, child guard, `vt100::Parser`,
    /// startup capability probe handshake, deterministic frame waits, and clean-exit verification.
    pub struct PtySession {
        pub master: File,
        pub child: ChildGuard,
        pub parser: vt100::Parser,
        pub raw_log: Vec<u8>,
        direct_sigwinch: bool,
    }

    impl PtySession {
        /// Opens a `cols × rows` PTY and spawns `nativeview-tui-shell <args...>` inside it.
        pub fn spawn_with_args(cols: u16, rows: u16, args: &[&str]) -> Self {
            let (master, slave) = open_pty(cols, rows).expect("openpty");
            let child = spawn_in_pty(slave, args, true);
            Self { master, child, parser: super::new_vt_parser(cols, rows), raw_log: Vec::new(), direct_sigwinch: false }
        }

        /// Opens a `cols × rows` PTY and spawns `nativeview-tui-shell --demo` inside it.
        pub fn spawn_demo(cols: u16, rows: u16) -> Self {
            Self::spawn_demo_with_args(cols, rows, &[])
        }

        /// Opens a `cols × rows` PTY and spawns `nativeview-tui-shell --demo <extra_args...>` inside it.
        pub fn spawn_demo_with_args(cols: u16, rows: u16, extra_args: &[&str]) -> Self {
            let mut args = Vec::with_capacity(1 + extra_args.len());
            args.push("--demo");
            args.extend_from_slice(extra_args);
            Self::spawn_with_args(cols, rows, &args)
        }

        /// Opens a `cols × rows` PTY, spawns `nativeview-tui-shell --demo` as a non-session-leader
        /// child (like a real shell running a foreground command so macOS does not revoke the TTY
        /// on child exit), and returns a cloned slave FD for post-exit `FIONREAD` inspection.
        pub fn spawn_demo_with_slave(cols: u16, rows: u16) -> (Self, OwnedFd) {
            let (master, slave) = open_pty(cols, rows).expect("openpty");
            let retained_slave = slave.try_clone().expect("clone retained slave");
            let child = spawn_in_pty(slave, &["--demo"], false);
            (
                Self { master, child, parser: super::new_vt_parser(cols, rows), raw_log: Vec::new(), direct_sigwinch: true },
                retained_slave,
            )
        }

        /// Writes `bytes` to the PTY master and flushes.
        pub fn write_bytes(&mut self, bytes: &[u8]) {
            self.master.write_all(bytes).expect("write PTY input");
            self.master.flush().expect("flush PTY input");
        }

        /// Pumps PTY output into `parser` and `raw_log` until `pred` returns `true` or `timeout`
        /// elapses.
        pub fn pump_until<F>(&mut self, timeout: Duration, pred: F) -> bool
        where
            F: FnMut(&vt100::Parser, &[u8]) -> bool,
        {
            pump_until(&mut self.master, &mut self.parser, &mut self.raw_log, timeout, pred)
        }

        /// Waits for the startup DA1 probe (`\x1b[c`) and replies with `reply`.
        pub fn answer_probe(&mut self, reply: &[u8]) {
            let saw_probe = self.pump_until(Duration::from_secs(3), |_, raw| {
                raw.windows(3).any(|w| w == b"\x1b[c")
            });
            assert!(saw_probe, "expected DA1 startup probe in PTY output");
            self.write_bytes(reply);
        }

        /// Writes `bytes` and waits deterministically for the host to emit fresh output bytes.
        pub fn send_and_wait_frame(&mut self, bytes: &[u8]) {
            let before = self.raw_log.len();
            self.write_bytes(bytes);
            let saw = self.pump_until(Duration::from_secs(2), |_, raw| raw.len() > before);
            if saw {
                return;
            }
            // Tells a host that hangs from one that saw the input and had nothing to draw.
            let (rows, cols) = self.parser.screen().size();
            self.resize(cols.get() + 2, rows.get());
            let answers_resize = self.pump_until(Duration::from_secs(2), |_, raw| raw.len() > before);
            panic!(
                "expected PTY output after sending {:?} (child: {:?}, answers a resize: {answers_resize}, last output: {}):\n{}",
                String::from_utf8_lossy(bytes),
                self.child.0.try_wait(),
                self.raw_log[before.saturating_sub(400)..].escape_ascii(),
                self.parser.screen().contents()
            );
        }

        /// Resizes both `vt100::Parser` and the kernel PTY (`TIOCSWINSZ` -> `SIGWINCH`).
        pub fn resize(&mut self, cols: u16, rows: u16) {
            self.parser.set_size(
                core::num::NonZeroU16::new(rows).expect("rows > 0"),
                core::num::NonZeroU16::new(cols).expect("cols > 0"),
            );
            resize_pty(&self.master, cols, rows).expect("TIOCSWINSZ");
            if self.direct_sigwinch {
                // SAFETY: delivering SIGWINCH directly when child is not the PTY session leader.
                unsafe {
                    let _ = libc::kill(self.child.0.id() as libc::pid_t, libc::SIGWINCH);
                }
            }
        }

        /// Sends an SGR 1006 click at 0-based `(col, row)`.
        pub fn send_sgr_click(&mut self, col: u16, row: u16) {
            send_sgr_click(&mut self.master, col, row);
        }

        /// Sends an SGR 1006 drag from `(x0, y0)` to `(x1, y1)`.
        pub fn send_sgr_drag(&mut self, x0: u16, y0: u16, x1: u16, y1: u16) {
            send_sgr_drag(&mut self.master, x0, y0, x1, y1);
        }

        /// Sends `trigger` (e.g. `b"\x1b"` or `b"\x03"`), pumps output until the child exits
        /// cleanly with status 0, drains trailing teardown bytes, and returns the teardown slice.
        pub fn wait_clean_exit(&mut self, trigger: &[u8]) -> &[u8] {
            let pre_exit_len = self.raw_log.len();
            self.write_bytes(trigger);
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut exited = None;
            while Instant::now() < deadline {
                let _ = self.pump_until(Duration::from_millis(30), |_, _| false);
                if let Some(status) = self.child.0.try_wait().expect("try_wait") {
                    exited = Some(status);
                    break;
                }
            }
            let status = exited.expect("nativeview-tui-shell did not exit cleanly");
            assert!(status.success(), "expected clean exit 0, got {status:?}");
            let _ = self.pump_until(Duration::from_millis(100), |_, _| false);
            &self.raw_log[pre_exit_len..]
        }
    }

    /// Runs as a POSIX job-control session leader on a PTY slave, spawning
    /// `nativeview-tui-shell --demo` into its own non-orphaned foreground process group and
    /// reporting `PID`, `STOPPED`, `CONTINUED`, and `EXITED` status lines over `ctl_fd`.
    pub fn run_demo_job_leader(ctl_fd: RawFd) {
        use std::os::unix::process::CommandExt;

        // SAFETY: ignoring job-control stop signals in the session leader (matching sh/zsh).
        unsafe {
            libc::signal(libc::SIGTTOU, libc::SIG_IGN);
            libc::signal(libc::SIGTTIN, libc::SIG_IGN);
            libc::signal(libc::SIGTSTP, libc::SIG_IGN);
        }

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_nativeview-tui-shell"));
        cmd.arg("--demo")
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor");
        // SAFETY: resetting ignored job-control signals to SIG_DFL and moving child into its own
        // process group before exec (all async-signal-safe).
        unsafe {
            cmd.pre_exec(|| {
                libc::signal(libc::SIGTTOU, libc::SIG_DFL);
                libc::signal(libc::SIGTTIN, libc::SIG_DFL);
                libc::signal(libc::SIGTSTP, libc::SIG_DFL);
                if libc::setpgid(0, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = cmd.spawn().expect("job leader spawn demo");
        let child_pid = child.id() as libc::pid_t;
        // SAFETY: assigning child's process group and making it the PTY foreground group.
        unsafe {
            let _ = libc::setpgid(child_pid, child_pid);
            let _ = libc::tcsetpgrp(libc::STDIN_FILENO, child_pid);
        }

        // SAFETY: `ctl_fd` is an inherited pipe write fd owned exclusively by this leader process.
        let mut ctl = File::from(unsafe { OwnedFd::from_raw_fd(ctl_fd) });
        let _ = writeln!(ctl, "PID:{child_pid}");
        let _ = ctl.flush();

        loop {
            let mut status: libc::c_int = 0;
            // SAFETY: blocking wait for stop or exit of our direct child `child_pid`.
            let r = unsafe { libc::waitpid(child_pid, &mut status, libc::WUNTRACED) };
            if r < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if r == 0 {
                continue;
            }
            if libc::WIFSTOPPED(status) {
                let sig = libc::WSTOPSIG(status);
                let _ = writeln!(ctl, "STOPPED:{sig}");
                let _ = ctl.flush();
            } else if libc::WIFEXITED(status) {
                let code = libc::WEXITSTATUS(status);
                let _ = writeln!(ctl, "EXITED:{code}");
                let _ = ctl.flush();
                break;
            } else if libc::WIFSIGNALED(status) {
                let sig = libc::WTERMSIG(status);
                let _ = writeln!(ctl, "SIGNALED:{sig}");
                let _ = ctl.flush();
                break;
            }
        }
        let _ = child.wait();
    }

    /// PTY session running `nativeview-tui-shell --demo` inside a non-orphaned POSIX job-control
    /// foreground process group so `SIGTSTP`/`SIGCONT` behave identically to an interactive shell.
    pub struct PtyJobSession {
        pub pty: PtySession,
        pub demo_pid: libc::pid_t,
        ctl_rx: File,
        ctl_buf: String,
    }

    impl PtyJobSession {
        pub fn spawn_demo(cols: u16, rows: u16, exact_test_name: &str) -> Self {
            use std::os::unix::process::CommandExt;

            let (master, slave) = open_pty(cols, rows).expect("openpty");
            let mut fds = [0 as RawFd; 2];
            // SAFETY: `libc::pipe` initializes `fds[0]` (read) and `fds[1]` (write) on success.
            assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0, "pipe failed");
            // SAFETY: freshly opened pipe fds.
            let (ctl_rx_owned, ctl_tx_owned) =
                unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
            // SAFETY: parent read end is CLOEXEC + NONBLOCK; write end is inherited by job leader.
            unsafe {
                let _ = libc::fcntl(ctl_rx_owned.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
                let fl = libc::fcntl(ctl_rx_owned.as_raw_fd(), libc::F_GETFL);
                if fl >= 0 {
                    let _ = libc::fcntl(
                        ctl_rx_owned.as_raw_fd(),
                        libc::F_SETFL,
                        fl | libc::O_NONBLOCK,
                    );
                }
            }

            let slave_in = slave.try_clone().expect("clone slave in");
            let slave_out = slave.try_clone().expect("clone slave out");
            let mut cmd = Command::new(std::env::current_exe().expect("current_exe"));
            cmd.args(["--exact", exact_test_name, "--nocapture"])
                .env("NV_PTY_JOB_CTL_FD", ctl_tx_owned.as_raw_fd().to_string())
                .stdin(Stdio::from(slave_in))
                .stdout(Stdio::from(slave_out))
                .stderr(Stdio::from(slave));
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
            let leader = ChildGuard(cmd.spawn().expect("spawn job leader"));
            drop(ctl_tx_owned);

            let mut job = Self {
                pty: PtySession {
                    master,
                    child: leader,
                    parser: super::new_vt_parser(cols, rows),
                    raw_log: Vec::new(),
                    direct_sigwinch: false,
                },
                demo_pid: 0,
                ctl_rx: File::from(ctl_rx_owned),
                ctl_buf: String::new(),
            };
            let line = job
                .next_event(Duration::from_secs(5))
                .expect("job leader must report PID");
            job.demo_pid = line
                .strip_prefix("PID:")
                .expect("PID prefix")
                .parse()
                .expect("numeric demo pid");
            job
        }

        /// Pumps PTY output while waiting for the next newline-delimited status event from the
        /// job leader (`STOPPED:<sig>`, `CONTINUED`, `EXITED:<code>`). Clears `demo_pid` once the
        /// child exits or is signaled so `Drop` never signals a reaped/recycled PID.
        pub fn next_event(&mut self, timeout: Duration) -> Option<String> {
            let deadline = Instant::now() + timeout;
            let mut buf = [0u8; 256];
            let take_line = |ctl_buf: &mut String, demo_pid: &mut libc::pid_t| {
                let nl = ctl_buf.find('\n')?;
                let line = ctl_buf[..nl].trim_end_matches('\r').to_owned();
                ctl_buf.drain(..=nl);
                if line.starts_with("EXITED:") || line.starts_with("SIGNALED:") {
                    *demo_pid = 0;
                }
                Some(line)
            };
            while Instant::now() < deadline {
                if let Some(line) = take_line(&mut self.ctl_buf, &mut self.demo_pid) {
                    return Some(line);
                }
                let _ = self.pty.pump_until(Duration::from_millis(15), |_, _| false);
                match self.ctl_rx.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => self.ctl_buf.push_str(&String::from_utf8_lossy(&buf[..n])),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(_) => break,
                }
            }
            take_line(&mut self.ctl_buf, &mut self.demo_pid)
        }
    }

    impl Drop for PtyJobSession {
        fn drop(&mut self) {
            if self.demo_pid > 0 {
                // SAFETY: ensuring the foreground demo job cannot outlive the test on failure.
                unsafe {
                    libc::kill(self.demo_pid, libc::SIGKILL);
                }
            }
        }
    }
}

#[cfg(unix)]
#[allow(unused_imports)]
pub use unix_pty::*;
