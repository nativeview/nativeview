//! Signed-distance-field (SDF), smooth-union merging, and optical lens-displacement math shared
//! across Liquid Glass hosts (SkSL, AGSL, Flutter GLSL, Web SVG `feDisplacementMap`, and Direct2D
//! `CLSID_D2D1DisplacementMap`).

use crate::optics::{GLASS_LENS_BEVEL_HEIGHT, GLASS_LENS_CURVATURE};

/// Signed distance from point `(px, py)` (relative to box center) to an axis-aligned rounded
/// rectangle with half-extents `(half_w, half_h)` and corner radius `radius`.
///
/// Negative inside the shape, zero on the boundary, positive outside.
#[inline]
pub fn sd_rounded_box(px: f32, py: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let r = radius.max(0.0).min(half_w.min(half_h));
    let qx = px.abs() - (half_w - r);
    let qy = py.abs() - (half_h - r);
    let out_x = qx.max(0.0);
    let out_y = qy.max(0.0);
    let outside = (out_x * out_x + out_y * out_y).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

/// Signed distance to a rounded box with superellipse (squircle) corners of exponent `n`
/// (`n = 2.0` matches a circular corner; `n ≈ 4.0` matches Apple's G2 continuous squircle).
#[inline]
pub fn sd_superellipse_box(
    px: f32,
    py: f32,
    half_w: f32,
    half_h: f32,
    radius: f32,
    exponent: f32,
) -> f32 {
    let r = radius.max(0.0).min(half_w.min(half_h));
    let qx = px.abs() - (half_w - r);
    let qy = py.abs() - (half_h - r);
    let out_x = qx.max(0.0);
    let out_y = qy.max(0.0);
    let n = exponent.clamp(2.0, 8.0);
    let outside = if out_x == 0.0 && out_y == 0.0 {
        0.0
    } else {
        (out_x.powf(n) + out_y.powf(n)).powf(1.0 / n)
    };
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

/// Polynomial smooth minimum (`smin`) of two signed distances `a` and `b` with smoothing radius
/// `k` (logical px). When `k <= 0.0`, reduces to exact `a.min(b)`.
///
/// Used across SkSL, AGSL, Flutter GLSL, and Rust tests to smoothly merge nearby glass shapes
/// inside a `GlassContainer` / merge group into one continuous liquid silhouette.
#[inline]
pub fn smin_poly(a: f32, b: f32, k: f32) -> f32 {
    if !(k.is_finite() && k > 1e-4) {
        return a.min(b);
    }
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    let mixed = b + (a - b) * h;
    mixed - k * h * (1.0 - h)
}

/// Polynomial smooth minimum returning `(merged_distance, blend_factor_h)` where `h` is in
/// `[0.0, 1.0]` (`1.0` = fully shape `a`, `0.0` = fully shape `b`), enabling smooth color/tint
/// blending across liquid-merged boundaries.
#[inline]
pub fn smin_poly_factor(a: f32, b: f32, k: f32) -> (f32, f32) {
    if !(k.is_finite() && k > 1e-4) {
        return if a <= b { (a, 1.0) } else { (b, 0.0) };
    }
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    let mixed = b + (a - b) * h;
    (mixed - k * h * (1.0 - h), h)
}

/// Normalized lens refraction displacement `(dx, dy)` in `[-1.0, 1.0]` at local pixel coordinate
/// `(x, y)` inside a glass surface of size `(width, height)`, corner radius `radius`, corner
/// continuity `continuous`, and `refraction` strength (`0.0..=1.0`).
///
/// The flat center of the glass has zero displacement; within [`GLASS_LENS_BEVEL_HEIGHT`] of the
/// SDF boundary the surface curves smoothly (with [`GLASS_LENS_CURVATURE`]), bending refracted
/// rays inward along the outward SDF normal to produce Liquid Glass edge lensing.
#[inline]
pub fn lens_displacement_at(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
    continuous: bool,
    refraction: f32,
) -> (f32, f32) {
    if !(width > 0.0 && height > 0.0 && refraction > 0.0) {
        return (0.0, 0.0);
    }
    let hw = width * 0.5;
    let hh = height * 0.5;
    let px = x - hw;
    let py = y - hh;
    let exp = if continuous { 3.6 } else { 2.0 };
    let d = if continuous {
        sd_superellipse_box(px, py, hw, hh, radius, exp)
    } else {
        sd_rounded_box(px, py, hw, hh, radius)
    };
    if d >= 0.0 {
        return (0.0, 0.0);
    }
    let bevel = GLASS_LENS_BEVEL_HEIGHT.min(hw.min(hh) * 0.48).max(1.0);
    let edge_t = (1.0 - (-d / bevel)).clamp(0.0, 1.0);
    if edge_t <= 0.0 {
        return (0.0, 0.0);
    }
    // Finite-difference analytical gradient of the SDF (unit outward normal).
    let eps = 0.75;
    let (dx_s, dy_s) = if continuous {
        (
            sd_superellipse_box(px + eps, py, hw, hh, radius, exp)
                - sd_superellipse_box(px - eps, py, hw, hh, radius, exp),
            sd_superellipse_box(px, py + eps, hw, hh, radius, exp)
                - sd_superellipse_box(px, py - eps, hw, hh, radius, exp),
        )
    } else {
        (
            sd_rounded_box(px + eps, py, hw, hh, radius)
                - sd_rounded_box(px - eps, py, hw, hh, radius),
            sd_rounded_box(px, py + eps, hw, hh, radius)
                - sd_rounded_box(px, py - eps, hw, hh, radius),
        )
    };
    let len = (dx_s * dx_s + dy_s * dy_s).sqrt();
    if len <= 1e-5 {
        return (0.0, 0.0);
    }
    let nx = dx_s / len;
    let ny = dy_s / len;
    // Convex dome profile: smooth cubic curve controlled by `GLASS_LENS_CURVATURE`.
    let dome = edge_t * edge_t * (3.0 - 2.0 * edge_t);
    let mag = (dome * (0.45 + 0.55 * GLASS_LENS_CURVATURE) * refraction).clamp(0.0, 1.0);
    (-nx * mag, -ny * mag)
}

/// Fills an `RGBA8` displacement map buffer (`width * height * 4` bytes) encoding lens
/// displacement `(dx, dy)` in `R` and `G` (`128` = zero displacement, `0..255` spans `-1..+1`).
///
/// Consumed directly by Web's SVG `feDisplacementMap` PNG encoder and Direct2D's
/// `CLSID_D2D1DisplacementMap` bitmap upload.
pub fn fill_lens_displacement_rgba(
    map_w: u32,
    map_h: u32,
    box_w: f32,
    box_h: f32,
    radius: f32,
    continuous: bool,
    refraction: f32,
    out: &mut [u8],
) {
    let needed = (map_w as usize).saturating_mul(map_h as usize).saturating_mul(4);
    if out.len() < needed || map_w == 0 || map_h == 0 {
        return;
    }
    let sx = box_w / map_w as f32;
    let sy = box_h / map_h as f32;
    for y in 0..map_h {
        let fy = (y as f32 + 0.5) * sy;
        for x in 0..map_w {
            let fx = (x as f32 + 0.5) * sx;
            let (dx, dy) = lens_displacement_at(fx, fy, box_w, box_h, radius, continuous, refraction);
            let idx = ((y * map_w + x) * 4) as usize;
            out[idx] = (128.0 + dx * 127.0).round().clamp(0.0, 255.0) as u8;
            out[idx + 1] = (128.0 + dy * 127.0).round().clamp(0.0, 255.0) as u8;
            out[idx + 2] = 128;
            out[idx + 3] = 255;
        }
    }
}

/// Minimal dependency-free RGBA8 PNG encoder using uncompressed zlib stored blocks (`IHDR`,
/// `IDAT`, `IEND`), used to embed optical lens displacement maps inside inline SVG
/// `<feImage href="data:image/png;base64,...">` filters on Chromium.
#[must_use]
pub fn encode_lens_displacement_png(
    map_w: u32,
    map_h: u32,
    box_w: f32,
    box_h: f32,
    radius: f32,
    continuous: bool,
    refraction: f32,
) -> Vec<u8> {
    let w = map_w.clamp(1, 256);
    let h = map_h.clamp(1, 256);
    let mut rgba = vec![128u8; (w as usize) * (h as usize) * 4];
    fill_lens_displacement_rgba(w, h, box_w, box_h, radius, continuous, refraction, &mut rgba);
    encode_rgba_png(w, h, &rgba)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn push_png_chunk(out: &mut Vec<u8>, tag: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(&tag);
    out.extend_from_slice(data);
    let crc = crc32(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row_bytes = (width as usize) * 4;
    let raw_len = (height as usize) * (row_bytes + 1);
    let mut raw = Vec::with_capacity(raw_len);
    for y in 0..(height as usize) {
        raw.push(0u8); // PNG filter type 0 (None)
        let start = y * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    // Wrap raw scanlines in valid zlib stored blocks (max 65535 bytes per block).
    let mut zlib = Vec::with_capacity(raw.len() + 32);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0usize;
    while offset < raw.len() {
        let remaining = raw.len() - offset;
        let block = remaining.min(65535);
        let is_final = u8::from(offset + block == raw.len());
        zlib.push(is_final);
        let len_u16 = block as u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&(!len_u16).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + block]);
        offset += block;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    push_png_chunk(&mut png, *b"IHDR", &ihdr);
    push_png_chunk(&mut png, *b"IDAT", &zlib);
    push_png_chunk(&mut png, *b"IEND", &[]);
    png
}
