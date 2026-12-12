//! Targeted regression tests for cursor state resync (`OSC 12` / `OSC 112`), coordinate clamping,
//! relative cursor-only moves, and O(1)/O(W) per-row `EL` suffix computation.

use std::num::NonZeroU16;

use nativeview_abi::ColorRgba;

use crate::cell::{CellAttrs, CellBuffer, CellFlags};
use crate::color::{ColorDepth, TermColor};

use super::{row_el_suffix, AnsiFlusher, CursorShape, HardwareCursor};

fn new_vt(rows: u16, cols: u16) -> vt100::Parser {
    vt100::Parser::new(NonZeroU16::new(rows).unwrap(), NonZeroU16::new(cols).unwrap(), 0)
}

#[test]
fn reset_cursor_state_forces_osc112_resync_without_spurious_startup_reset() {
    let mut buf = CellBuffer::new(8, 2);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();

    // Fresh startup with no custom cursor color must NOT emit spurious OSC 112.
    flusher.flush(&buf, None, &mut out);
    assert!(!std::str::from_utf8(&out).unwrap().contains("\x1b]112\x1b\\"));
    buf.commit_present();

    // Idle frame with cursor = None after fresh startup emits 0 bytes.
    out.clear();
    flusher.flush(&buf, None, &mut out);
    assert!(out.is_empty());

    // Emit OSC 12 custom cursor color.
    let colored = HardwareCursor {
        col: 2,
        row: 1,
        visible: true,
        shape: CursorShape::Bar,
        blink: false,
        color: Some(ColorRgba::rgb(0x38, 0xbd, 0xf8)),
    };
    out.clear();
    flusher.flush(&buf, Some(colored), &mut out);
    assert!(std::str::from_utf8(&out).unwrap().contains("\x1b]12;#38bdf8\x1b\\"));

    // Reset cursor state -> next flush with cursor = None MUST emit OSC 112 to resync.
    flusher.reset_cursor_state();
    out.clear();
    flusher.flush(&buf, None, &mut out);
    let after_reset_none = std::str::from_utf8(&out).unwrap();
    assert!(
        after_reset_none.contains("\x1b]112\x1b\\"),
        "expected OSC 112 after reset_cursor_state() -> None: {after_reset_none:?}"
    );

    // Subsequent idle frame with cursor = None emits 0 bytes.
    out.clear();
    flusher.flush(&buf, None, &mut out);
    assert!(out.is_empty());

    // Emit OSC 12 again -> reset_cursor_state() -> visible cursor with color = None MUST emit OSC 112.
    out.clear();
    flusher.flush(&buf, Some(colored), &mut out);
    assert!(std::str::from_utf8(&out).unwrap().contains("\x1b]12;#38bdf8\x1b\\"));

    flusher.reset_cursor_state();
    let default_color = HardwareCursor { color: None, ..colored };
    out.clear();
    flusher.flush(&buf, Some(default_color), &mut out);
    let after_reset_default = std::str::from_utf8(&out).unwrap();
    assert!(
        after_reset_default.contains("\x1b]112\x1b\\"),
        "expected OSC 112 after reset_cursor_state() -> color=None: {after_reset_default:?}"
    );

    // Subsequent identical frame emits 0 bytes.
    out.clear();
    flusher.flush(&buf, Some(default_color), &mut out);
    assert!(out.is_empty());
}

#[test]
fn hardware_cursor_coordinates_are_clamped_to_buffer_bounds() {
    let mut buf = CellBuffer::new(10, 4);
    buf.curr_mut().set_char(0, 0, 'T', TermColor::Reset, TermColor::Reset, CellAttrs::NONE);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut vt = new_vt(4, 10);
    let mut out = Vec::new();

    // Place visible cursor at the bottom row (row 3).
    let bottom = HardwareCursor {
        col: 0,
        row: 3,
        visible: true,
        shape: CursorShape::Block,
        blink: false,
        color: None,
    };
    flusher.flush(&buf, Some(bottom), &mut out);
    vt.process(&out);
    buf.commit_present();
    assert_eq!(vt.screen().cell(0, 0).unwrap().contents(), "T");
    assert_eq!(vt.screen().cursor_position(), (3, 0));

    // Out-of-bounds row/col must clamp to (9, 3) and never emit `\r\n` to scroll row 0 off-screen.
    let oob = HardwareCursor { col: 99, row: 4, ..bottom };
    out.clear();
    flusher.flush(&buf, Some(oob), &mut out);
    let s = std::str::from_utf8(&out).unwrap();
    assert!(!s.contains("\r\n"), "clamped OOB cursor must not emit CRLF scroll: {s:?}");
    vt.process(&out);
    assert_eq!(vt.screen().cursor_position(), (3, 9));
    assert_eq!(vt.screen().cell(0, 0).unwrap().contents(), "T", "viewport must not scroll");

    // Repeating either OOB or exact clamped coordinates on an idle frame emits 0 bytes.
    out.clear();
    flusher.flush(&buf, Some(oob), &mut out);
    assert!(out.is_empty());
    out.clear();
    flusher.flush(&buf, Some(HardwareCursor { col: 9, row: 3, ..bottom }), &mut out);
    assert!(out.is_empty());

    // Zero-sized buffer must not underflow/panic when clamping.
    let empty = CellBuffer::new(0, 0);
    out.clear();
    flusher.flush(&empty, Some(oob), &mut out);
}

#[test]
fn cursor_only_frames_emit_relative_moves_instead_of_cup() {
    let mut buf = CellBuffer::new(20, 6);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    flusher.set_sync_output(false);
    let mut vt = new_vt(6, 20);
    let mut out = Vec::new();

    let mut hw = HardwareCursor {
        col: 5,
        row: 2,
        visible: true,
        shape: CursorShape::Bar,
        blink: false,
        color: None,
    };
    flusher.flush(&buf, Some(hw), &mut out);
    vt.process(&out);
    buf.commit_present();
    assert_eq!(vt.screen().cursor_position(), (2, 5));

    // +1 column -> `\x1b[C` instead of `CUP`.
    hw.col = 6;
    out.clear();
    flusher.flush(&buf, Some(hw), &mut out);
    assert_eq!(out, b"\x1b[C");
    vt.process(&out);
    assert_eq!(vt.screen().cursor_position(), (2, 6));

    // -1 column -> `\x08` instead of `CUP`.
    hw.col = 5;
    out.clear();
    flusher.flush(&buf, Some(hw), &mut out);
    assert_eq!(out, b"\x08");
    vt.process(&out);
    assert_eq!(vt.screen().cursor_position(), (2, 5));

    // Column 0 on same row -> `\r`.
    hw.col = 0;
    out.clear();
    flusher.flush(&buf, Some(hw), &mut out);
    assert_eq!(out, b"\r");
    vt.process(&out);
    assert_eq!(vt.screen().cursor_position(), (2, 0));

    // Next row, column 0 -> `\r\n`.
    hw.row = 3;
    out.clear();
    flusher.flush(&buf, Some(hw), &mut out);
    assert_eq!(out, b"\r\n");
    vt.process(&out);
    assert_eq!(vt.screen().cursor_position(), (3, 0));
}

#[test]
fn row_el_suffix_rejects_bordered_rows_and_computes_exact_blank_tail() {
    let bg = TermColor::Rgb(15, 23, 42);
    let mut buf = CellBuffer::new(12, 4);

    // Row 0: bordered on rightmost column -> rejected in O(1).
    buf.curr_mut().set_char(11, 0, '│', TermColor::Reset, bg, CellAttrs::NONE);
    assert_eq!(row_el_suffix(buf.curr().cells(), 12, 0, ColorDepth::TrueColor, true, false), None);

    // Row 1: text in 0..4, uniform colored blank suffix in 4..12.
    for x in 0..12 {
        buf.curr_mut().fill_cell_bg(x, 1, bg);
    }
    buf.curr_mut().set_char(3, 1, 'X', TermColor::Reset, bg, CellAttrs::NONE);
    assert_eq!(
        row_el_suffix(buf.curr().cells(), 12, 1, ColorDepth::TrueColor, true, false),
        Some((4, bg))
    );
    // Non-BCE disables non-Reset colored suffix.
    assert_eq!(row_el_suffix(buf.curr().cells(), 12, 1, ColorDepth::TrueColor, false, false), None);

    // Row 2: uniform blank suffix shorter than EL_MIN_DIRTY_CELLS (3 cells: 9..12) -> None in
    // AltScreen, Some((9, Reset)) in Inline Mode so trailing default-bg spaces use EL.
    buf.curr_mut().set_char(8, 2, 'Z', TermColor::Reset, TermColor::Reset, CellAttrs::NONE);
    assert_eq!(row_el_suffix(buf.curr().cells(), 12, 2, ColorDepth::TrueColor, true, false), None);
    assert_eq!(
        row_el_suffix(buf.curr().cells(), 12, 2, ColorDepth::TrueColor, true, true),
        Some((9, TermColor::Reset))
    );

    // Row 3: SKIP flag at col 6 restricts suffix to 7..12 (5 cells >= 4).
    buf.curr_mut().get_mut(6, 3).unwrap().flags = CellFlags::SKIP;
    assert_eq!(
        row_el_suffix(buf.curr().cells(), 12, 3, ColorDepth::TrueColor, true, false),
        Some((7, TermColor::Reset))
    );

    // Verify incremental flush with < 4 dirty cells inside a valid suffix caches `false` from
    // `has_enough_dirty_on_row` (width - 5 = 7 >= 4, but only 3 dirty cells remain) and emits no EL.
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();
    flusher.flush(&buf, None, &mut out);
    buf.commit_present();

    for x in [5u16, 6, 7] {
        buf.curr_mut().get_mut(x, 1).unwrap().flags = CellFlags::ALWAYS_UPDATE;
    }
    out.clear();
    assert_eq!(flusher.flush(&buf, None, &mut out), 3);
    assert!(!std::str::from_utf8(&out).unwrap().contains("\x1b[K"));
}
