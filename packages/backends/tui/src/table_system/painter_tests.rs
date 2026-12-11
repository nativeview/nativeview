//! Unit tests for [`super::TuiPainter`] clipping, wide characters, contrast, and signed-origin
//! raster presentation.

use nativeview_abi::ColorRgba;

use crate::cell::{CellAttrs, CellFlags, CellGrid};
use crate::color::{contrast_ratio, TermColor};
use crate::raster::{
    PixelBuffer, PixelPresenter, RasterFallback, RasterProtocol, PLACEHOLDER_CHAR,
    ROWCOL_DIACRITICS,
};
use crate::units::{CellMetrics, CellRect};

use super::TuiPainter;

fn make_painter<'a>(
    grid: &'a mut CellGrid,
    ox: i32,
    oy: i32,
    w: u16,
    h: u16,
    clip: CellRect,
    presenter: Option<&'a mut PixelPresenter>,
) -> TuiPainter<'a> {
    TuiPainter::with_presenter(
        grid,
        ox,
        oy,
        w,
        h,
        clip,
        CellMetrics::default(),
        true,
        1.0,
        ColorRgba::WHITE,
        true,
        false,
        false,
        false,
        presenter,
    )
}

#[test]
fn negative_scrolled_origin_clips_left_and_top_without_shifting() {
    let mut grid = CellGrid::new(6, 3);
    let clip = CellRect::new(0, 0, 6, 3);
    let mut p = make_painter(&mut grid, -2, -1, 8, 3, clip, None);
    // Row 0 is offscreen at y=-1; row 1 lands at grid y=0; cols 0..2 are clipped at x=-2..-1.
    p.draw_text(0, 0, "OFFSCREEN", ColorRgba::WHITE, CellAttrs::NONE);
    p.draw_text(0, 1, "ABCDEFGH", ColorRgba::WHITE, CellAttrs::NONE);
    p.put_char(1, 2, 'X', ColorRgba::WHITE, None, CellAttrs::NONE);
    p.put_char(2, 2, 'Y', ColorRgba::WHITE, None, CellAttrs::NONE);

    assert_eq!(grid.glyph_str(0, 0), "C");
    assert_eq!(grid.glyph_str(1, 0), "D");
    assert_eq!(grid.glyph_str(5, 0), "H");
    assert_eq!(grid.glyph_str(0, 1), "Y");
}

#[test]
fn negative_scrolled_origin_clips_rasters_without_squishing_or_thrashing() {
    // 4×8 image: top 4 rows red, bottom 4 rows blue. In a 4×4 cell box, rows 0..2 are red and
    // rows 2..4 are blue. Scrolled to y = -2, only rows 2..4 (pure blue) should be visible at y=0..2!
    let mut rgba = Vec::with_capacity(4 * 8 * 4);
    for y in 0..8 {
        let px = if y < 4 { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
        for _ in 0..4 {
            rgba.extend_from_slice(&px);
        }
    }
    let pb = PixelBuffer::new(&rgba, 4, 8);
    let clip = CellRect::new(0, 0, 6, 4);

    // 1. HalfBlock fallback: visible rows y=0,1 must be pure blue (NOT squished red+blue).
    let mut g_hb = CellGrid::new(6, 4);
    {
        let mut p = make_painter(&mut g_hb, 0, -2, 4, 4, clip, None);
        assert!(p.paint_raster_fallback(CellRect::new(0, 0, 4, 4), &pb, RasterFallback::HalfBlock));
    }
    assert_eq!(g_hb.get(0, 0).expect("c").bg, TermColor::Rgb(0, 0, 255));
    assert_eq!(g_hb.get(0, 1).expect("c").bg, TermColor::Rgb(0, 0, 255));

    // 2. Kitty U=1: unscrolled upload + scrolled negative-origin repaint must hit the SAME cache
    //    slot (0 extra uploads) and write row diacritic index 2 at grid row 0!
    let mut kitty = PixelPresenter::new(RasterProtocol::KittyDirect);
    let mut g_k = CellGrid::new(6, 4);
    kitty.begin_frame();
    {
        let mut p = make_painter(&mut g_k, 0, 0, 4, 4, clip, Some(&mut kitty));
        assert!(p.paint_raster_keyed(CellRect::new(0, 0, 4, 4), 7, &pb));
    }
    assert_eq!(kitty.stats().uploads, 1);

    g_k.clear();
    kitty.begin_frame();
    {
        let mut p = make_painter(&mut g_k, -1, -2, 4, 4, clip, Some(&mut kitty));
        assert!(p.paint_raster_keyed(CellRect::new(0, 0, 4, 4), 7, &pb));
    }
    assert_eq!(kitty.stats().uploads, 1, "negative-origin scroll must hit Kitty upload cache");
    assert_eq!(kitty.stats().cache_hits, 1);
    let expected = format!(
        "{}{}{}",
        PLACEHOLDER_CHAR, ROWCOL_DIACRITICS[2], ROWCOL_DIACRITICS[1]
    );
    assert_eq!(g_k.glyph_str(0, 0), expected);

    // 3. iTerm2: negative-origin scroll is partially clipped -> must fall back to cropped blocks
    //    (blue, NOT SKIP / squished direct OSC 1337).
    let mut iterm = PixelPresenter::new(RasterProtocol::Iterm2);
    let mut g_it = CellGrid::new(6, 4);
    iterm.begin_frame();
    {
        let mut p = make_painter(&mut g_it, 0, -2, 4, 4, clip, Some(&mut iterm));
        assert!(p.paint_raster_keyed(CellRect::new(0, 0, 4, 4), 0, &pb));
    }
    assert!(!g_it.get(0, 0).expect("c").flags.contains(CellFlags::SKIP));
    assert_eq!(g_it.get(0, 0).expect("c").bg, TermColor::Rgb(0, 0, 255));
    assert!(!iterm.has_pending_escapes(false));
}

#[test]
fn put_char_handles_wide_chars_and_rejects_control_chars() {
    let mut grid = CellGrid::new(4, 1);
    let clip = CellRect::new(0, 0, 4, 1);
    {
        let mut p = make_painter(&mut grid, 0, 0, 4, 1, clip, None);
        // Control chars must be silently ignored.
        p.put_char(0, 0, '\x1b', ColorRgba::WHITE, None, CellAttrs::NONE);
        p.put_char(1, 0, '\n', ColorRgba::WHITE, None, CellAttrs::NONE);
        p.put_char(2, 0, '\r', ColorRgba::WHITE, None, CellAttrs::NONE);
    }
    assert_eq!(grid.glyph_str(0, 0), " ");
    assert_eq!(grid.glyph_str(1, 0), " ");

    {
        let mut p = make_painter(&mut grid, 0, 0, 4, 1, clip, None);
        // Wide char at col 0 occupies cols 0..2 with continuation at col 1.
        p.put_char(0, 0, '界', ColorRgba::WHITE, None, CellAttrs::NONE);
        // Wide char at last col (col 3) does not fit within clip width 4 -> rejected.
        p.put_char(3, 0, '界', ColorRgba::WHITE, None, CellAttrs::NONE);
    }
    assert_eq!(grid.glyph_str(0, 0), "界");
    assert!(grid.get(1, 0).expect("cont").is_continuation());
    assert_eq!(grid.glyph_str(3, 0), " ");
}

#[test]
fn stroke_focus_ring_enforces_wcag_contrast() {
    let mut grid = CellGrid::new(6, 3);
    let dark_bg = ColorRgba::rgb(15, 23, 42);
    grid.set_default_bg(dark_bg);
    grid.clear();
    let clip = CellRect::new(0, 0, 6, 3);
    let mut p = make_painter(&mut grid, 0, 0, 6, 3, clip, None);
    // Very low-contrast focus color against dark_bg must be brightened to >= 3.0:1.
    p.stroke_focus_ring(CellRect::new(0, 0, 6, 3), ColorRgba::rgb(25, 35, 55));
    let fg = grid
        .get(0, 0)
        .and_then(|c| c.fg.to_rgb())
        .map(|(r, g, b)| ColorRgba::rgb(r, g, b))
        .expect("focus cell fg");
    assert!(
        contrast_ratio(fg, dark_bg) >= 3.0,
        "focus ring contrast must be >= 3.0, got {:.2}",
        contrast_ratio(fg, dark_bg)
    );
}
