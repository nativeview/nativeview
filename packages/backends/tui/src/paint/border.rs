//! Box-drawing border and focus-ring stroke rendering onto a [`CellGrid`].

use nativeview_abi::ColorRgba;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{blend_over, TermColor};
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
    if stroke_color.a == 0 || x1 <= x0 || y1 <= y0 || clip.is_empty() {
        return;
    }

    let left = x0;
    let right = x1 - 1;
    let top = y0;
    let bottom = y1 - 1;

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
        let fg_rgba = blend_over(stroke_color, bg_rgba);
        grid.set_char(ux, uy, ch, TermColor::from_rgba(fg_rgba), existing_bg, attrs);
    };

    if top == bottom && left == right {
        put(grid, left, top, '▪');
        return;
    }
    if top == bottom {
        let sx = left.max(clip_x0);
        let ex = right.min(clip_x1 - 1);
        for x in sx..=ex {
            put(grid, x, top, glyphs.h);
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
    // both top and bottom horizontal borders are drawn; frame them on left and right edges so
    // centered labels stay legible without colliding with horizontal border strokes.
    if bottom - top == 1 {
        put(grid, left, top, glyphs.v);
        put(grid, right, top, glyphs.v);
        put(grid, left, bottom, glyphs.v);
        put(grid, right, bottom, glyphs.v);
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
