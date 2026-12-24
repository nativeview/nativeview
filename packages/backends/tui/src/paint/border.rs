//! Box-drawing border and focus-ring stroke rendering onto a [`CellGrid`].

use nativeview_abi::ColorRgba;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{blend_over, contrast_ratio, ensure_focus_contrast, TermColor};
use crate::units::CellRect;

/// Box-drawing glyph set for borders and outlines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BorderGlyphs {
    /// Top-left corner (`┌`, `╭`, `┏`, `╔`).
    pub tl: char,
    /// Top-right corner (`┐`, `╮`, `┓`, `╗`).
    pub tr: char,
    /// Bottom-left corner (`└`, `╰`, `┗`, `╚`).
    pub bl: char,
    /// Bottom-right corner (`┘`, `╯`, `┛`, `╝`).
    pub br: char,
    /// Horizontal edge (`─`, `━`, `═`).
    pub h: char,
    /// Vertical edge (`│`, `┃`, `║`).
    pub v: char,
}

impl BorderGlyphs {
    /// Sharp single-line box drawing (`┌┐└┘─│`).
    pub const SHARP: Self = Self {
        tl: '┌',
        tr: '┐',
        bl: '└',
        br: '┘',
        h: '─',
        v: '│',
    };

    /// Rounded single-line box drawing (`╭╮╰╯─│`).
    pub const ROUNDED: Self = Self {
        tl: '╭',
        tr: '╮',
        bl: '╰',
        br: '╯',
        h: '─',
        v: '│',
    };

    /// Heavy box drawing (`┏┓┗┛━┃`) for thick borders and focus rings.
    pub const HEAVY: Self = Self {
        tl: '┏',
        tr: '┓',
        bl: '┗',
        br: '┛',
        h: '━',
        v: '┃',
    };

    /// Double-line box drawing (`╔╗╚╝═║`) for `BorderStyle::Double`.
    pub const DOUBLE: Self = Self {
        tl: '╔',
        tr: '╗',
        bl: '╚',
        br: '╝',
        h: '═',
        v: '║',
    };

    /// Dashed box drawing (`┌┐└┘┄┆`) for `BorderStyle::Dashed`.
    pub const DASHED: Self = Self {
        tl: '┌',
        tr: '┐',
        bl: '└',
        br: '┘',
        h: '┄',
        v: '┆',
    };

    /// Dotted box drawing (`┌┐└┘┈┊`) for `BorderStyle::Dotted`.
    pub const DOTTED: Self = Self {
        tl: '┌',
        tr: '┐',
        bl: '└',
        br: '┘',
        h: '┈',
        v: '┊',
    };

    /// Picks the box-drawing glyph set for a border or outline with `radius`, `stroke_width`,
    /// and [`nativeview_tables::tables::BorderStyle`].
    #[inline]
    pub fn for_border_style(
        radius: f32,
        stroke_width: f32,
        is_outline: bool,
        style: nativeview_tables::tables::BorderStyle,
    ) -> Self {
        match style {
            nativeview_tables::tables::BorderStyle::Double => Self::DOUBLE,
            nativeview_tables::tables::BorderStyle::Dashed => Self::DASHED,
            nativeview_tables::tables::BorderStyle::Dotted => Self::DOTTED,
            nativeview_tables::tables::BorderStyle::Solid
            | nativeview_tables::tables::BorderStyle::None => {
                Self::for_style(radius, stroke_width, is_outline)
            }
        }
    }

    /// Picks the box-drawing glyph set for a border or outline with `radius` and `stroke_width`.
    #[inline]
    pub fn for_style(radius: f32, stroke_width: f32, is_outline: bool) -> Self {
        if is_outline || stroke_width >= 2.5 {
            if radius > 0.5 && !is_outline {
                Self::ROUNDED
            } else {
                Self::HEAVY
            }
        } else if radius > 0.5 {
            Self::ROUNDED
        } else {
            Self::SHARP
        }
    }
}

/// Draws per-side box borders (`Top`/`Right`/`Bottom`/`Left`) onto `grid`.
#[allow(clippy::too_many_arguments)]
pub fn stroke_per_side_box_border(
    grid: &mut CellGrid,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    clip: CellRect,
    radius: f32,
    borders: &nativeview_tables::tables::ResolvedBoxBorders,
    opacity: f32,
) {
    use nativeview_tables::tables::BorderStyle;
    if x1 <= x0 || y1 <= y0 || clip.width == 0 || clip.height == 0 {
        return;
    }
    let eff = |c: nativeview_store::Rgba| -> ColorRgba {
        let mut rgba = ColorRgba::from(c);
        rgba.a = ((f32::from(rgba.a) * opacity).round()).clamp(0.0, 255.0) as u8;
        rgba
    };
    let draw_cell = |grid: &mut CellGrid, x: i32, y: i32, ch: char, col: ColorRgba| {
        if col.a == 0 || x < 0 || y < 0 {
            return;
        }
        let ux = x as u16;
        let uy = y as u16;
        if !clip.contains(ux, uy) {
            return;
        }
        let existing_bg = grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
        let bg = grid.cell_bg_rgba(ux, uy);
        let fg = TermColor::from_rgba(blend_over(col, bg));
        grid.set_char(ux, uy, ch, fg, existing_bg, CellAttrs::NONE);
    };

    let [top, right, bottom, left] = borders.sides;
    if top.width > 0.0 && top.style != BorderStyle::None {
        let g = BorderGlyphs::for_border_style(radius, top.width, false, top.style);
        let c = eff(top.color);
        for x in x0..x1 {
            draw_cell(grid, x, y0, g.h, c);
        }
    }
    if bottom.width > 0.0 && bottom.style != BorderStyle::None {
        let g = BorderGlyphs::for_border_style(radius, bottom.width, false, bottom.style);
        let c = eff(bottom.color);
        for x in x0..x1 {
            draw_cell(grid, x, y1 - 1, g.h, c);
        }
    }
    if left.width > 0.0 && left.style != BorderStyle::None {
        let g = BorderGlyphs::for_border_style(radius, left.width, false, left.style);
        let c = eff(left.color);
        for y in y0..y1 {
            draw_cell(grid, x0, y, g.v, c);
        }
    }
    if right.width > 0.0 && right.style != BorderStyle::None {
        let g = BorderGlyphs::for_border_style(radius, right.width, false, right.style);
        let c = eff(right.color);
        for y in y0..y1 {
            draw_cell(grid, x1 - 1, y, g.v, c);
        }
    }
}

/// Draws a clipped box-drawing border along the perimeter of `(x0, y0)..(x1, y1)` in signed cell
/// coordinates, preserving each cell's existing background while blending `stroke_color` onto it.
#[allow(clippy::too_many_arguments)]
pub fn stroke_box_border(
    grid: &mut CellGrid,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    clip: CellRect,
    glyphs: BorderGlyphs,
    stroke_color: ColorRgba,
    attrs: CellAttrs,
) {
    stroke_box_border_compact(
        grid,
        x0,
        y0,
        x1,
        y1,
        clip,
        glyphs,
        stroke_color,
        attrs,
        None,
        false,
    );
}

/// Draws a clipped box-drawing border along `(x0, y0)..(x1, y1)`, framing compact 1-row and 2-row
/// controls cleanly on their single content row (`content_row`) instead of emitting dangling empty
/// pipe rows, suppressing invisible `border_color == fill_color` edge pipes on compact controls,
/// and enforcing legible contrast when `is_outline` is `true`.
#[allow(clippy::too_many_arguments)]
pub fn stroke_box_border_compact(
    grid: &mut CellGrid,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    clip: CellRect,
    glyphs: BorderGlyphs,
    stroke_color: ColorRgba,
    attrs: CellAttrs,
    content_row: Option<i32>,
    is_hairline: bool,
) {
    stroke_box_border_styled(
        grid,
        x0,
        y0,
        x1,
        y1,
        clip,
        glyphs,
        stroke_color,
        attrs,
        content_row,
        is_hairline,
        false,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn stroke_box_border_styled(
    grid: &mut CellGrid,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    clip: CellRect,
    glyphs: BorderGlyphs,
    stroke_color: ColorRgba,
    attrs: CellAttrs,
    content_row: Option<i32>,
    is_hairline: bool,
    is_outline: bool,
) {
    if stroke_color.a == 0 || x1 <= x0 || y1 <= y0 || clip.is_empty() {
        return;
    }

    let left = x0;
    let right = x1 - 1;
    let top = y0;
    let bottom = y1 - 1;
    let compact_control = !is_outline && !is_hairline && bottom - top <= 1;
    // 2-col compact controls (`right - left <= 1`) have zero interior columns, so `│` pipes
    // consume the entire box; larger non-capsule controls (e.g. 3-col `⌘K` keycaps) keep edges,
    // while `<= 4`-col full capsules are suppressed in `stroke_world_rect`.
    if compact_control && left < right && right - left <= 1 {
        return;
    }

    let clip_x0 = i32::from(clip.x);
    let clip_x1 = i32::from(clip.right());
    let clip_y0 = i32::from(clip.y);
    let clip_y1 = i32::from(clip.bottom());

    let put = |grid: &mut CellGrid, cx: i32, cy: i32, ch: char| {
        if cx < clip_x0 || cx >= clip_x1 || cy < clip_y0 || cy >= clip_y1 {
            return;
        }
        let ux = cx as u16;
        let uy = cy as u16;
        let existing_bg = grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
        let bg_rgba = grid.cell_bg_rgba(ux, uy);
        let mut fg_rgba = blend_over(stroke_color, bg_rgba);
        // On compact 1–2 row controls (e.g. solid-fill badges), suppress invisible border pipes
        // whose color matches the underlying fill so plain-text & NO_COLOR output stays crisp.
        if compact_control
            && fg_rgba.r == bg_rgba.r
            && fg_rgba.g == bg_rgba.g
            && fg_rgba.b == bg_rgba.b
        {
            return;
        }
        if is_outline && contrast_ratio(fg_rgba, bg_rgba) < 1.5 {
            fg_rgba = ensure_focus_contrast(fg_rgba, bg_rgba);
        }
        grid.set_char(ux, uy, ch, TermColor::from_rgba(fg_rgba), existing_bg, attrs);
    };

    if top == bottom && left == right {
        if is_outline {
            if left >= clip_x0 && left < clip_x1 && top >= clip_y0 && top < clip_y1 {
                let ux = left as u16;
                let uy = top as u16;
                let bg_rgba = grid.cell_bg_rgba(ux, uy);
                let fg_rgba = ensure_focus_contrast(blend_over(stroke_color, bg_rgba), bg_rgba);
                if let Some(cell) = grid.get_mut(ux, uy) {
                    cell.fg = TermColor::from_rgba(fg_rgba);
                    cell.attrs = cell
                        .attrs
                        .union(CellAttrs::REVERSE)
                        .union(CellAttrs::BOLD);
                }
            }
        } else {
            put(grid, left, top, '▪');
        }
        return;
    }
    if top == bottom {
        if is_hairline {
            let sx = left.max(clip_x0);
            let ex = right.min(clip_x1 - 1);
            for x in sx..=ex {
                put(grid, x, top, glyphs.h);
            }
        } else {
            put(grid, left, top, glyphs.v);
            put(grid, right, top, glyphs.v);
        }
        return;
    }
    if left == right {
        let sy = top.max(clip_y0);
        let ey = bottom.min(clip_y1 - 1);
        for y in sy..=ey {
            put(grid, left, y, glyphs.v);
        }
        return;
    }

    // Compact 2-row controls (e.g. buttons/badges at 24-40pt height) have zero interior rows if
    // both top and bottom horizontal borders are drawn. Frame only the control's centered label
    // row on left and right edges so no dangling empty `│    │` pipe row is emitted.
    if bottom - top == 1 {
        let row = content_row.unwrap_or(top).clamp(top, bottom);
        put(grid, left, row, glyphs.v);
        put(grid, right, row, glyphs.v);
        return;
    }

    // Corners
    put(grid, left, top, glyphs.tl);
    put(grid, right, top, glyphs.tr);
    put(grid, left, bottom, glyphs.bl);
    put(grid, right, bottom, glyphs.br);

    // Top & bottom edges
    let hx0 = (left + 1).max(clip_x0);
    let hx1 = (right - 1).min(clip_x1 - 1);
    for x in hx0..=hx1 {
        put(grid, x, top, glyphs.h);
        put(grid, x, bottom, glyphs.h);
    }

    // Left & right edges
    let vy0 = (top + 1).max(clip_y0);
    let vy1 = (bottom - 1).min(clip_y1 - 1);
    for y in vy0..=vy1 {
        put(grid, left, y, glyphs.v);
        put(grid, right, y, glyphs.v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_two_row_box_frames_only_content_row() {
        let mut grid = CellGrid::new(10, 4);
        let clip = CellRect::new(0, 0, 10, 4);
        stroke_box_border_compact(
            &mut grid,
            1,
            1,
            8,
            3,
            clip,
            BorderGlyphs::SHARP,
            ColorRgba::WHITE,
            CellAttrs::NONE,
            Some(2),
            false,
        );
        // Row 1 must stay clean (no dangling pipes).
        assert_eq!(grid.glyph_str(1, 1), " ");
        assert_eq!(grid.glyph_str(7, 1), " ");
        // Row 2 (content row) is framed on left and right edges.
        assert_eq!(grid.glyph_str(1, 2), "│");
        assert_eq!(grid.glyph_str(7, 2), "│");
    }

    #[test]
    fn one_row_control_frames_edges_while_hairline_draws_rule() {
        let mut grid = CellGrid::new(8, 2);
        let clip = CellRect::new(0, 0, 8, 2);
        stroke_box_border_compact(
            &mut grid,
            0,
            0,
            6,
            1,
            clip,
            BorderGlyphs::SHARP,
            ColorRgba::WHITE,
            CellAttrs::NONE,
            Some(0),
            false,
        );
        assert_eq!(grid.glyph_str(0, 0), "│");
        assert_eq!(grid.glyph_str(1, 0), " ");
        assert_eq!(grid.glyph_str(5, 0), "│");

        stroke_box_border_compact(
            &mut grid,
            0,
            1,
            6,
            2,
            clip,
            BorderGlyphs::SHARP,
            ColorRgba::WHITE,
            CellAttrs::NONE,
            Some(1),
            true,
        );
        for x in 0..6 {
            assert_eq!(grid.glyph_str(x, 1), "─");
        }
    }

    #[test]
    fn one_by_one_outline_preserves_glyph_with_reverse_bold() {
        let mut grid = CellGrid::new(4, 2);
        grid.set_char(
            1,
            0,
            'X',
            TermColor::from_rgba(ColorRgba::WHITE),
            TermColor::from_rgba(ColorRgba::BLACK),
            CellAttrs::NONE,
        );
        let clip = CellRect::new(0, 0, 4, 2);
        stroke_box_border_styled(
            &mut grid,
            1,
            0,
            2,
            1,
            clip,
            BorderGlyphs::HEAVY,
            ColorRgba::rgb(20, 20, 20),
            CellAttrs::BOLD,
            Some(0),
            false,
            true,
        );
        assert_eq!(grid.glyph_str(1, 0), "X", "1x1 outline must not overwrite glyph with ▪");
        let cell = grid.get(1, 0).expect("cell");
        assert!(cell.attrs.contains(CellAttrs::REVERSE));
        assert!(cell.attrs.contains(CellAttrs::BOLD));
    }
}
