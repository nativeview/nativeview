//! Comprehensive unit and edge-case tests for [`super::PixelPresenter`] and all raster protocols.

use std::time::Duration;

use nativeview_abi::ColorRgba;

use crate::cell::{CellBuffer, CellFlags, CellGrid};
use crate::color::{ColorDepth, TermColor};
use crate::flush::AnsiFlusher;
use crate::units::CellRect;

use super::blocks::{paint_blocks, sextant_char, PixelBuffer, RasterFallback};
use super::kitty::{PLACEHOLDER_CHAR, ROWCOL_DIACRITICS};
use super::{PixelPresenter, RasterCaps, RasterConfig, RasterProtocol};

fn solid_rgba(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        out.extend_from_slice(&c);
    }
    out
}

#[test]
fn protocol_selection_respects_terminal_matrix_and_ssh() {
    // Local Kitty -> KittyShm (Unix) / KittyDirect (Windows).
    let mut caps = RasterCaps {
        color_depth: ColorDepth::TrueColor,
        kitty_graphics: true,
        xtversion: Some("kitty(0.37.0)".into()),
        ..RasterCaps::default()
    };
    let expected_local = if cfg!(unix) {
        RasterProtocol::KittyShm
    } else {
        RasterProtocol::KittyDirect
    };
    assert_eq!(caps.resolve_protocol(RasterFallback::HalfBlock), expected_local);

    // Over SSH -> KittyDirect (t=d,o=z).
    caps.is_ssh = true;
    assert_eq!(
        caps.resolve_protocol(RasterFallback::HalfBlock),
        RasterProtocol::KittyDirect
    );

    // Ghostty -> Kitty.
    let ghostty = RasterCaps {
        color_depth: ColorDepth::TrueColor,
        xtversion: Some("ghostty 1.1.0".into()),
        is_ssh: true,
        ..RasterCaps::default()
    };
    assert_eq!(
        ghostty.resolve_protocol(RasterFallback::HalfBlock),
        RasterProtocol::KittyDirect
    );

    // WezTerm -> blacklists Kitty (no U=1), picks iTerm2.
    let wez = RasterCaps {
        color_depth: ColorDepth::TrueColor,
        kitty_graphics: true,
        xtversion: Some("WezTerm 2026".into()),
        sixel: true,
        ..RasterCaps::default()
    };
    assert_eq!(wez.resolve_protocol(RasterFallback::HalfBlock), RasterProtocol::Iterm2);

    // Konsole -> blacklists all graphics protocols -> HalfBlock.
    let konsole = RasterCaps {
        color_depth: ColorDepth::TrueColor,
        kitty_graphics: true,
        sixel: true,
        xtversion: Some("Konsole 24.08".into()),
        ..RasterCaps::default()
    };
    assert_eq!(
        konsole.resolve_protocol(RasterFallback::HalfBlock),
        RasterProtocol::Unicode(RasterFallback::HalfBlock)
    );

    // iTerm2 -> Iterm2.
    let iterm = RasterCaps {
        color_depth: ColorDepth::TrueColor,
        term_program: Some("iTerm.app".into()),
        ..RasterCaps::default()
    };
    assert_eq!(iterm.resolve_protocol(RasterFallback::HalfBlock), RasterProtocol::Iterm2);

    // Alacritty / dumb terminal -> HalfBlock.
    let alacritty = RasterCaps {
        color_depth: ColorDepth::TrueColor,
        term: Some("alacritty".into()),
        ..RasterCaps::default()
    };
    assert_eq!(
        alacritty.resolve_protocol(RasterFallback::HalfBlock),
        RasterProtocol::Unicode(RasterFallback::HalfBlock)
    );

    // Sixel terminal (foot / Windows Terminal 1.22+).
    let foot = RasterCaps {
        color_depth: ColorDepth::TrueColor,
        sixel: true,
        xtversion: Some("foot(1.19)".into()),
        ..RasterCaps::default()
    };
    let expected_sixel = if super::sixel_supported_by_build() {
        RasterProtocol::Sixel
    } else {
        RasterProtocol::Unicode(RasterFallback::HalfBlock)
    };
    assert_eq!(foot.resolve_protocol(RasterFallback::HalfBlock), expected_sixel);
}

#[test]
fn half_block_quadrant_sextant_and_braille_render_and_clip() {
    // 4×8 vertical split: top half red, bottom half blue.
    let mut rgba = Vec::with_capacity(4 * 8 * 4);
    for y in 0..8 {
        let px = if y < 4 { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
        for _ in 0..4 {
            rgba.extend_from_slice(&px);
        }
    }
    let buf = PixelBuffer::new(&rgba, 4, 8);
    let world = CellRect::new(1, 1, 2, 2);
    let clip = CellRect::new(1, 1, 1, 2); // clip right column

    // HalfBlock: top row solid red bg, bottom row solid blue bg.
    let mut grid = CellGrid::new(6, 6);
    assert!(paint_blocks(&mut grid, world, clip, &buf, RasterFallback::HalfBlock, 1.0));
    assert_eq!(grid.get(1, 1).expect("c").bg, TermColor::Rgb(255, 0, 0));
    assert_eq!(grid.get(1, 2).expect("c").bg, TermColor::Rgb(0, 0, 255));
    // Clipped column (x=2) must stay blank.
    assert_eq!(grid.get(2, 1).expect("c").bg, TermColor::Reset);

    // 1-row HalfBlock (1×2 pixels: red top, blue bottom) must emit '▀' with fg=red, bg=blue.
    let split2 = [255u8, 0, 0, 255, 0, 0, 255, 255];
    let buf2 = PixelBuffer::new(&split2, 1, 2);
    let mut g2 = CellGrid::new(2, 2);
    assert!(paint_blocks(
        &mut g2,
        CellRect::new(0, 0, 1, 1),
        CellRect::new(0, 0, 2, 2),
        &buf2,
        RasterFallback::HalfBlock,
        1.0
    ));
    assert_eq!(g2.glyph_str(0, 0), "▀");
    assert_eq!(g2.get(0, 0).expect("c").fg, TermColor::Rgb(255, 0, 0));
    assert_eq!(g2.get(0, 0).expect("c").bg, TermColor::Rgb(0, 0, 255));

    // Quadrant: 2×2 with bright top-left white, rest black -> '▘'.
    let quad = [
        255u8, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255,
    ];
    let mut gq = CellGrid::new(1, 1);
    assert!(paint_blocks(
        &mut gq,
        CellRect::new(0, 0, 1, 1),
        CellRect::new(0, 0, 1, 1),
        &PixelBuffer::new(&quad, 2, 2),
        RasterFallback::Quadrant,
        1.0
    ));
    assert_eq!(gq.glyph_str(0, 0), "▘");

    // Sextant mapping boundary checks.
    assert_eq!(sextant_char(0), ' ');
    assert_eq!(sextant_char(1), '\u{1FB00}');
    assert_eq!(sextant_char(21), '▌');
    assert_eq!(sextant_char(42), '▐');
    assert_eq!(sextant_char(62), '\u{1FB3B}');
    assert_eq!(sextant_char(63), '█');

    // Sextant rendering: left column white, right column black -> '▌'.
    let sex = [
        255u8, 255, 255, 255, 0, 0, 0, 255,
        255, 255, 255, 255, 0, 0, 0, 255,
        255, 255, 255, 255, 0, 0, 0, 255,
    ];
    let mut gs = CellGrid::new(1, 1);
    assert!(paint_blocks(
        &mut gs,
        CellRect::new(0, 0, 1, 1),
        CellRect::new(0, 0, 1, 1),
        &PixelBuffer::new(&sex, 2, 3),
        RasterFallback::Sextant,
        1.0
    ));
    assert_eq!(gs.glyph_str(0, 0), "▌");

    // Braille: all-white 2×4 over black default bg -> '⣿' (0x28FF).
    let white2x4 = solid_rgba(2, 4, [255, 255, 255, 255]);
    let mut gb = CellGrid::new(1, 1);
    gb.set_default_bg(ColorRgba::rgb(0, 0, 0));
    assert!(paint_blocks(
        &mut gb,
        CellRect::new(0, 0, 1, 1),
        CellRect::new(0, 0, 1, 1),
        &PixelBuffer::new(&white2x4, 2, 4),
        RasterFallback::Braille,
        1.0
    ));
    assert_eq!(gb.glyph_str(0, 0), "⣿");
}

#[test]
fn kitty_direct_u1_emits_zlib_chunks_placeholders_cache_hit_and_eviction() {
    let cfg = RasterConfig {
        max_cache_entries: 2,
        ..RasterConfig::default()
    };
    let mut presenter = PixelPresenter::with_config(RasterProtocol::KittyDirect, cfg);
    let mut buf = CellBuffer::new(8, 4);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();

    let red = solid_rgba(16, 16, [220, 40, 40, 255]);
    let rect = CellRect::new(1, 1, 3, 2);
    let clip = CellRect::new(0, 0, 8, 4);

    // Frame 1: cache miss -> uploads Kitty t=d,o=z with U=1 and writes U+10EEEE placeholders.
    presenter.begin_frame();
    assert!(presenter.present(
        buf.curr_mut(),
        rect,
        clip,
        &PixelBuffer::new(&red, 16, 16),
        1.0,
        0
    ));
    // Verify U+10EEEE + row/col diacritics in cell grid.
    let g00 = buf.curr().glyph_str(1, 1);
    let expected_00 = format!("{}{}{}", PLACEHOLDER_CHAR, ROWCOL_DIACRITICS[0], ROWCOL_DIACRITICS[0]);
    assert_eq!(g00, expected_00);
    let g21 = buf.curr().glyph_str(3, 2);
    let expected_21 = format!("{}{}{}", PLACEHOLDER_CHAR, ROWCOL_DIACRITICS[1], ROWCOL_DIACRITICS[2]);
    assert_eq!(g21, expected_21);
    // ID = 1 encoded in 24-bit fg RGB(0, 0, 1).
    assert_eq!(buf.curr().get(1, 1).expect("c").fg, TermColor::Rgb(0, 0, 1));

    flusher.flush_with_rasters(&buf, None, Some(&mut presenter), &mut out);
    buf.commit_present();
    let frame1 = String::from_utf8(out.clone()).expect("utf8");
    assert!(frame1.contains("\x1b_Ga=T,f=32,s=16,v=16,i=1,c=3,r=2,U=1,t=d,o=z,q=2,m="), "{frame1:?}");
    assert!(frame1.contains(PLACEHOLDER_CHAR));
    assert_eq!(presenter.stats().uploads, 1);
    assert_eq!(presenter.stats().cache_hits, 0);

    // Frame 2: identical pixels -> cache hit, 0 re-uploads, 0 escape bytes emitted!
    out.clear();
    presenter.begin_frame();
    assert!(presenter.present(
        buf.curr_mut(),
        rect,
        clip,
        &PixelBuffer::new(&red, 16, 16),
        1.0,
        0
    ));
    flusher.flush_with_rasters(&buf, None, Some(&mut presenter), &mut out);
    buf.commit_present();
    assert!(out.is_empty(), "unchanged Kitty frame should emit 0 bytes, got {:?}", String::from_utf8_lossy(&out));
    assert_eq!(presenter.stats().uploads, 1);
    assert_eq!(presenter.stats().cache_hits, 1);

    // Frame 3 & 4: insert two more distinct rasters -> evicts slot 1 and emits a=d,d=i,i=1.
    let green = solid_rgba(16, 16, [40, 220, 40, 255]);
    let blue = solid_rgba(16, 16, [40, 40, 220, 255]);
    presenter.begin_frame();
    presenter.present(buf.curr_mut(), rect, clip, &PixelBuffer::new(&green, 16, 16), 1.0, 0);
    out.clear();
    flusher.flush_with_rasters(&buf, None, Some(&mut presenter), &mut out);
    buf.commit_present();

    presenter.begin_frame();
    presenter.present(buf.curr_mut(), rect, clip, &PixelBuffer::new(&blue, 16, 16), 1.0, 0);
    out.clear();
    flusher.flush_with_rasters(&buf, None, Some(&mut presenter), &mut out);
    let frame4 = String::from_utf8(out).expect("utf8");
    assert!(frame4.contains("\x1b_Ga=d,d=i,i=1,q=2\x1b\\"), "evicted slot 1 must emit delete: {frame4:?}");
    assert_eq!(presenter.stats().evictions, 1);
}

#[test]
fn kitty_backpressure_drops_animated_updates_reusing_stable_slot() {
    let mut presenter = PixelPresenter::new(RasterProtocol::KittyDirect);
    let mut grid = CellGrid::new(4, 4);
    let rect = CellRect::new(0, 0, 2, 2);
    let clip = CellRect::new(0, 0, 4, 4);

    let f1 = solid_rgba(8, 8, [10, 20, 30, 255]);
    let f2 = solid_rgba(8, 8, [200, 100, 50, 255]);

    presenter.begin_frame();
    assert!(presenter.present(&mut grid, rect, clip, &PixelBuffer::new(&f1, 8, 8), 1.0, 42));
    assert_eq!(presenter.stats().uploads, 1);

    // Simulate slow stdout write -> engages backpressure.
    presenter.report_write_duration(8192, Duration::from_millis(80));
    assert!(presenter.is_backpressured());

    presenter.begin_frame();
    assert!(presenter.present(&mut grid, rect, clip, &PixelBuffer::new(&f2, 8, 8), 1.0, 42));
    assert_eq!(presenter.stats().dropped_frames, 1);
    assert_eq!(presenter.stats().uploads, 1);
    // Stable slot 1 is still referenced in grid cells.
    assert_eq!(grid.get(0, 0).expect("c").fg, TermColor::Rgb(0, 0, 1));

    // Fast write clears backpressure -> next frame uploads in place onto slot 1.
    presenter.report_write_duration(256, Duration::from_millis(5));
    assert!(!presenter.is_backpressured());
    presenter.begin_frame();
    assert!(presenter.present(&mut grid, rect, clip, &PixelBuffer::new(&f2, 8, 8), 1.0, 42));
    assert_eq!(presenter.stats().uploads, 2);
    assert_eq!(grid.get(0, 0).expect("c").fg, TermColor::Rgb(0, 0, 1));
}

#[test]
fn iterm2_emits_osc_1337_png_and_marks_skip_cells() {
    let mut presenter = PixelPresenter::new(RasterProtocol::Iterm2);
    let mut buf = CellBuffer::new(6, 4);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();

    let pixels = solid_rgba(4, 4, [12, 34, 56, 255]);
    let rect = CellRect::new(1, 1, 2, 2);
    let clip = CellRect::new(0, 0, 6, 4);

    presenter.begin_frame();
    assert!(presenter.present(
        buf.curr_mut(),
        rect,
        clip,
        &PixelBuffer::new(&pixels, 4, 4),
        1.0,
        0
    ));
    assert!(buf.curr().get(1, 1).expect("c").flags.contains(CellFlags::SKIP));
    assert!(buf.curr().get(2, 2).expect("c").flags.contains(CellFlags::SKIP));

    flusher.flush_with_rasters(&buf, None, Some(&mut presenter), &mut out);
    buf.commit_present();
    let s = String::from_utf8(out.clone()).expect("utf8");
    assert!(s.contains("\x1b[2;2H\x1b]1337;File=inline=1;width=2;height=2;"), "{s:?}");
    assert!(s.contains("\x07"), "missing BEL terminator: {s:?}");

    // Second identical frame emits 0 bytes (cached & unchanged placement).
    out.clear();
    presenter.begin_frame();
    assert!(presenter.present(
        buf.curr_mut(),
        rect,
        clip,
        &PixelBuffer::new(&pixels, 4, 4),
        1.0,
        0
    ));
    flusher.flush_with_rasters(&buf, None, Some(&mut presenter), &mut out);
    assert!(out.is_empty());
}

#[test]
fn iterm2_partial_clip_falls_back_to_half_blocks() {
    let mut presenter = PixelPresenter::new(RasterProtocol::Iterm2);
    let mut grid = CellGrid::new(6, 4);
    let pixels = solid_rgba(4, 4, [200, 10, 10, 255]);
    let world = CellRect::new(0, 0, 4, 2);
    let clip = CellRect::new(0, 0, 2, 2); // partially clipped

    presenter.begin_frame();
    assert!(presenter.present(
        &mut grid,
        world,
        clip,
        &PixelBuffer::new(&pixels, 4, 4),
        1.0,
        0
    ));
    // Must not use SKIP or queue OSC 1337 when partially clipped.
    assert!(!grid.get(0, 0).expect("c").flags.contains(CellFlags::SKIP));
    assert_eq!(grid.get(0, 0).expect("c").bg, TermColor::Rgb(200, 10, 10));
    assert!(!presenter.has_pending_escapes(false));
}

#[cfg(unix)]
#[test]
fn kitty_shm_emits_ts_with_exact_size_and_tmux_wrap() {
    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine;
    use std::ffi::CString;

    let mut presenter = PixelPresenter::new(RasterProtocol::KittyShm);
    presenter.set_tmux_passthrough(true);
    let mut buf = CellBuffer::new(4, 3);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();

    let pixels = solid_rgba(4, 4, [12, 180, 240, 255]);
    presenter.begin_frame();
    assert!(presenter.present(
        buf.curr_mut(),
        CellRect::new(0, 0, 2, 2),
        CellRect::new(0, 0, 4, 3),
        &PixelBuffer::new(&pixels, 4, 4),
        1.0,
        0
    ));
    flusher.flush_with_rasters(&buf, None, Some(&mut presenter), &mut out);
    let s = String::from_utf8(out).expect("utf8");
    assert!(s.contains("\x1bPtmux;\x1b\x1b_Ga=T,f=32,s=4,v=4,S=64,i=1,c=2,r=2,U=1,t=s,q=2;"), "{s:?}");

    // Extract base64 shm name and unlink so the unit test leaks zero shm objects.
    let after = s.split("t=s,q=2;").nth(1).expect("shm payload");
    let b64 = after.split('\x1b').next().expect("b64 before ST");
    let name_bytes = BASE64.decode(b64).expect("valid base64");
    let name = String::from_utf8(name_bytes).expect("utf8 shm name");
    assert!(name.starts_with("/nv-tui-"), "unexpected shm name: {name}");
    assert!(name.len() < 31, "macOS PSHMNAMLEN limit exceeded: {name}");
    let c_name = CString::new(name).expect("cstr");
    // SAFETY: `c_name` is a valid NUL-terminated POSIX shm name created by the test above.
    unsafe {
        libc::shm_unlink(c_name.as_ptr());
    }
}

#[cfg(feature = "sixel")]
#[test]
fn sixel_feature_encodes_dcs_q_sequence() {
    let mut presenter = PixelPresenter::new(RasterProtocol::Sixel);
    let mut buf = CellBuffer::new(4, 3);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::new();

    let pixels = solid_rgba(8, 12, [20, 180, 90, 255]);
    let rect = CellRect::new(0, 0, 2, 2);
    let clip = CellRect::new(0, 0, 4, 3);

    presenter.begin_frame();
    assert!(presenter.present(
        buf.curr_mut(),
        rect,
        clip,
        &PixelBuffer::new(&pixels, 8, 12),
        1.0,
        0
    ));
    flusher.flush_with_rasters(&buf, None, Some(&mut presenter), &mut out);
    let s = String::from_utf8(out).expect("utf8");
    assert!(s.contains("\x1bP"), "expected Sixel DCS start: {s:?}");
    assert!(s.contains("\x1b\\"), "expected Sixel ST end: {s:?}");
}

#[test]
fn kitty_pending_upload_survives_coalesced_paint_before_flush() {
    let mut presenter = PixelPresenter::new(RasterProtocol::KittyDirect);
    let mut buf = CellBuffer::new(6, 3);
    let rgba = solid_rgba(4, 4, [10, 20, 30, 255]);
    let pixels = PixelBuffer::new(&rgba, 4, 4);
    let rect = CellRect::new(0, 0, 4, 2);

    // Paint twice before a single flush (e.g. `commit` + explicit `paint_with_store`).
    presenter.begin_frame();
    assert!(presenter.present(buf.curr_mut(), rect, rect, &pixels, 1.0, 9));
    presenter.begin_frame();
    assert!(presenter.present(buf.curr_mut(), rect, rect, &pixels, 1.0, 9));

    let mut out = Vec::new();
    presenter.emit_pre_cell_escapes(&mut out);
    let s = String::from_utf8_lossy(&out);
    assert!(
        s.contains("\x1b_Ga=T") && s.contains("U=1"),
        "pending Kitty upload must survive coalesced paints before flush: {s:?}"
    );
}
