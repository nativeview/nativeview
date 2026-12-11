//! Shared Unix PTY harness, `vt100` popup helpers, and WCAG SGR contrast helpers for
//! `nativeview-tui-shell` integration tests.

#![allow(dead_code)]

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{contrast_ratio, xterm256_to_rgb, TuiBackend};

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
                &mut ws,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `master` and `slave` are valid open fds returned by `openpty`.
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

    pub fn spawn_demo_in_pty(slave: OwnedFd) -> ChildGuard {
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
                    std::thread::sleep(Duration::from_millis(10));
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
}

#[cfg(unix)]
#[allow(unused_imports)]
pub use unix_pty::*;
