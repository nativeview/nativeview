//! Unit tests and `vt100` emulator equivalence tests for [`super::AnsiFlusher`],
//! shortest-byte cursor movement, `EL` (`\x1b[K`), hardware cursor blink, and `OSC 12` / `OSC 112`.

use std::num::NonZeroU16;

use nativeview_abi::ColorRgba;
use nativeview_compositor::{CompositorScene, LocalPaintOp, ReplaySink};
use nativeview_engine::LayoutRect;

use crate::cell::{CellAttrs, CellBuffer, CellFlags, CellGrid};
use crate::color::{ColorDepth, TermColor};
use crate::paint::CellReplaySink;
use crate::table_system::TuiPainter;
use crate::terminal::tty::LEAVE_TUI_MODES;
use crate::units::{CellMetrics, CellRect};

use super::cursor::{write_cup, write_move_cursor};
use super::{
    detect_bce_with, write_osc8, write_sgr_transition, AnsiFlusher, CursorShape, HardwareCursor,
};

fn new_vt(rows: u16, cols: u16) -> vt100::Parser {
    vt100::Parser::new(NonZeroU16::new(rows).unwrap(), NonZeroU16::new(cols).unwrap(), 0)
}

/// Reference naive `CUP`-only flusher (no shortest-byte cursor moves, no `EL`) used as an oracle
/// for `vt100` terminal-grid equivalence tests.
fn flush_naive_cup(
    buf: &CellBuffer,
    depth: ColorDepth,
    cursor: Option<HardwareCursor>,
    out: &mut Vec<u8>,
) {
    let mut diff = buf.diff_iter().peekable();
    if diff.peek().is_some() {
        out.extend_from_slice(b"\x1b[?25l");
        if buf.force_full() {
            out.extend_from_slice(b"\x1b[0m");
        }
        let (mut cur_fg, mut cur_bg, mut cur_attrs) =
            (TermColor::Reset, TermColor::Reset, CellAttrs::NONE);
        let mut cur_uri: Option<&str> = None;
        for u in diff {
            write_cup(out, u.y, u.x);
            if cur_uri != u.uri {
                write_osc8(out, u.uri);
                cur_uri = u.uri;
            }
            let fg = if u.cell.raster_id != 0 {
                u.cell.fg
            } else {
                u.cell.fg.downgrade(depth)
            };
            let bg = u.cell.bg.downgrade(depth);
            let attrs = u.cell.attrs;
            if fg != cur_fg || bg != cur_bg || attrs != cur_attrs {
                write_sgr_transition(out, cur_fg, cur_bg, cur_attrs, fg, bg, attrs);
                cur_fg = fg;
                cur_bg = bg;
                cur_attrs = attrs;
            }
            out.extend_from_slice(u.glyph.as_bytes());
        }
        if cur_uri.is_some() {
            write_osc8(out, None);
        }
        if cur_fg != TermColor::Reset || cur_bg != TermColor::Reset || !cur_attrs.is_empty() {
            out.extend_from_slice(b"\x1b[0m");
        }
    }
    if let Some(hw) = cursor {
        if hw.visible {
            write_cup(out, hw.row, hw.col);
            out.extend_from_slice(b"\x1b[?25h");
        } else {
            out.extend_from_slice(b"\x1b[?25l");
        }
    }
}

/// Asserts two `vt100::Screen` instances are visually cell-for-cell identical (glyphs, colors,
/// attributes, wide-char flags, cursor position, and cursor visibility).
fn assert_screens_equivalent(
    opt: &vt100::Screen,
    naive: &vt100::Screen,
    cols: u16,
    rows: u16,
    label: &str,
) {
    assert_eq!(opt.cursor_position(), naive.cursor_position(), "{label}: cursor pos");
    assert_eq!(opt.hide_cursor(), naive.hide_cursor(), "{label}: cursor visibility");
    for y in 0..rows {
        for x in 0..cols {
            let a = opt.cell(y, x).expect("opt cell");
            let b = naive.cell(y, x).expect("naive cell");
            let a_blank = a.contents().is_empty() || a.contents() == " ";
            let b_blank = b.contents().is_empty() || b.contents() == " ";
            if a_blank && b_blank {
                assert_eq!(
                    (a.bgcolor(), a.underline(), a.inverse(), a.is_wide(), a.is_wide_continuation()),
                    (b.bgcolor(), b.underline(), b.inverse(), b.is_wide(), b.is_wide_continuation()),
                    "{label}: blank cell mismatch at ({x},{y})"
                );
            } else {
                assert_eq!(
                    (a.contents(), a.fgcolor(), a.bgcolor(), a.bold(), a.dim(), a.italic(), a.underline(), a.inverse(), a.is_wide(), a.is_wide_continuation()),
                    (b.contents(), b.fgcolor(), b.bgcolor(), b.bold(), b.dim(), b.italic(), b.underline(), b.inverse(), b.is_wide(), b.is_wide_continuation()),
                    "{label}: cell mismatch at ({x},{y})"
                );
            }
        }
    }
}

#[test]
fn flusher_emits_mode_2026_osc8_sgr_and_wide_cursor_tracking() {
    let mut buf = CellBuffer::new(6, 1);
    let uri_id = buf.curr_mut().intern_uri("https://nativeview.org");
    let fg = TermColor::Rgb(255, 128, 0);
    let bg = TermColor::Rgb(10, 20, 30);
    buf.curr_mut().set_grapheme(0, 0, "界", 2, fg, bg, CellAttrs::BOLD, uri_id);
    buf.curr_mut().set_grapheme(2, 0, "A", 1, fg, bg, CellAttrs::BOLD, 0);

    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();
    let n = flusher.flush(
        &buf,
        Some(HardwareCursor { col: 3, row: 0, visible: true, shape: CursorShape::Bar, blink: false, color: None }),
        &mut out,
    );
    assert!(n >= 2);
    let s = std::str::from_utf8(&out).expect("valid utf8");
    assert!(s.starts_with("\x1b[?2026h") && s.ends_with("\x1b[?2026l"), "sync framing: {s:?}");
    assert!(s.contains("\x1b]8;;https://nativeview.org\x1b\\"), "OSC 8 open: {s:?}");
    assert!(s.contains("\x1b]8;;\x1b\\"), "OSC 8 close: {s:?}");
    // Because wide char "界" advanced cur_x from 0 to 2, writing "A" at col 2 must NOT emit CUP!
    assert!(!s.contains("\x1b[1;3H"), "redundant CUP after wide glyph: {s:?}");
    assert!(s.contains("\x1b[6 q\x1b[?25h"), "missing hardware cursor bar: {s:?}");

    let mut parser = new_vt(1, 6);
    parser.process(&out);
    assert_eq!(parser.screen().cursor_position(), (0, 3));
    assert!(!parser.screen().hide_cursor());
    assert_eq!(parser.screen().cell(0, 0).unwrap().contents(), "界");
    assert_eq!(parser.screen().cell(0, 2).unwrap().contents(), "A");
}

#[test]
fn flusher_downgrades_to_256_16_and_no_color() {
    let mut buf = CellBuffer::new(1, 1);
    buf.curr_mut().set_char(
        0,
        0,
        'X',
        TermColor::Rgb(255, 0, 0),
        TermColor::Rgb(0, 0, 255),
        CellAttrs::NONE,
    );

    let mut out = Vec::new();
    AnsiFlusher::new(ColorDepth::Ansi256).flush(&buf, None, &mut out);
    let s256 = std::str::from_utf8(&out).expect("utf8");
    assert!(s256.contains("38;5;196") && s256.contains("48;5;21"), "ansi256: {s256:?}");

    out.clear();
    AnsiFlusher::new(ColorDepth::Ansi16).flush(&buf, None, &mut out);
    let s16 = std::str::from_utf8(&out).expect("utf8");
    assert!(s16.contains("\x1b[91;44m") || s16.contains("\x1b[31;44m"), "ansi16: {s16:?}");

    out.clear();
    AnsiFlusher::new(ColorDepth::NoColor).flush(&buf, None, &mut out);
    let s0 = std::str::from_utf8(&out).expect("utf8");
    assert!(!s0.contains("38;") && !s0.contains("48;"), "NoColor: {s0:?}");
}

#[test]
fn osc8_rejects_control_bytes_and_cursor_hides_on_blur_with_zero_dirty_cells() {
    let mut buf = CellBuffer::new(4, 1);
    assert_eq!(buf.curr_mut().intern_uri("https://evil.example/\x1b]52;c;abc\x07"), 0);
    let mut raw = Vec::new();
    write_osc8(&mut raw, Some("https://ok.example/\x1b\x07\x7f\u{009b}end"));
    assert_eq!(raw, b"\x1b]8;;https://ok.example/end\x1b\\");

    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();
    let hw_vis = HardwareCursor { col: 0, row: 0, visible: true, shape: CursorShape::Bar, blink: false, color: None };
    flusher.flush(&buf, Some(hw_vis), &mut out);
    buf.commit_present();

    out.clear();
    assert_eq!(flusher.flush(&buf, Some(hw_vis), &mut out), 0);
    assert!(out.is_empty(), "unchanged visible cursor on idle frame must emit 0 bytes");

    out.clear();
    assert_eq!(flusher.flush(&buf, None, &mut out), 0);
    assert!(std::str::from_utf8(&out).unwrap().contains("\x1b[?25l"));

    out.clear();
    flusher.flush(&buf, None, &mut out);
    assert!(out.is_empty());

    out.clear();
    flusher.flush(&buf, Some(HardwareCursor { visible: false, shape: CursorShape::Bar, ..HardwareCursor::default() }), &mut out);
    assert!(out.is_empty());
}

#[test]
fn move_cursor_emits_shortest_bytes_with_xenl_and_windows_safety() {
    let mv = |cx, cy, dx, dy, w, abs| {
        let mut out = Vec::new();
        write_move_cursor(&mut out, cx, cy, dx, dy, w, abs);
        String::from_utf8(out).expect("utf8")
    };

    // Same-row moves (`cur_x < width`).
    assert_eq!(mv(Some(5), Some(2), 5, 2, 80, true), "");
    assert_eq!(mv(Some(10), Some(2), 0, 2, 80, true), "\r");
    assert_eq!(mv(Some(10), Some(2), 9, 2, 80, true), "\x08");
    assert_eq!(mv(Some(10), Some(2), 8, 2, 80, true), "\x08\x08");
    assert_eq!(mv(Some(10), Some(2), 7, 2, 80, true), "\x08\x08\x08");
    assert_eq!(mv(Some(50), Some(2), 45, 2, 80, true), "\x1b[5D");
    assert_eq!(mv(Some(50), Some(2), 1, 2, 80, true), "\x1b[2G"); // CHA (4B) < CUB 49 (5B)
    assert_eq!(mv(Some(10), Some(2), 11, 2, 80, true), "\x1b[C");
    assert_eq!(mv(Some(10), Some(2), 15, 2, 80, true), "\x1b[5C");

    // Cross-row moves (`cur_x < width`).
    assert_eq!(mv(Some(15), Some(2), 0, 3, 80, true), "\r\n");
    assert_eq!(mv(Some(15), Some(2), 15, 3, 80, true), "\x1b[B"); // Windows-safe: never bare `\n`
    assert_eq!(mv(Some(15), Some(20), 15, 0, 80, true), "\x1b[d"); // VPA (3B) < CUU 20 (5B)
    assert_eq!(mv(Some(15), Some(20), 15, 19, 80, true), "\x1b[A"); // CUU (3B) < VPA 20 (5B)
    assert_eq!(mv(Some(50), Some(20), 49, 21, 80, true), "\x1b[B\x08"); // 4B < CUP 8B
    assert_eq!(mv(Some(50), Some(20), 1, 21, 80, true), "\r\n\x1b[C"); // 5B < CUP 7B
    assert_eq!(mv(Some(0), Some(0), 70, 20, 80, true), "\x1b[21;71H");
    assert_eq!(mv(None, None, 0, 0, 80, true), "\x1b[H");
    assert_eq!(mv(None, None, 0, 4, 80, true), "\x1b[5H");

    // Pending-wrap (`cur_x >= width`) safety: forbid `\b`, `CUB`, `CUF`, `CUD`, `VPA`, bare `\n`.
    assert_eq!(mv(Some(80), Some(2), 0, 2, 80, true), "\r");
    assert_eq!(mv(Some(80), Some(2), 0, 3, 80, true), "\r\n");
    assert_eq!(mv(Some(80), Some(2), 79, 2, 80, true), "\x1b[80G"); // CHA, never `\b`
    assert_eq!(mv(Some(80), Some(2), 79, 3, 80, true), "\x1b[4;80H"); // CUP, never `CUD`/`VPA`
    assert_eq!(mv(Some(80), Some(2), 10, 5, 80, true), "\x1b[6;11H");

    // Exhaustive safety invariant check across all combinations on a 12x6 grid.
    let width = 12u16;
    for cy in 0..6u16 {
        for cx in 0..=width {
            for dy in 0..6u16 {
                for dx in 0..width {
                    let s = mv(Some(cx), Some(cy), dx, dy, width, true);
                    let bytes = s.as_bytes();
                    for (i, &b) in bytes.iter().enumerate() {
                        if b == b'\n' {
                            assert!(
                                i > 0 && bytes[i - 1] == b'\r',
                                "bare LF for ({cx},{cy})->({dx},{dy}): {s:?}"
                            );
                        }
                    }
                    if cx >= width {
                        assert!(
                            !s.contains('\x08')
                                && !s.contains('A')
                                && !s.contains('B')
                                && !s.contains('C')
                                && !s.contains('D')
                                && !s.contains('d'),
                            "forbidden seq in xenl ({cx},{cy})->({dx},{dy}): {s:?}"
                        );
                    }
                    let inline_s = mv(Some(cx), Some(cy), dx, dy, width, false);
                    assert!(
                        !inline_s.contains('H') && !inline_s.contains('d'),
                        "inline emitted abs row move ({cx},{cy})->({dx},{dy}): {inline_s:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn el_optimization_respects_threshold_bce_attrs_osc8_and_skip() {
    let bg_blue = TermColor::Rgb(15, 23, 42);

    // 1. >= 4 dirty blank cells with uniform bg -> emits `\x1b[K` after closing OSC 8 & attrs.
    let mut buf = CellBuffer::new(12, 1);
    let uri = buf.curr_mut().intern_uri("https://nativeview.org");
    buf.curr_mut().set_grapheme(0, 0, "A", 1, TermColor::Rgb(255, 255, 255), bg_blue, CellAttrs::BOLD, uri);
    for x in 1..12 {
        buf.curr_mut().fill_cell_bg(x, 0, bg_blue);
    }
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();
    assert_eq!(flusher.flush(&buf, None, &mut out), 12);
    let s = std::str::from_utf8(&out).expect("utf8");
    let osc8_close = s.find("\x1b]8;;\x1b\\").expect("OSC 8 close before EL");
    let el_pos = s.find("\x1b[K").expect("expected EL for 11 dirty blank cells");
    assert!(osc8_close < el_pos && s[osc8_close..el_pos].contains("\x1b[0"), "{s:?}");

    // 2. < 4 dirty cells on incremental frame -> must NOT emit `\x1b[K`.
    buf.commit_present();
    for x in 9..12 {
        buf.curr_mut().fill_cell_bg(x, 0, TermColor::Reset);
    }
    out.clear();
    assert_eq!(flusher.flush(&buf, None, &mut out), 3);
    assert!(!std::str::from_utf8(&out).unwrap().contains("\x1b[K"));

    // 3. Non-BCE disables EL for colored bg, still allows Reset bg.
    let mut buf2 = CellBuffer::new(10, 1);
    for x in 0..10 {
        buf2.curr_mut().fill_cell_bg(x, 0, bg_blue);
    }
    let mut flusher_nobce = AnsiFlusher::new(ColorDepth::TrueColor);
    flusher_nobce.set_bce_supported(false);
    assert!(!flusher_nobce.bce_supported());
    out.clear();
    flusher_nobce.flush(&buf2, None, &mut out);
    assert!(!std::str::from_utf8(&out).unwrap().contains("\x1b[K"));

    let buf_reset = CellBuffer::new(10, 1);
    out.clear();
    flusher_nobce.flush(&buf_reset, None, &mut out);
    assert!(std::str::from_utf8(&out).unwrap().contains("\x1b[K"));

    // 4. `CellFlags::SKIP` in tail suppresses EL.
    let mut buf_skip = CellBuffer::new(10, 1);
    buf_skip.curr_mut().get_mut(8, 0).unwrap().flags = CellFlags::SKIP;
    out.clear();
    flusher.flush(&buf_skip, None, &mut out);
    assert!(!std::str::from_utf8(&out).unwrap().contains("\x1b[K"));

    // 5. BCE environment detection.
    assert!(!detect_bce_with(|k| (k == "TERM").then(|| "screen-256color".into())));
    assert!(!detect_bce_with(|k| (k == "TERM").then(|| "SCREEN".into())));
    assert!(!detect_bce_with(|k| (k == "TERM").then(|| "dumb".into())));
    assert!(!detect_bce_with(|k| (k == "TERM").then(|| "unknown".into())));
    assert!(!detect_bce_with(|k| (k == "TERM").then(|| "UNKNOWN".into())));
    assert!(!detect_bce_with(|k| (k == "TERM").then(String::new)));
    assert!(!detect_bce_with(|_| None));
    assert!(detect_bce_with(|k| (k == "TERM").then(|| "xterm-256color".into())));
    assert!(detect_bce_with(|k| (k == "TERM").then(|| "tmux-256color".into())));
    assert!(detect_bce_with(|k| (k == "WT_SESSION").then(|| "1".into())));
    assert!(detect_bce_with(|k| match k {
        "TERM" => Some(String::new()),
        "WT_SESSION" => Some("1".into()),
        _ => None,
    }));
    assert!(detect_bce_with(|k| match k {
        "TERM" => Some(String::new()),
        "COLORTERM" => Some("truecolor".into()),
        _ => None,
    }));
}

#[test]
fn hardware_cursor_blink_decscusr_and_osc12_diffing() {
    assert_eq!(CursorShape::Default.decscusr_code(false), 0);
    assert_eq!(CursorShape::Default.decscusr_code(true), 0);
    assert_eq!(CursorShape::Block.decscusr_code(false), 2);
    assert_eq!(CursorShape::Block.decscusr_code(true), 1);
    assert_eq!(CursorShape::Underline.decscusr_code(false), 4);
    assert_eq!(CursorShape::Underline.decscusr_code(true), 3);
    assert_eq!(CursorShape::Bar.decscusr_code(false), 6);
    assert_eq!(CursorShape::Bar.decscusr_code(true), 5);

    let mut buf = CellBuffer::new(8, 2);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();
    let mut hw = HardwareCursor { col: 2, row: 1, visible: true, shape: CursorShape::Bar, blink: false, color: Some(ColorRgba::rgb(0x38, 0xbd, 0xf8)) };
    flusher.flush(&buf, Some(hw), &mut out);
    buf.commit_present();
    let s1 = std::str::from_utf8(&out).unwrap();
    assert!(s1.contains("\x1b[6 q") && s1.contains("\x1b]12;#38bdf8\x1b\\"), "{s1:?}");

    // Idle frame with identical cursor -> 0 bytes.
    out.clear();
    flusher.flush(&buf, Some(hw), &mut out);
    assert!(out.is_empty());

    // Toggle blink only -> DECSCUSR 5, no redundant OSC 12.
    hw.blink = true;
    out.clear();
    flusher.flush(&buf, Some(hw), &mut out);
    let s2 = std::str::from_utf8(&out).unwrap();
    assert!(s2.contains("\x1b[5 q") && !s2.contains("\x1b]12;"), "{s2:?}");

    // Change color -> new OSC 12; return to None -> OSC 112 reset.
    hw.color = Some(ColorRgba::rgb(0x0a, 0x0b, 0x0c));
    out.clear();
    flusher.flush(&buf, Some(hw), &mut out);
    assert!(std::str::from_utf8(&out).unwrap().contains("\x1b]12;#0a0b0c\x1b\\"));

    hw.color = None;
    out.clear();
    flusher.flush(&buf, Some(hw), &mut out);
    assert!(std::str::from_utf8(&out).unwrap().contains("\x1b]112\x1b\\"));

    // Blur while custom color is active -> OSC 112 + hide.
    hw.color = Some(ColorRgba::rgb(0xff, 0x00, 0x80));
    out.clear();
    flusher.flush(&buf, Some(hw), &mut out);
    out.clear();
    flusher.flush(&buf, None, &mut out);
    let s5 = std::str::from_utf8(&out).unwrap();
    assert!(s5.contains("\x1b]112\x1b\\") && s5.contains("\x1b[?25l"), "{s5:?}");

    // Teardown includes OSC 112.
    assert!(LEAVE_TUI_MODES.windows(7).any(|w| w == b"\x1b]112\x1b\\"));
}

#[test]
fn caret_color_captured_by_replay_sink_and_tui_painter() {
    let mut grid = CellGrid::new(8, 2);
    let scene = CompositorScene::new();
    let mut sink = CellReplaySink::new(&mut grid, CellMetrics::default(), true);
    let caret_rgb = ColorRgba::rgb(0x38, 0xbd, 0xf8);
    sink.paint_local_op(
        &scene,
        LocalPaintOp::FillSnappedRect {
            local_rect: LayoutRect { x: 8.0, y: 0.0, width: 2.0, height: 16.0 },
            min_local_x: 0.0,
            max_local_x: f32::INFINITY,
            color: caret_rgb,
        },
        0.0, 0.0, 64.0, 32.0,
    );
    assert_eq!(sink.last_caret(), Some((1, 0)));
    assert_eq!(sink.last_caret_color(), Some(caret_rgb));

    let mut painter = TuiPainter::new(
        &mut grid, 0, 0, 8, 2, CellRect::new(0, 0, 8, 2), CellMetrics::default(),
        true, 1.0, ColorRgba::WHITE, true, true, false, false,
    );
    painter.set_caret(3, 1);
    painter.set_caret_color(Some(ColorRgba::rgb(0xf4, 0x3f, 0x5e)));
    assert_eq!(painter.caret(), Some((3, 1)));
    assert_eq!(painter.caret_color(), Some(ColorRgba::rgb(0xf4, 0x3f, 0x5e)));
}

#[test]
fn vt100_equivalence_wide_chars_xenl_colors_osc8_and_sparse_diffs() {
    let (cols, rows) = (20u16, 8u16);
    for bce in [true, false] {
        for depth in [
            ColorDepth::TrueColor,
            ColorDepth::Ansi256,
            ColorDepth::Ansi16,
            ColorDepth::NoColor,
        ] {
            let mut buf = CellBuffer::new(cols, rows);
            let mut flusher = AnsiFlusher::new(depth);
            flusher.set_bce_supported(bce);
            let (mut vt_opt, mut vt_naive) = (new_vt(rows, cols), new_vt(rows, cols));
            let (mut opt_out, mut naive_out) = (Vec::new(), Vec::new());

            let mut step = |buf: &mut CellBuffer, cursor: Option<HardwareCursor>, label: &str| {
                opt_out.clear();
                naive_out.clear();
                flusher.flush(buf, cursor, &mut opt_out);
                flush_naive_cup(buf, depth, cursor, &mut naive_out);
                vt_opt.process(&opt_out);
                vt_naive.process(&naive_out);
                assert_screens_equivalent(
                    vt_opt.screen(),
                    vt_naive.screen(),
                    cols,
                    rows,
                    &format!("{label} (depth={depth:?}, bce={bce})"),
                );
                buf.commit_present();
            };

            let uri = buf.curr_mut().intern_uri("https://nativeview.org/tui");
            let bg1 = TermColor::Rgb(15, 23, 42);
            let bg2 = TermColor::Rgb(30, 58, 138);
            for y in 0..rows {
                let row_bg = if y % 2 == 0 { bg1 } else { TermColor::Reset };
                for x in 0..cols {
                    buf.curr_mut().fill_cell_bg(x, y, row_bg);
                }
            }
            for y in [0, 1, rows - 1] {
                buf.curr_mut().set_char(cols - 1, y, 'R', TermColor::Rgb(255, 200, 0), bg2, CellAttrs::BOLD);
            }
            buf.curr_mut().set_grapheme(0, 2, "界", 2, TermColor::Rgb(255, 100, 50), bg1, CellAttrs::UNDERLINE, uri);
            buf.curr_mut().set_grapheme(2, 2, "漢", 2, TermColor::Rgb(100, 255, 150), bg1, CellAttrs::ITALIC, uri);
            buf.curr_mut().set_grapheme(cols - 2, 3, "語", 2, TermColor::Rgb(200, 200, 255), bg2, CellAttrs::NONE, 0);
            step(
                &mut buf,
                Some(HardwareCursor {
                    col: 4,
                    row: 2,
                    visible: true,
                    shape: CursorShape::Bar,
                    blink: true,
                    color: Some(ColorRgba::rgb(0x38, 0xbd, 0xf8)),
                }),
                "frame1_full",
            );

            buf.curr_mut().set_char(0, 2, 'x', TermColor::Rgb(240, 240, 240), bg1, CellAttrs::NONE);
            for x in 1..cols {
                buf.curr_mut().fill_cell_bg(x, 2, bg1);
            }
            for x in 0..cols {
                buf.curr_mut().fill_cell_bg(x, 3, TermColor::Reset);
            }
            buf.curr_mut().set_char(cols - 1, 0, 'Z', TermColor::Rgb(0, 255, 128), bg1, CellAttrs::REVERSE);
            buf.curr_mut().set_char(0, 1, 'L', TermColor::Rgb(255, 255, 255), TermColor::Reset, CellAttrs::NONE);
            buf.curr_mut().set_char(5, 5, 'M', TermColor::Rgb(255, 0, 255), bg2, CellAttrs::STRIKE);
            step(
                &mut buf,
                Some(HardwareCursor {
                    col: cols - 1,
                    row: rows - 1,
                    visible: true,
                    shape: CursorShape::Block,
                    blink: false,
                    color: None,
                }),
                "frame2_sparse_and_el",
            );

            // Deterministic pseudo-random multi-frame fuzzing (wide glyphs, xenl, EL, cursors).
            let mut seed = 0x5EED_CAFE_1234_5678u64;
            let mut next_u32 = || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 32) as u32
            };
            let palette = [
                TermColor::Reset,
                TermColor::Rgb(15, 23, 42),
                TermColor::Rgb(248, 250, 252),
                TermColor::Rgb(56, 189, 248),
                TermColor::Rgb(244, 63, 94),
            ];
            let glyphs = [" ", "A", "b", "9", "界", "漢", "─", "┃"];
            for frame in 3..25u32 {
                let clear_y = (next_u32() as u16) % rows;
                let clear_x = (next_u32() as u16) % (cols / 2);
                let clear_bg = palette[(next_u32() as usize) % palette.len()];
                for x in clear_x..cols {
                    buf.curr_mut().fill_cell_bg(x, clear_y, clear_bg);
                }
                for _ in 0..12 {
                    let x = (next_u32() as u16) % cols;
                    let y = (next_u32() as u16) % rows;
                    let g = glyphs[(next_u32() as usize) % glyphs.len()];
                    let w = if g == "界" || g == "漢" { 2 } else { 1 };
                    let fg = palette[(next_u32() as usize) % palette.len()];
                    let bg = palette[(next_u32() as usize) % palette.len()];
                    let attrs = match next_u32() % 5 {
                        0 => CellAttrs::NONE,
                        1 => CellAttrs::BOLD,
                        2 => CellAttrs::ITALIC,
                        3 => CellAttrs::UNDERLINE,
                        _ => CellAttrs::REVERSE,
                    };
                    buf.curr_mut().set_grapheme(x, y, g, w, fg, bg, attrs, 0);
                }
                let hw = (frame % 4 != 0).then(|| HardwareCursor {
                    col: (next_u32() as u16) % cols,
                    row: (next_u32() as u16) % rows,
                    visible: true,
                    shape: match frame % 3 {
                        0 => CursorShape::Block,
                        1 => CursorShape::Underline,
                        _ => CursorShape::Bar,
                    },
                    blink: frame % 2 == 0,
                    color: (frame % 3 == 0).then_some(ColorRgba::rgb(0x22, 0xc5, 0x5e)),
                });
                step(&mut buf, hw, &format!("fuzz_frame_{frame}"));
            }
        }
    }
}

#[test]
fn optimized_flusher_reduces_bytes_on_sparse_and_list_diffs() {
    let (cols, rows) = (120u16, 40u16);
    let mut buf = CellBuffer::new(cols, rows);
    let bg = TermColor::Rgb(15, 23, 42);
    let fg = TermColor::Rgb(226, 232, 240);

    for y in 0..rows {
        for x in 0..cols {
            buf.curr_mut().fill_cell_bg(x, y, bg);
        }
        for (i, ch) in format!("Row {y:02}: item title").chars().enumerate() {
            buf.curr_mut().set_char(i as u16, y, ch, fg, bg, CellAttrs::NONE);
        }
    }

    let (mut opt, mut naive) = (Vec::new(), Vec::new());
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    flusher.flush(&buf, None, &mut opt);
    flush_naive_cup(&buf, ColorDepth::TrueColor, None, &mut naive);
    assert!(opt.len() * 2 < naive.len(), "initial list: opt={} naive={}", opt.len(), naive.len());
    buf.commit_present();

    for y in 0..rows {
        for x in 0..cols {
            buf.curr_mut().fill_cell_bg(x, y, bg);
        }
        for (i, ch) in format!("R{y:02}").chars().enumerate() {
            buf.curr_mut().set_char(i as u16, y, ch, fg, bg, CellAttrs::NONE);
        }
    }
    opt.clear();
    naive.clear();
    flusher.flush(&buf, None, &mut opt);
    flush_naive_cup(&buf, ColorDepth::TrueColor, None, &mut naive);
    assert!(opt.len() * 2 < naive.len(), "list diff: opt={} naive={}", opt.len(), naive.len());
}
