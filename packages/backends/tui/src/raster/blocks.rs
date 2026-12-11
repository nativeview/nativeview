//! Zero-allocation pure-Unicode sub-cell pixel rasterizers (`HalfBlock`, `Quadrant`, `Sextant`,
//! and `Braille`) plus borrowed RGBA8 [`PixelBuffer`] helpers.

use nativeview_abi::ColorRgba;
use nativeview_hash::xxh64;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{apply_opacity, blend_over, TermColor};
use crate::units::{CellRect, SignedCellRect};

/// Pure-Unicode fallback mode for rendering RGBA8 pixel buffers onto a terminal cell grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RasterFallback {
    /// 1×2 sub-pixels per cell (`▀` with fg = top, bg = bottom; universal font support).
    #[default]
    HalfBlock,
    /// 2×2 sub-pixels per cell (Unicode Block Elements quadrants `▘▝▀▖▌▞▛▗▚▐▜▄▙▟█`).
    Quadrant,
    /// 2×3 sub-pixels per cell (Unicode 13 Symbols for Legacy Computing sextants `U+1FB00..=U+1FB3B`).
    Sextant,
    /// 2×4 sub-pixels per cell (Unicode Braille Patterns `U+2800..=U+28FF`, high-density line art).
    Braille,
}

impl RasterFallback {
    /// Sub-pixel resolution `(sub_x, sub_y)` per terminal cell.
    #[inline]
    pub const fn subcell_dims(self) -> (u32, u32) {
        match self {
            Self::HalfBlock => (1, 2),
            Self::Quadrant => (2, 2),
            Self::Sextant => (2, 3),
            Self::Braille => (2, 4),
        }
    }

    /// Stable numeric tag used in cache keys.
    #[inline]
    pub const fn key_tag(self) -> u8 {
        match self {
            Self::HalfBlock => 10,
            Self::Quadrant => 11,
            Self::Sextant => 12,
            Self::Braille => 13,
        }
    }
}

/// Borrowed straight-alpha RGBA8 pixel buffer submitted to [`super::PixelPresenter`].
#[derive(Debug, Clone, Copy)]
pub struct PixelBuffer<'a> {
    /// Tightly packed row-major RGBA8 bytes (`width * height * 4` bytes).
    pub rgba: &'a [u8],
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl<'a> PixelBuffer<'a> {
    /// Constructs a borrowed RGBA8 pixel buffer view.
    #[inline]
    pub const fn new(rgba: &'a [u8], width: u32, height: u32) -> Self {
        Self {
            rgba,
            width,
            height,
        }
    }

    /// Returns `true` when dimensions are non-zero and `rgba` holds at least `width * height * 4`
    /// bytes without integer overflow.
    #[inline]
    pub fn is_valid(&self) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        self.expected_byte_len()
            .is_some_and(|need| self.rgba.len() >= need)
    }

    /// Exact tightly packed byte length `width * height * 4`, or `None` on overflow.
    #[inline]
    pub fn expected_byte_len(&self) -> Option<usize> {
        let pixels = usize::try_from(self.width)
            .ok()?
            .checked_mul(usize::try_from(self.height).ok()?)?;
        pixels.checked_mul(4)
    }

    /// Tightly packed byte slice of exactly `width * height * 4` bytes, or `None` if invalid.
    #[inline]
    pub fn tight_bytes(&self) -> Option<&'a [u8]> {
        let len = self.expected_byte_len()?;
        self.rgba.get(..len)
    }

    /// Deterministic `xxh64` content hash of pixel data and dimensions.
    #[inline]
    pub fn content_hash(&self) -> u64 {
        let seed = (u64::from(self.width) << 32) | u64::from(self.height);
        match self.tight_bytes() {
            Some(bytes) => xxh64(bytes, seed),
            None => seed,
        }
    }
}

#[inline]
const fn demultiply_px(s: [u8; 4]) -> [u8; 4] {
    let a = s[3];
    if a == 0 {
        [0, 0, 0, 0]
    } else if a == 255 {
        s
    } else {
        let a16 = a as u16;
        let half = a16 / 2;
        let sr = if s[0] < a { s[0] } else { a } as u16;
        let sg = if s[1] < a { s[1] } else { a } as u16;
        let sb = if s[2] < a { s[2] } else { a } as u16;
        let r = (sr * 255 + half) / a16;
        let g = (sg * 255 + half) / a16;
        let b = (sb * 255 + half) / a16;
        [
            if r > 255 { 255 } else { r as u8 },
            if g > 255 { 255 } else { g as u8 },
            if b > 255 { 255 } else { b as u8 },
            a,
        ]
    }
}

/// Converts premultiplied RGBA8 pixels in `src` into straight-alpha RGBA8 pixels in `dst`
/// with zero heap allocations.
pub fn demultiply_premul_rgba_into(src: &[u8], dst: &mut [u8]) {
    let (src_px, _) = src.as_chunks::<4>();
    let (dst_px, _) = dst.as_chunks_mut::<4>();
    for (s, d) in src_px.iter().zip(dst_px.iter_mut()) {
        *d = demultiply_px(*s);
    }
}

/// Converts premultiplied RGBA8 pixels in `rgba` into straight-alpha RGBA8 pixels in place
/// with zero heap allocations.
pub fn demultiply_premul_rgba_in_place(rgba: &mut [u8]) {
    let (px, _) = rgba.as_chunks_mut::<4>();
    for p in px {
        *p = demultiply_px(*p);
    }
}

const QUADRANT_CHARS: [char; 16] = [
    ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
];

/// Maps a 6-bit 2×3 sextant bitmask (`bit 0 = TL, 1 = TR, 2 = ML, 3 = MR, 4 = BL, 5 = BR`) to its
/// Unicode 13 character (`U+1FB00..=U+1FB3B`, `' '`, `'▌'`, `'▐'`, `'█'`).
#[inline]
pub const fn sextant_char(mask: u8) -> char {
    match mask & 0x3F {
        0 => ' ',
        21 => '▌',
        42 => '▐',
        63 => '█',
        m if m < 21 => match char::from_u32(0x1FB00 + (m as u32 - 1)) {
            Some(c) => c,
            None => ' ',
        },
        m if m < 42 => match char::from_u32(0x1FB14 + (m as u32 - 22)) {
            Some(c) => c,
            None => ' ',
        },
        m => match char::from_u32(0x1FB28 + (m as u32 - 43)) {
            Some(c) => c,
            None => ' ',
        },
    }
}

/// Paints `pixels` into `grid` over `world`, clipped strictly to `clip`, using pure-Unicode
/// sub-cell glyphs with zero heap allocations.
pub fn paint_blocks(
    grid: &mut CellGrid,
    world: impl Into<SignedCellRect>,
    clip: CellRect,
    pixels: &PixelBuffer<'_>,
    mode: RasterFallback,
    opacity: f32,
) -> bool {
    let world = world.into();
    if !pixels.is_valid() || world.is_empty() || opacity <= 0.0 {
        return false;
    }
    let vis = world.intersect(clip);
    if vis.is_empty() {
        return false;
    }
    match mode {
        RasterFallback::HalfBlock => paint_half_blocks(grid, world, vis, pixels, opacity),
        RasterFallback::Quadrant => paint_quadrants(grid, world, vis, pixels, opacity),
        RasterFallback::Sextant => paint_sextants(grid, world, vis, pixels, opacity),
        RasterFallback::Braille => paint_braille(grid, world, vis, pixels, opacity),
    }
    true
}

/// Box-averages pixels in the fractional region `[sx0..sx1, sy0..sy1]` mapped from sub-cell
/// `(sub_x, sub_y)` in a `(grid_w × grid_h)` sub-pixel lattice, composited over `bg` with `opacity`.
#[inline]
#[allow(clippy::too_many_arguments)]
fn sample_subcell(
    pixels: &PixelBuffer<'_>,
    sub_x: u32,
    sub_y: u32,
    grid_w: u32,
    grid_h: u32,
    bg: ColorRgba,
    opacity: f32,
) -> ColorRgba {
    let pw = pixels.width;
    let ph = pixels.height;
    let x0 = ((u64::from(sub_x) * u64::from(pw)) / u64::from(grid_w)) as u32;
    let x1 = (((u64::from(sub_x + 1) * u64::from(pw)) / u64::from(grid_w)) as u32)
        .max(x0.saturating_add(1))
        .min(pw);
    let y0 = ((u64::from(sub_y) * u64::from(ph)) / u64::from(grid_h)) as u32;
    let y1 = (((u64::from(sub_y + 1) * u64::from(ph)) / u64::from(grid_h)) as u32)
        .max(y0.saturating_add(1))
        .min(ph);

    // Cap inner stride on huge source buffers so per-cell sampling stays O(1) bounded.
    let step_x = ((x1 - x0) / 4).max(1);
    let step_y = ((y1 - y0) / 4).max(1);

    let mut r_sum: u32 = 0;
    let mut g_sum: u32 = 0;
    let mut b_sum: u32 = 0;
    let mut a_sum: u32 = 0;
    let mut count: u32 = 0;

    let stride = pw as usize * 4;
    let mut py = y0;
    while py < y1 {
        let row_off = (py as usize) * stride;
        let mut px = x0;
        while px < x1 {
            let off = row_off + (px as usize) * 4;
            if let Some(chunk) = pixels.rgba.get(off..off + 4) {
                let a = u32::from(chunk[3]);
                r_sum += u32::from(chunk[0]) * a;
                g_sum += u32::from(chunk[1]) * a;
                b_sum += u32::from(chunk[2]) * a;
                a_sum += a;
                count += 1;
            }
            px = px.saturating_add(step_x);
        }
        py = py.saturating_add(step_y);
    }

    if count == 0 || a_sum == 0 {
        return bg;
    }
    let avg = ColorRgba::rgba(
        (r_sum / a_sum) as u8,
        (g_sum / a_sum) as u8,
        (b_sum / a_sum) as u8,
        (a_sum / count) as u8,
    );
    let eff = apply_opacity(avg, opacity);
    blend_over(eff, bg)
}

#[inline]
const fn luma(c: ColorRgba) -> u32 {
    // Rec. 709 integer luminance in [0, 255 * 1024].
    218 * (c.r as u32) + 732 * (c.g as u32) + 74 * (c.b as u32)
}

#[inline]
const fn rgb_dist_sq(a: ColorRgba, b: ColorRgba) -> u32 {
    let dr = a.r as i32 - b.r as i32;
    let dg = a.g as i32 - b.g as i32;
    let db = a.b as i32 - b.b as i32;
    (dr * dr + dg * dg + db * db) as u32
}

fn paint_half_blocks(
    grid: &mut CellGrid,
    world: SignedCellRect,
    vis: CellRect,
    pixels: &PixelBuffer<'_>,
    opacity: f32,
) {
    let grid_w = u32::from(world.width);
    let grid_h = u32::from(world.height) * 2;

    for cy in vis.y..vis.bottom() {
        let rel_y = (i32::from(cy) - world.y) as u32;
        for cx in vis.x..vis.right() {
            let rel_x = (i32::from(cx) - world.x) as u32;
            let bg_rgba = grid.cell_bg_rgba(cx, cy);
            let top = sample_subcell(pixels, rel_x, rel_y * 2, grid_w, grid_h, bg_rgba, opacity);
            let bot = sample_subcell(
                pixels,
                rel_x,
                rel_y * 2 + 1,
                grid_w,
                grid_h,
                bg_rgba,
                opacity,
            );
            if top == bot {
                grid.fill_cell_bg(cx, cy, TermColor::from_rgba(top));
            } else {
                grid.set_char(
                    cx,
                    cy,
                    '▀',
                    TermColor::from_rgba(top),
                    TermColor::from_rgba(bot),
                    CellAttrs::NONE,
                );
            }
        }
    }
}

/// Splits `samples` into foreground (`mask` bit = 1) and background (`mask` bit = 0) clusters
/// using a luminance midpoint split followed by 1 k-means refinement step, returning `(mask, fg, bg)`.
fn partition_two_colors<const N: usize>(samples: &[ColorRgba; N]) -> (u8, ColorRgba, ColorRgba) {
    let mut min_l = u32::MAX;
    let mut max_l = 0u32;
    let mut min_idx = 0usize;
    let mut max_idx = 0usize;
    for (i, &c) in samples.iter().enumerate() {
        let l = luma(c);
        if l < min_l {
            min_l = l;
            min_idx = i;
        }
        if l > max_l {
            max_l = l;
            max_idx = i;
        }
    }
    if min_l == max_l {
        return (0, samples[0], samples[0]);
    }
    let mut fg_seed = samples[max_idx];
    let mut bg_seed = samples[min_idx];
    let mut mask = 0u8;

    // Two fast assignment + centroid updates over N <= 6 sub-pixels.
    for _ in 0..2 {
        let mut fg_r = 0u32;
        let mut fg_g = 0u32;
        let mut fg_b = 0u32;
        let mut fg_n = 0u32;
        let mut bg_r = 0u32;
        let mut bg_g = 0u32;
        let mut bg_b = 0u32;
        let mut bg_n = 0u32;
        mask = 0;

        for (i, &c) in samples.iter().enumerate() {
            if rgb_dist_sq(c, fg_seed) <= rgb_dist_sq(c, bg_seed) {
                mask |= 1u8 << i;
                fg_r += u32::from(c.r);
                fg_g += u32::from(c.g);
                fg_b += u32::from(c.b);
                fg_n += 1;
            } else {
                bg_r += u32::from(c.r);
                bg_g += u32::from(c.g);
                bg_b += u32::from(c.b);
                bg_n += 1;
            }
        }
        if let Some(r) = fg_r.checked_div(fg_n) {
            fg_seed = ColorRgba::rgb(r as u8, (fg_g / fg_n) as u8, (fg_b / fg_n) as u8);
        }
        if let Some(r) = bg_r.checked_div(bg_n) {
            bg_seed = ColorRgba::rgb(r as u8, (bg_g / bg_n) as u8, (bg_b / bg_n) as u8);
        }
    }

    (mask, fg_seed, bg_seed)
}

fn paint_quadrants(
    grid: &mut CellGrid,
    world: SignedCellRect,
    vis: CellRect,
    pixels: &PixelBuffer<'_>,
    opacity: f32,
) {
    let grid_w = u32::from(world.width) * 2;
    let grid_h = u32::from(world.height) * 2;

    for cy in vis.y..vis.bottom() {
        let sy = ((i32::from(cy) - world.y) as u32) * 2;
        for cx in vis.x..vis.right() {
            let sx = ((i32::from(cx) - world.x) as u32) * 2;
            let bg_rgba = grid.cell_bg_rgba(cx, cy);
            let s = [
                sample_subcell(pixels, sx, sy, grid_w, grid_h, bg_rgba, opacity),
                sample_subcell(pixels, sx + 1, sy, grid_w, grid_h, bg_rgba, opacity),
                sample_subcell(pixels, sx, sy + 1, grid_w, grid_h, bg_rgba, opacity),
                sample_subcell(pixels, sx + 1, sy + 1, grid_w, grid_h, bg_rgba, opacity),
            ];
            let (mask, fg, bg) = partition_two_colors(&s);
            let ch = QUADRANT_CHARS[usize::from(mask & 0x0F)];
            if ch == ' ' {
                grid.fill_cell_bg(cx, cy, TermColor::from_rgba(bg));
            } else if ch == '█' {
                grid.fill_cell_bg(cx, cy, TermColor::from_rgba(fg));
            } else {
                grid.set_char(
                    cx,
                    cy,
                    ch,
                    TermColor::from_rgba(fg),
                    TermColor::from_rgba(bg),
                    CellAttrs::NONE,
                );
            }
        }
    }
}

fn paint_sextants(
    grid: &mut CellGrid,
    world: SignedCellRect,
    vis: CellRect,
    pixels: &PixelBuffer<'_>,
    opacity: f32,
) {
    let grid_w = u32::from(world.width) * 2;
    let grid_h = u32::from(world.height) * 3;

    for cy in vis.y..vis.bottom() {
        let sy = ((i32::from(cy) - world.y) as u32) * 3;
        for cx in vis.x..vis.right() {
            let sx = ((i32::from(cx) - world.x) as u32) * 2;
            let bg_rgba = grid.cell_bg_rgba(cx, cy);
            let s = [
                sample_subcell(pixels, sx, sy, grid_w, grid_h, bg_rgba, opacity),
                sample_subcell(pixels, sx + 1, sy, grid_w, grid_h, bg_rgba, opacity),
                sample_subcell(pixels, sx, sy + 1, grid_w, grid_h, bg_rgba, opacity),
                sample_subcell(pixels, sx + 1, sy + 1, grid_w, grid_h, bg_rgba, opacity),
                sample_subcell(pixels, sx, sy + 2, grid_w, grid_h, bg_rgba, opacity),
                sample_subcell(pixels, sx + 1, sy + 2, grid_w, grid_h, bg_rgba, opacity),
            ];
            let (mask, fg, bg) = partition_two_colors(&s);
            let ch = sextant_char(mask);
            if ch == ' ' {
                grid.fill_cell_bg(cx, cy, TermColor::from_rgba(bg));
            } else if ch == '█' {
                grid.fill_cell_bg(cx, cy, TermColor::from_rgba(fg));
            } else {
                grid.set_char(
                    cx,
                    cy,
                    ch,
                    TermColor::from_rgba(fg),
                    TermColor::from_rgba(bg),
                    CellAttrs::NONE,
                );
            }
        }
    }
}

fn paint_braille(
    grid: &mut CellGrid,
    world: SignedCellRect,
    vis: CellRect,
    pixels: &PixelBuffer<'_>,
    opacity: f32,
) {
    // Braille dot bit positions indexed by (dx, dy) in 2×4 cell.
    const DOT_BITS: [[u8; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];
    let grid_w = u32::from(world.width) * 2;
    let grid_h = u32::from(world.height) * 4;

    for cy in vis.y..vis.bottom() {
        let sy = ((i32::from(cy) - world.y) as u32) * 4;
        for cx in vis.x..vis.right() {
            let sx = ((i32::from(cx) - world.x) as u32) * 2;
            let bg_term = grid.get(cx, cy).map_or(TermColor::Reset, |c| c.bg);
            let bg_rgba = grid.cell_bg_rgba(cx, cy);
            let bg_luma = luma(bg_rgba);

            let mut samples = [bg_rgba; 8];
            let mut min_l = u32::MAX;
            let mut max_l = 0u32;
            for dy in 0..4u32 {
                for dx in 0..2u32 {
                    let c = sample_subcell(pixels, sx + dx, sy + dy, grid_w, grid_h, bg_rgba, opacity);
                    let idx = (dy * 2 + dx) as usize;
                    samples[idx] = c;
                    let l = luma(c);
                    min_l = min_l.min(l);
                    max_l = max_l.max(l);
                }
            }

            // Threshold dots against either local contrast midpoint or contrast against cell bg.
            let spread = max_l.saturating_sub(min_l);
            let bg_contrast = max_l
                .abs_diff(bg_luma)
                .max(min_l.abs_diff(bg_luma));
            if bg_contrast < 12 * 1024 && spread < 12 * 1024 {
                grid.set_char(cx, cy, '⠀', TermColor::Reset, bg_term, CellAttrs::NONE);
                continue;
            }

            let lit_bright = max_l.abs_diff(bg_luma) >= min_l.abs_diff(bg_luma);
            let threshold = if spread >= 24 * 1024 {
                min_l + spread / 2
            } else if lit_bright {
                bg_luma.saturating_add(12 * 1024)
            } else {
                bg_luma.saturating_sub(12 * 1024)
            };

            let mut mask = 0u8;
            let mut r_sum = 0u32;
            let mut g_sum = 0u32;
            let mut b_sum = 0u32;
            let mut lit_count = 0u32;

            for dy in 0..4u32 {
                for dx in 0..2u32 {
                    let c = samples[(dy * 2 + dx) as usize];
                    let l = luma(c);
                    let is_lit = if lit_bright { l >= threshold } else { l <= threshold };
                    if is_lit {
                        mask |= DOT_BITS[dx as usize][dy as usize];
                        r_sum += u32::from(c.r);
                        g_sum += u32::from(c.g);
                        b_sum += u32::from(c.b);
                        lit_count += 1;
                    }
                }
            }

            let ch = char::from_u32(0x2800 + u32::from(mask)).unwrap_or('⠀');
            let fg = match r_sum.checked_div(lit_count) {
                Some(r) => TermColor::Rgb(r as u8, (g_sum / lit_count) as u8, (b_sum / lit_count) as u8),
                None => TermColor::Reset,
            };
            grid.set_char(cx, cy, ch, fg, bg_term, CellAttrs::NONE);
        }
    }
}
