//! Unit and `vt100` emulator tests for Slice 5: Inline Rendering Mode, `sixelSpareRow`,
//! per-screen Kitty stack transitions, `write_above_inline`, `finish_inline`, and
//! `LaidOutScene::measure_root` inline height sizing.

use std::num::NonZeroU16;

use nativeview_abi::ColorRgba;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout, TextContent};

use crate::cell::{CellAttrs, CellBuffer};
use crate::color::{ColorDepth, TermColor};
use crate::raster::{PixelPresenter, RasterProtocol};
use crate::terminal::tty::{
    write_alt_screen_transition, ENTER_TUI_MODES_NO_ALT, KITTY_KB_POP, KITTY_KB_PUSH,
    LEAVE_TUI_MODES, LEAVE_TUI_MODES_NO_ALT,
};
use crate::TuiBackend;

use super::{AnsiFlusher, CursorShape, HardwareCursor, ScreenMode};

fn new_vt_scrollback(rows: u16, cols: u16, scrollback: usize) -> vt100::Parser {
    vt100::Parser::new(
        NonZeroU16::new(rows).unwrap(),
        NonZeroU16::new(cols).unwrap(),
        scrollback,
    )
}

fn write_row(buf: &mut CellBuffer, y: u16, text: &str) {
    for (i, ch) in text.chars().enumerate() {
        if (i as u16) < buf.width() {
            buf.curr_mut().set_char(
                i as u16,
                y,
                ch,
                TermColor::Reset,
                TermColor::Reset,
                CellAttrs::NONE,
            );
        }
    }
}

/// Verifies no CSI `CUP` (`H`/`f`) or `VPA` (`d`) sequence appears in `wire`.
fn assert_no_cup_or_vpa(wire: &[u8], label: &str) {
    let mut i = 0;
    while i + 2 <= wire.len() {
        if wire[i] == 0x1b && wire[i + 1] == b'[' {
            let mut j = i + 2;
            while j < wire.len() && (0x20..=0x3f).contains(&wire[j]) {
                j += 1;
            }
            if j < wire.len() {
                let final_byte = wire[j];
                let seq = String::from_utf8_lossy(&wire[i..=j]);
                assert!(
                    final_byte != b'H' && final_byte != b'f' && final_byte != b'd',
                    "{label}: forbidden absolute row CSI {seq:?} in inline stream:\n{:?}",
                    String::from_utf8_lossy(wire)
                );
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
}

#[test]
fn inline_modes_omit_alt_screen_and_sgr_mouse_and_drop_never_exits_alt_screen() {
    let enter = String::from_utf8_lossy(ENTER_TUI_MODES_NO_ALT);
    assert!(!enter.contains("\x1b[?1049h"), "inline enter must not enter alt screen: {enter:?}");
    for mode in ["1000", "1002", "1003", "1006"] {
        assert!(
            !enter.contains(&format!("\x1b[?{mode}h")),
            "inline enter must not enable mouse mode {mode}: {enter:?}"
        );
    }
    let leave_no_alt = String::from_utf8_lossy(LEAVE_TUI_MODES_NO_ALT);
    assert!(
        !leave_no_alt.contains("\x1b[?1049l"),
        "inline teardown must never emit 1049l: {leave_no_alt:?}"
    );
    let leave_alt = String::from_utf8_lossy(LEAVE_TUI_MODES);
    assert!(
        leave_alt.contains("\x1b[?1049l"),
        "alt-screen teardown must emit 1049l: {leave_alt:?}"
    );
}

#[test]
fn inline_renders_in_scrollback_grows_shrinks_and_finishes_mid_block_without_overwrite() {
    let mut vt = new_vt_scrollback(10, 32, 64);
    // Seed 9 lines so the cursor starts on the very bottom row (row 9) of the 10-row viewport.
    for i in 0..9 {
        vt.process(format!("prior {i}\r\n").as_bytes());
    }
    assert_eq!(vt.screen().cursor_position(), (9, 0));

    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    flusher.set_screen_mode(ScreenMode::Inline { max_rows: None });
    flusher.set_term_rows(10);

    // Frame 1: 3-row inline view at viewport bottom -> allocates via \r\n (scrolls 2 lines up).
    let mut buf = CellBuffer::new(32, 3);
    write_row(&mut buf, 0, "Header");
    write_row(&mut buf, 1, "Input: abc");
    write_row(&mut buf, 2, "Footer");
    let mut out = Vec::new();
    let mid_cursor = Some(HardwareCursor {
        col: 10,
        row: 1,
        visible: true,
        shape: CursorShape::Bar,
        blink: false,
        color: None,
    });
    flusher.flush(&buf, mid_cursor, &mut out);
    assert_no_cup_or_vpa(&out, "frame1");
    assert!(!out.windows(8).any(|w| w == b"\x1b[?1049h"));
    assert!(
        out.windows(3).any(|w| w == b"\x1b[K"),
        "inline mode must emit EL (\\x1b[K) for trailing default-bg spaces"
    );
    vt.process(&out);
    buf.commit_present();

    assert_eq!(flusher.inline_rows_rendered(), 3);
    assert_eq!(flusher.inline_cursor_row(), 1);
    let screen1 = vt.screen().contents();
    assert!(screen1.contains("prior 8"), "prior scrollback lost:\n{screen1}");
    assert!(screen1.contains("Header"), "missing Header:\n{screen1}");
    assert!(screen1.contains("Input: abc"), "missing Input:\n{screen1}");
    assert!(screen1.contains("Footer"), "missing Footer:\n{screen1}");
    assert_eq!(vt.screen().cursor_position(), (8, 10), "hardware cursor mid-block");

    // Frame 2: grow 3 -> 5 rows from mid-block cursor row 1 (must scroll via \r\n, not CUD).
    buf.resize(32, 5);
    write_row(&mut buf, 0, "Header");
    write_row(&mut buf, 1, "Line 1");
    write_row(&mut buf, 2, "Line 2");
    write_row(&mut buf, 3, "Line 3");
    write_row(&mut buf, 4, "Bottom");
    out.clear();
    flusher.flush(&buf, mid_cursor, &mut out);
    assert_no_cup_or_vpa(&out, "grow 3->5");
    vt.process(&out);
    buf.commit_present();

    assert_eq!(flusher.inline_rows_rendered(), 5);
    assert_eq!(flusher.inline_cursor_row(), 1);
    let screen2 = vt.screen().contents();
    for needle in ["prior 8", "Header", "Line 1", "Line 2", "Line 3", "Bottom"] {
        assert!(screen2.contains(needle), "after grow missing {needle}:\n{screen2}");
    }
    assert_eq!(vt.screen().cursor_position(), (6, 10));

    // Frame 3: shrink 5 -> 3 rows -> must emit \x1b[J to clear rows 3..4 cleanly.
    buf.resize(32, 3);
    write_row(&mut buf, 0, "Header");
    write_row(&mut buf, 1, "Middle");
    write_row(&mut buf, 2, "Tail");
    out.clear();
    flusher.flush(&buf, mid_cursor, &mut out);
    assert_no_cup_or_vpa(&out, "shrink 5->3");
    assert!(out.windows(3).any(|w| w == b"\x1b[J"), "shrink must emit ED 0 (\\x1b[J)");
    vt.process(&out);
    buf.commit_present();

    assert_eq!(flusher.inline_rows_rendered(), 3);
    assert_eq!(flusher.inline_cursor_row(), 1);
    let screen3 = vt.screen().contents();
    assert!(screen3.contains("Header") && screen3.contains("Middle") && screen3.contains("Tail"));
    assert!(!screen3.contains("Line 3") && !screen3.contains("Bottom"), "stale rows left:\n{screen3}");

    // Clean exit while cursor is mid-block on row 1 of 3: finish_inline must move past "Tail"
    // before writing a shell prompt so "Tail" is NOT overwritten!
    out.clear();
    flusher.finish_inline(&mut out);
    assert_no_cup_or_vpa(&out, "finish_inline");
    assert_eq!(flusher.inline_rows_rendered(), 0);
    vt.process(&out);
    vt.process(b"$ echo done");
    let final_screen = vt.screen().contents();
    assert!(final_screen.contains("Header"), "Header overwritten:\n{final_screen}");
    assert!(final_screen.contains("Middle"), "Middle overwritten:\n{final_screen}");
    assert!(final_screen.contains("Tail"), "Tail overwritten by prompt:\n{final_screen}");
    assert!(final_screen.contains("$ echo done"), "prompt missing:\n{final_screen}");
}

#[test]
fn write_above_inline_preserves_scrollback_above_live_ui() {
    let mut vt = new_vt_scrollback(8, 36, 64);
    let mut backend = TuiBackend::new(36, 8);
    backend.set_screen_mode(ScreenMode::Inline { max_rows: Some(3) });
    backend.resize_grid_only(36, 2);

    let mut out = Vec::new();
    let paint_live = |b: &mut TuiBackend, step: usize| {
        b.buffer.curr_mut().clear();
        for (i, ch) in format!("LIVE TOP {step}").chars().enumerate() {
            b.buffer.curr_mut().set_char(
                i as u16,
                0,
                ch,
                TermColor::Reset,
                TermColor::Reset,
                CellAttrs::NONE,
            );
        }
        for (i, ch) in format!("LIVE BOT {step}").chars().enumerate() {
            b.buffer.curr_mut().set_char(
                i as u16,
                1,
                ch,
                TermColor::Reset,
                TermColor::Reset,
                CellAttrs::NONE,
            );
        }
    };

    paint_live(&mut backend, 0);
    backend.flush_retaining_grid(None, &mut out);
    assert_no_cup_or_vpa(&out, "initial live");
    vt.process(&out);

    for step in 1..=6 {
        out.clear();
        backend.write_above_inline(&format!("log line {step}\nsecond {step}"), &mut out);
        assert_no_cup_or_vpa(&out, "write_above_inline");
        assert!(backend.buffer().force_full(), "write_above_inline must force full redraw");
        assert_eq!(backend.flusher_mut().inline_rows_rendered(), 0);
        paint_live(&mut backend, step);
        backend.flush_retaining_grid(None, &mut out);
        assert_no_cup_or_vpa(&out, "repaint after write_above_inline");
        vt.process(&out);
    }

    let live_screen = vt.screen().contents();
    assert!(live_screen.contains("LIVE TOP 6"), "live top missing:\n{live_screen}");
    assert!(live_screen.contains("LIVE BOT 6"), "live bot missing:\n{live_screen}");
    assert!(live_screen.contains("log line 6"), "recent log missing:\n{live_screen}");
    assert!(live_screen.contains("second 6"), "multiline log missing:\n{live_screen}");

    // Scroll back to inspect preserved history above the live region.
    vt.screen_mut().set_scrollback(64);
    let hist = vt.screen().contents();
    assert!(hist.contains("log line 1"), "scrollback history missing log line 1:\n{hist}");
}

#[test]
fn alt_screen_inline_transition_pops_and_repushes_kitty_and_resets_cursor_cache() {
    let mut seq = Vec::new();
    write_alt_screen_transition(&mut seq, false, true, true);
    let to_inline = std::str::from_utf8(&seq).expect("utf8");
    let pop_idx = to_inline.find(std::str::from_utf8(KITTY_KB_POP).unwrap()).expect("pop");
    let leave_idx = to_inline.find("\x1b[?1049l").expect("1049l");
    let mouse_off_idx = to_inline.find("\x1b[?1006l").expect("mouse off");
    let push_idx = to_inline.find(std::str::from_utf8(KITTY_KB_PUSH).unwrap()).expect("push");
    assert!(pop_idx < mouse_off_idx && mouse_off_idx < leave_idx && leave_idx < push_idx);

    seq.clear();
    write_alt_screen_transition(&mut seq, true, true, true);
    let to_alt = std::str::from_utf8(&seq).expect("utf8");
    let pop_idx = to_alt.find(std::str::from_utf8(KITTY_KB_POP).unwrap()).expect("pop");
    let enter_idx = to_alt.find("\x1b[?1049h").expect("1049h");
    let mouse_on_idx = to_alt.find("\x1b[?1006h").expect("mouse on");
    let push_idx = to_alt.find(std::str::from_utf8(KITTY_KB_PUSH).unwrap()).expect("push");
    assert!(pop_idx < enter_idx && enter_idx < mouse_on_idx && mouse_on_idx < push_idx);

    // Runtime backend transition resets cursor cache so shape/color/show re-emit after switch.
    let mut backend = TuiBackend::new(24, 6);
    let hw = HardwareCursor {
        col: 2,
        row: 1,
        visible: true,
        shape: CursorShape::Bar,
        blink: true,
        color: Some(ColorRgba::rgb(0x33, 0x99, 0xff)),
    };
    let mut out = Vec::new();
    backend.flush_retaining_grid(Some(hw), &mut out);

    // Transition AltScreen -> Inline with Kitty keyboard enabled.
    out.clear();
    assert!(backend.transition_screen_mode(ScreenMode::Inline { max_rows: Some(4) }, true, &mut out));
    let trans_str = std::str::from_utf8(&out).expect("utf8");
    assert!(trans_str.contains("\x1b[<u") && trans_str.contains("\x1b[?1049l") && trans_str.contains("\x1b[>3u"));
    assert_eq!(backend.rows(), 4);
    assert_eq!(backend.term_rows(), 6);

    // Next flush in Inline mode re-emits cursor DECSCUSR + OSC 12 without CUP/VPA.
    out.clear();
    backend.flush_retaining_grid(Some(hw), &mut out);
    assert_no_cup_or_vpa(&out, "post-transition inline flush");
    let post = std::str::from_utf8(&out).expect("utf8");
    assert!(post.contains("\x1b[5 q"), "cursor shape not re-emitted after reset: {post:?}");
    assert!(post.contains("\x1b]12;#3399ff\x1b\\"), "OSC 12 not re-emitted after reset: {post:?}");

    // Transition back Inline -> AltScreen restores full term_rows height (6).
    out.clear();
    assert!(backend.transition_screen_mode(ScreenMode::AltScreen, true, &mut out));
    assert_eq!(backend.rows(), 6);
    let back = std::str::from_utf8(&out).expect("utf8");
    assert!(back.contains("\x1b[<u") && back.contains("\x1b[?1049h") && back.contains("\x1b[>3u"));
}

#[test]
fn sixel_spare_row_emits_before_sixel_only_when_inline_shorter_than_terminal() {
    let sixel_payload = b"\x1bPq#0;2;100;0;0~-\x1b\\".to_vec();

    // Case 1: Inline, view_rows (3) < term_rows (10), Sixel reaches last row (y=1, h=2 -> bottom=3).
    let mut buf = CellBuffer::new(20, 3);
    write_row(&mut buf, 0, "Above sixel");
    let mut presenter = PixelPresenter::new(RasterProtocol::Sixel);
    presenter.begin_frame();
    presenter.push_direct_placement_for_test(buf.curr_mut(), 2, 1, 6, 2, sixel_payload.clone(), 42);

    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    flusher.set_screen_mode(ScreenMode::Inline { max_rows: None });
    flusher.set_term_rows(10);

    let mut out = Vec::new();
    flusher.flush_with_rasters(&mut buf, None, Some(&mut presenter), &mut out);
    assert_no_cup_or_vpa(&out, "inline sixel");
    let wire = String::from_utf8_lossy(&out);
    let spare_idx = wire.find("\r\n\x1b[A").expect("expected sixelSpareRow \\r\\n\\x1b[A");
    let sixel_idx = wire.find("\x1bPq").expect("expected Sixel DCS payload");
    assert!(
        spare_idx < sixel_idx,
        "sixelSpareRow must precede Sixel bytes (spare={spare_idx}, sixel={sixel_idx}): {wire:?}"
    );
    assert!(wire.contains("\x1b7") && wire.contains("\x1b8"), "expected DECSC/DECRC around direct raster");
    assert_eq!(flusher.inline_rows_rendered(), 4, "spare row must increment inline_rows_rendered");

    // Steady-state frame 2 with identical Sixel: must NOT shrink away the spare row or re-emit.
    buf.commit_present();
    presenter.begin_frame();
    presenter.push_direct_placement_for_test(buf.curr_mut(), 2, 1, 6, 2, sixel_payload.clone(), 42);
    out.clear();
    flusher.flush_with_rasters(&mut buf, None, Some(&mut presenter), &mut out);
    assert!(out.is_empty(), "unchanged inline Sixel frame should emit 0 bytes: {:?}", String::from_utf8_lossy(&out));
    assert_eq!(flusher.inline_rows_rendered(), 4);

    // Case 2: view_rows == term_rows (3 == 3) -> MUST NOT emit spare row.
    let mut buf_full = CellBuffer::new(20, 3);
    let mut pres_full = PixelPresenter::new(RasterProtocol::Sixel);
    pres_full.begin_frame();
    pres_full.push_direct_placement_for_test(buf_full.curr_mut(), 2, 1, 6, 2, sixel_payload, 43);

    let mut flusher_full = AnsiFlusher::new(ColorDepth::TrueColor);
    flusher_full.set_screen_mode(ScreenMode::Inline { max_rows: None });
    flusher_full.set_term_rows(3);

    out.clear();
    flusher_full.flush_with_rasters(&mut buf_full, None, Some(&mut pres_full), &mut out);
    assert_no_cup_or_vpa(&out, "inline sixel full height");
    let wire_full = String::from_utf8_lossy(&out);
    assert!(!wire_full.contains("\r\n\x1b[A"), "must not emit spare row when view_rows == term_rows");
    assert_eq!(flusher_full.inline_rows_rendered(), 3);
}

#[test]
fn inline_resize_adjusts_cursor_row_on_narrowing_and_clamps_on_height_shrink() {
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    flusher.set_screen_mode(ScreenMode::Inline { max_rows: None });
    flusher.set_term_rows(20);

    // Paint 3 full-width colored rows at 20 cols, cursor at row 2 col 4.
    let mut buf = CellBuffer::new(20, 3);
    let bg = TermColor::Rgb(20, 30, 40);
    for y in 0..3 {
        for x in 0..20 {
            buf.curr_mut().set_char(x, y, '#', TermColor::Reset, bg, CellAttrs::NONE);
        }
    }
    let mut out = Vec::new();
    flusher.flush(
        &buf,
        Some(HardwareCursor {
            col: 4,
            row: 2,
            visible: true,
            shape: CursorShape::Bar,
            blink: false,
            color: None,
        }),
        &mut out,
    );
    assert_eq!(flusher.inline_rows_rendered(), 3);
    assert_eq!(flusher.inline_cursor_row(), 2);

    // Narrow 20 -> 10 cols: each 20-col row wraps into 2 rows, so rows 0..2 above cursor become 4
    // physical rows and total rendered becomes 6.
    flusher.on_terminal_resize(10, 20);
    assert_eq!(flusher.inline_cursor_row(), 4);
    assert_eq!(flusher.inline_rows_rendered(), 6);

    // Shrink terminal height to 3 rows -> clamps rows_rendered <= 3 and cursor_row <= 2.
    flusher.on_terminal_resize(10, 3);
    assert_eq!(flusher.inline_rows_rendered(), 3);
    assert_eq!(flusher.inline_cursor_row(), 2);
}

#[test]
fn inline_layout_measures_root_height_and_clamps_to_max_rows_and_term_rows() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let child_ids = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::percent(100.0));
        let mut ids = Vec::new();
        for i in 0..4 {
            let mut n = tx.spawn();
            n.edit::<Layout>().height(Length::points(16.0));
            let label = format!("Line {i}");
            n.edit::<TextContent>().text(&label);
            ids.push(n.id());
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
        ids
    };

    let mut backend = TuiBackend::new(40, 20);
    backend.set_screen_mode(ScreenMode::Inline { max_rows: Some(10) });
    backend.commit(&store, &changes).expect("commit");
    assert_eq!(backend.rows(), 4, "4x16pt lines should measure to 4 inline rows");
    assert_eq!(backend.term_rows(), 20);

    // Grow content to 14 rows -> clamped to max_rows = 10.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let mut all = child_ids.clone();
        for i in 4..14 {
            let mut n = tx.spawn();
            n.edit::<Layout>().height(Length::points(16.0));
            let label = format!("Line {i}");
            n.edit::<TextContent>().text(&label);
            all.push(n.id());
        }
        tx.set_children(NodeId::ROOT, &all);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit grow");
    assert_eq!(backend.rows(), 10, "14 lines must clamp to max_rows=10");

    // Shrink terminal height to 6 rows -> clamps to min(max_rows=10, term_rows=6) = 6.
    backend.resize(40, 6);
    let empty = ChangeSet::default();
    backend.commit(&store, &empty).expect("commit term shrink");
    assert_eq!(backend.rows(), 6, "inline rows must clamp to term_rows=6");
    assert_eq!(backend.term_rows(), 6);
}

#[cfg(feature = "sixel")]
#[test]
fn sixel_feature_inline_present_emits_spare_row_and_real_sixel_without_cup() {
    use crate::raster::PixelBuffer;
    use crate::units::CellRect;

    let mut rgba = vec![0u8; 16 * 16 * 4];
    for px in rgba.chunks_exact_mut(4) {
        px.copy_from_slice(&[240, 80, 40, 255]);
    }
    let pixels = PixelBuffer::new(&rgba, 16, 16);
    let mut buf = CellBuffer::new(20, 3);
    let mut presenter = PixelPresenter::new(RasterProtocol::Sixel);
    presenter.begin_frame();
    assert!(presenter.present(
        buf.curr_mut(),
        CellRect::new(2, 1, 2, 2),
        CellRect::new(0, 0, 20, 3),
        &pixels,
        1.0,
        9,
    ));

    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    flusher.set_screen_mode(ScreenMode::Inline { max_rows: None });
    flusher.set_term_rows(12);
    let mut out = Vec::new();
    flusher.flush_with_rasters(&mut buf, None, Some(&mut presenter), &mut out);
    assert_no_cup_or_vpa(&out, "real sixel inline");
    let wire = String::from_utf8_lossy(&out);
    let spare = wire.find("\r\n\x1b[A").expect("expected sixelSpareRow");
    let dcs = wire.find("\x1bP").expect("expected real Sixel DCS");
    assert!(spare < dcs);
    assert_eq!(flusher.inline_rows_rendered(), 4);
}
