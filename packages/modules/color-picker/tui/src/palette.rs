//! Terminal-friendly 4×6 color palette grid, RGB/HSV/alpha stepping, and zero-alloc formatting
//! helpers for `nativeview-color-picker-tui`.

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{BorderGlyphs, CellAttrs, CellRect, TuiPainter};
use nativeview_color_picker::{
    format_hex_rgb, format_hex_rgba, hsv_to_rgba, normalize_color_alpha, nudge_color_hue,
};
use nativeview_store::Rgba;

/// Curated 4×6 terminal palette covering neutrals, vivid primaries, deep tones, and accents.
pub const TERMINAL_PALETTE: [Rgba; 24] = [
    // Row 0: Neutrals
    Rgba::rgb(0x00, 0x00, 0x00),
    Rgba::rgb(0x33, 0x41, 0x55),
    Rgba::rgb(0x64, 0x74, 0x8B),
    Rgba::rgb(0x94, 0xA3, 0xB8),
    Rgba::rgb(0xCB, 0xD5, 0xE1),
    Rgba::rgb(0xFF, 0xFF, 0xFF),
    // Row 1: Vivid primaries
    Rgba::rgb(0xEF, 0x44, 0x44),
    Rgba::rgb(0xF9, 0x73, 0x16),
    Rgba::rgb(0xEA, 0xB3, 0x08),
    Rgba::rgb(0x22, 0xC5, 0x5E),
    Rgba::rgb(0x06, 0xB6, 0xD4),
    Rgba::rgb(0x3B, 0x82, 0xF6),
    // Row 2: Deep tones
    Rgba::rgb(0xDC, 0x26, 0x26),
    Rgba::rgb(0xD9, 0x77, 0x06),
    Rgba::rgb(0x16, 0xA3, 0x4A),
    Rgba::rgb(0x0D, 0x94, 0x88),
    Rgba::rgb(0x25, 0x63, 0xEB),
    Rgba::rgb(0x7C, 0x3A, 0xED),
    // Row 3: Accents
    Rgba::rgb(0xF4, 0x3F, 0x5E),
    Rgba::rgb(0xEC, 0x48, 0x99),
    Rgba::rgb(0xA8, 0x55, 0xF7),
    Rgba::rgb(0x63, 0x66, 0xF1),
    Rgba::rgb(0x0E, 0xA5, 0xE9),
    Rgba::rgb(0x10, 0xB9, 0x81),
];

/// Adjustable color channel for keyboard stepping in a terminal color picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorChannel {
    /// Red byte (`0..=255`).
    Red,
    /// Green byte (`0..=255`).
    Green,
    /// Blue byte (`0..=255`).
    Blue,
    /// HSV hue in degrees (`0..360`).
    Hue,
    /// HSV saturation percentage (`0..=100`).
    Saturation,
    /// HSV value/brightness percentage (`0..=100`).
    Value,
    /// Alpha byte (`0..=255`, no-op when `!supports_alpha`).
    Alpha,
}

/// Converts `color` into integer `(hue_deg 0..360, sat_pct 0..=100, val_pct 0..=100)`.
#[inline]
pub fn rgba_to_hsv(color: Rgba) -> (u16, u8, u8) {
    let r = f32::from(color.r()) / 255.0;
    let g = f32::from(color.g()) / 255.0;
    let b = f32::from(color.b()) / 255.0;
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let diff = max_c - min_c;

    let hue = if diff < 1e-6 {
        0.0
    } else if (max_c - r).abs() < 1e-6 {
        60.0 * (((g - b) / diff).rem_euclid(6.0))
    } else if (max_c - g).abs() < 1e-6 {
        60.0 * (((b - r) / diff) + 2.0)
    } else {
        60.0 * (((r - g) / diff) + 4.0)
    };
    let sat = if max_c < 1e-6 { 0.0 } else { diff / max_c };
    (
        (hue.round() as u16) % 360,
        (sat * 100.0).round().clamp(0.0, 100.0) as u8,
        (max_c * 100.0).round().clamp(0.0, 100.0) as u8,
    )
}

/// Steps a single RGB, HSV, or alpha channel of `color` by signed `delta` with zero allocations.
#[inline]
pub fn step_color_channel(
    color: Rgba,
    channel: ColorChannel,
    delta: i16,
    supports_alpha: bool,
) -> Rgba {
    let norm = normalize_color_alpha(color, supports_alpha);
    match channel {
        ColorChannel::Red => Rgba::new(
            (i16::from(norm.r()) + delta).clamp(0, 255) as u8,
            norm.g(),
            norm.b(),
            norm.a(),
        ),
        ColorChannel::Green => Rgba::new(
            norm.r(),
            (i16::from(norm.g()) + delta).clamp(0, 255) as u8,
            norm.b(),
            norm.a(),
        ),
        ColorChannel::Blue => Rgba::new(
            norm.r(),
            norm.g(),
            (i16::from(norm.b()) + delta).clamp(0, 255) as u8,
            norm.a(),
        ),
        ColorChannel::Hue => nudge_color_hue(norm, f32::from(delta), supports_alpha),
        ColorChannel::Saturation => {
            let (h, s, v) = rgba_to_hsv(norm);
            let next_s = (i16::from(s) + delta).clamp(0, 100) as f32 / 100.0;
            hsv_to_rgba(f32::from(h), next_s, f32::from(v) / 100.0, norm.a())
        }
        ColorChannel::Value => {
            let (h, s, v) = rgba_to_hsv(norm);
            let next_v = (i16::from(v) + delta).clamp(0, 100) as f32 / 100.0;
            hsv_to_rgba(f32::from(h), f32::from(s) / 100.0, next_v, norm.a())
        }
        ColorChannel::Alpha => {
            if supports_alpha {
                Rgba::new(
                    norm.r(),
                    norm.g(),
                    norm.b(),
                    (i16::from(norm.a()) + delta).clamp(0, 255) as u8,
                )
            } else {
                norm
            }
        }
    }
}

/// Returns the index (`0..24`) in [`TERMINAL_PALETTE`] closest to `color` in RGB space.
#[inline]
pub fn nearest_palette_index(color: Rgba) -> usize {
    let mut best_idx = 0usize;
    let mut best_dist = u32::MAX;
    for (idx, swatch) in TERMINAL_PALETTE.iter().enumerate() {
        let dr = i32::from(color.r()) - i32::from(swatch.r());
        let dg = i32::from(color.g()) - i32::from(swatch.g());
        let db = i32::from(color.b()) - i32::from(swatch.b());
        let dist = (dr * dr + dg * dg + db * db) as u32;
        if dist < best_dist {
            best_dist = dist;
            best_idx = idx;
        }
    }
    best_idx
}

/// Formats `color` as uppercase `#RRGGBB` (or `#RRGGBBAA` when `supports_alpha && color.a() < 255`)
/// into `buf` with zero heap allocations.
pub fn format_hex_upper(color: Rgba, supports_alpha: bool, buf: &mut [u8; 9]) -> &str {
    let len = if supports_alpha && color.a() < 255 {
        let _ = format_hex_rgba(color, buf);
        9
    } else {
        let mut rgb = [0u8; 7];
        let _ = format_hex_rgb(color, &mut rgb);
        buf[..7].copy_from_slice(&rgb);
        7
    };
    for byte in &mut buf[..len] {
        *byte = byte.to_ascii_uppercase();
    }
    // SAFETY: ASCII `#` and uppercase hex digits only.
    unsafe { core::str::from_utf8_unchecked(&buf[..len]) }
}

/// Formats `H:217 S:76% V:96%` into `buf` with zero heap allocations.
pub fn format_hsv_readout(color: Rgba, buf: &mut [u8; 20]) -> &str {
    let (h, s, v) = rgba_to_hsv(color);
    let mut pos = 0usize;
    let push_bytes = |out: &mut [u8; 20], p: &mut usize, src: &[u8]| {
        for &b in src {
            if *p < out.len() {
                out[*p] = b;
                *p += 1;
            }
        }
    };
    let push_u16 = |out: &mut [u8; 20], p: &mut usize, n: u16| {
        if n >= 100 {
            push_bytes(out, p, &[b'0' + (n / 100) as u8]);
        }
        if n >= 10 {
            push_bytes(out, p, &[b'0' + ((n / 10) % 10) as u8]);
        }
        push_bytes(out, p, &[b'0' + (n % 10) as u8]);
    };

    push_bytes(buf, &mut pos, b"H:");
    push_u16(buf, &mut pos, h);
    push_bytes(buf, &mut pos, b" S:");
    push_u16(buf, &mut pos, u16::from(s));
    push_bytes(buf, &mut pos, b"% V:");
    push_u16(buf, &mut pos, u16::from(v));
    push_bytes(buf, &mut pos, b"%");
    // SAFETY: ASCII characters only.
    unsafe { core::str::from_utf8_unchecked(&buf[..pos]) }
}

/// Resolved color theme for [`paint_color_palette_popup`] and trigger painting.
#[derive(Debug, Clone, Copy)]
pub struct ColorChrome {
    /// Control background color.
    pub bg: ColorRgba,
    /// Control border color.
    pub border: ColorRgba,
    /// Hex/HSV readout text color.
    pub text: ColorRgba,
    /// Focused border / selection marker accent color.
    pub accent: ColorRgba,
    /// Alpha checkerboard light cell color.
    pub checker_light: ColorRgba,
    /// Alpha checkerboard dark cell color.
    pub checker_dark: ColorRgba,
}

/// Paints a 2-cell color swatch (`██` when opaque; `░▒▓` shade over checkerboard when translucent)
/// at `(x, y)` inside `painter`.
pub fn paint_swatch_cells(
    painter: &mut TuiPainter<'_>,
    x: u16,
    y: u16,
    width: u16,
    color: ColorRgba,
    checker_light: ColorRgba,
    checker_dark: ColorRgba,
    disabled: bool,
) {
    if width == 0 {
        return;
    }
    let attrs = if disabled {
        CellAttrs::DIM
    } else {
        CellAttrs::NONE
    };
    if color.a == 255 {
        for dx in 0..width {
            painter.put_char(x + dx, y, '█', color, Some(color), attrs);
        }
    } else {
        let shade = if color.a < 85 {
            '░'
        } else if color.a < 170 {
            '▒'
        } else {
            '▓'
        };
        let opaque_fg = ColorRgba::rgb(color.r, color.g, color.b);
        for dx in 0..width {
            let bg = if (dx & 1) == 0 {
                checker_light
            } else {
                checker_dark
            };
            painter.put_char(x + dx, y, shade, opaque_fg, Some(bg), attrs);
        }
    }
}

/// Paints a bordered 4×6 terminal palette swatch grid and HSV readout into `rect` with zero heap
/// allocations.
#[allow(clippy::too_many_arguments)]
pub fn paint_color_palette_popup(
    painter: &mut TuiPainter<'_>,
    rect: CellRect,
    selected: Rgba,
    disabled: bool,
    focused: bool,
    chrome: &ColorChrome,
) {
    if rect.width < 20 || rect.height < 7 {
        return;
    }
    if chrome.bg.a > 0 {
        painter.fill_rect(rect, chrome.bg);
    }
    if focused && !disabled {
        painter.stroke_focus_ring(rect, chrome.accent);
    } else {
        painter.stroke_border(rect, BorderGlyphs::ROUNDED, chrome.border, CellAttrs::NONE);
    }

    let inner_w = rect.width.saturating_sub(2);
    // 6 swatches × 3 cols (`██ `) = 18 cols centered inside inner area.
    let grid_x = rect
        .x
        .saturating_add(1)
        .saturating_add(inner_w.saturating_sub(18) / 2);
    let nearest = nearest_palette_index(selected);

    for row_i in 0..4usize {
        let cy = rect.y.saturating_add(1 + row_i as u16);
        for col_i in 0..6usize {
            let idx = row_i * 6 + col_i;
            let swatch = TERMINAL_PALETTE[idx];
            let sx = grid_x.saturating_add((col_i * 3) as u16);
            let is_sel = idx == nearest;
            let swatch_c = ColorRgba::from_u32(swatch.to_word());

            if is_sel && !disabled {
                // Highlight selected swatch with corner/marker framing around 2-cell block.
                painter.put_char(sx, cy, '▸', chrome.accent, None, CellAttrs::BOLD);
                paint_swatch_cells(
                    painter,
                    sx + 1,
                    cy,
                    2,
                    swatch_c,
                    chrome.checker_light,
                    chrome.checker_dark,
                    disabled,
                );
            } else {
                paint_swatch_cells(
                    painter,
                    sx + 1,
                    cy,
                    2,
                    swatch_c,
                    chrome.checker_light,
                    chrome.checker_dark,
                    disabled,
                );
            }
        }
    }

    // Bottom inner row: HSV readout (`H:217 S:76% V:96%`).
    let readout_y = rect.y.saturating_add(5);
    let mut hsv_buf = [0u8; 20];
    let readout = format_hsv_readout(selected, &mut hsv_buf);
    let readout_rect = CellRect::new(rect.x + 1, readout_y, inner_w, 1);
    painter.draw_text_centered(
        readout_rect,
        readout,
        chrome.text,
        if disabled {
            CellAttrs::DIM
        } else {
            CellAttrs::NONE
        },
    );
}
