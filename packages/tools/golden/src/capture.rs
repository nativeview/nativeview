//! Native host screenshot bitmap adapters (strided `RGBA8`, straight `BGRA8`, premultiplied
//! `BGRA8`/`RGBA8`) and Web CDP base64-PNG adapters over the existing PNG codec.
//!
//! For zero-copy straight-alpha `RGBA8` comparisons without allocation, continue passing
//! [`RgbaView::new`] directly to [`crate::diff_rgba`].

use std::path::Path;

use crate::config::{GoldenDiffConfig, GoldenDiffError, GoldenDiffReport};
use crate::diff::diff_rgba;
use crate::image::{RgbaImage, RgbaView};
use crate::png_codec::decode_png;
use crate::reference::assert_golden_file;

fn validate_4bpp_capture<'a>(
    width: u32,
    height: u32,
    stride: usize,
    data: &'a [u8],
) -> Result<(RgbaView<'a>, usize), GoldenDiffError> {
    let view = RgbaView::new(width, height, stride, data)?;
    let out_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(GoldenDiffError::InvalidView {
            width,
            height,
            stride,
            len: data.len(),
        })?;
    Ok((view, out_len))
}

#[inline]
fn unpremultiply_channel(channel: u8, alpha: u8) -> u8 {
    let clamped = channel.min(alpha);
    let a = u32::from(alpha);
    ((u32::from(clamped) * 255 + (a >> 1)) / a) as u8
}

#[inline]
fn unpremultiply_pixel(r: u8, g: u8, b: u8, a: u8) -> [u8; 4] {
    match a {
        0 => [0, 0, 0, 0],
        255 => [r, g, b, 255],
        _ => [
            unpremultiply_channel(r, a),
            unpremultiply_channel(g, a),
            unpremultiply_channel(b, a),
            a,
        ],
    }
}

/// Copies a strided straight-alpha `RGBA8` host readback into a tight [`RgbaImage`], ignoring any
/// row padding bytes (`stride >= width * 4`).
///
/// Prefer [`RgbaView::new`] when you only need a borrowed view for [`crate::diff_rgba`].
pub fn from_rgba8_strided(
    width: u32,
    height: u32,
    stride: usize,
    data: &[u8],
) -> Result<RgbaImage, GoldenDiffError> {
    let (view, out_len) = validate_4bpp_capture(width, height, stride, data)?;
    let mut out = Vec::with_capacity(out_len);
    for y in 0..height {
        out.extend_from_slice(view.row(y));
    }
    RgbaImage::from_rgba(width, height, out)
}

/// Converts a strided straight-alpha `BGRA8` host readback (e.g. DXGI, Metal, Qt `Format_ARGB32`
/// little-endian, Skia `BGRA_8888` unpremul) into a tight straight-alpha [`RgbaImage`].
pub fn from_bgra8_strided(
    width: u32,
    height: u32,
    stride: usize,
    data: &[u8],
) -> Result<RgbaImage, GoldenDiffError> {
    let (view, out_len) = validate_4bpp_capture(width, height, stride, data)?;
    let mut out = Vec::with_capacity(out_len);
    for y in 0..height {
        for &[b, g, r, a] in view.row(y).as_chunks::<4>().0 {
            out.extend_from_slice(&[r, g, b, a]);
        }
    }
    RgbaImage::from_rgba(width, height, out)
}

/// Converts a strided premultiplied `BGRA8` host readback (macOS CoreGraphics/Metal
/// `kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little`, Windows Direct2D/DXGI, GTK4
/// Cairo `CAIRO_FORMAT_ARGB32`, Qt6 `Format_ARGB32_Premultiplied`, Skia premul `BGRA_8888`) into a
/// tight straight-alpha [`RgbaImage`].
///
/// Handles `a == 0` -> `[0, 0, 0, 0]`, `a == 255` losslessly, and clamps any out-of-gamut
/// `channel > a` before unpremultiplication.
pub fn from_premultiplied_bgra8_strided(
    width: u32,
    height: u32,
    stride: usize,
    data: &[u8],
) -> Result<RgbaImage, GoldenDiffError> {
    let (view, out_len) = validate_4bpp_capture(width, height, stride, data)?;
    let mut out = Vec::with_capacity(out_len);
    for y in 0..height {
        for &[b, g, r, a] in view.row(y).as_chunks::<4>().0 {
            out.extend_from_slice(&unpremultiply_pixel(r, g, b, a));
        }
    }
    RgbaImage::from_rgba(width, height, out)
}

/// Converts a strided premultiplied `RGBA8` host readback (e.g. CoreGraphics
/// `kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big`, Skia premul `RGBA_8888`) into a
/// tight straight-alpha [`RgbaImage`].
pub fn from_premultiplied_rgba8_strided(
    width: u32,
    height: u32,
    stride: usize,
    data: &[u8],
) -> Result<RgbaImage, GoldenDiffError> {
    let (view, out_len) = validate_4bpp_capture(width, height, stride, data)?;
    let mut out = Vec::with_capacity(out_len);
    for y in 0..height {
        for &[r, g, b, a] in view.row(y).as_chunks::<4>().0 {
            out.extend_from_slice(&unpremultiply_pixel(r, g, b, a));
        }
    }
    RgbaImage::from_rgba(width, height, out)
}

#[inline]
fn decode_b64_sextet(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Strict RFC 4648 standard base64 decoder (zero external crates; rejects non-alphabet bytes,
/// misaligned lengths, interior `=`, and non-zero trailing pad bits).
fn decode_base64_strict(input: &str) -> Result<Vec<u8>, GoldenDiffError> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Err(GoldenDiffError::Base64Decode("empty base64 payload".into()));
    }
    if !bytes.len().is_multiple_of(4) {
        return Err(GoldenDiffError::Base64Decode(format!(
            "base64 length {} is not a multiple of 4",
            bytes.len()
        )));
    }
    let groups = bytes.len() / 4;
    let mut out = Vec::with_capacity(groups * 3);
    for (idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let is_last = idx + 1 == groups;
        let [c0, c1, c2, c3] = *chunk;
        let Some(v0) = decode_b64_sextet(c0) else {
            return Err(GoldenDiffError::Base64Decode(format!(
                "invalid base64 byte 0x{c0:02x} at offset {}",
                idx * 4
            )));
        };
        let Some(v1) = decode_b64_sextet(c1) else {
            return Err(GoldenDiffError::Base64Decode(format!(
                "invalid base64 byte 0x{c1:02x} at offset {}",
                idx * 4 + 1
            )));
        };
        match (c2, c3) {
            (b'=', b'=') => {
                if !is_last {
                    return Err(GoldenDiffError::Base64Decode(
                        "unexpected '=' padding before final base64 quantum".into(),
                    ));
                }
                if (v1 & 0x0f) != 0 {
                    return Err(GoldenDiffError::Base64Decode(
                        "non-zero trailing bits before '==' padding".into(),
                    ));
                }
                out.push((v0 << 2) | (v1 >> 4));
            }
            (_, b'=') => {
                if !is_last {
                    return Err(GoldenDiffError::Base64Decode(
                        "unexpected '=' padding before final base64 quantum".into(),
                    ));
                }
                let Some(v2) = decode_b64_sextet(c2) else {
                    return Err(GoldenDiffError::Base64Decode(format!(
                        "invalid base64 byte 0x{c2:02x} at offset {}",
                        idx * 4 + 2
                    )));
                };
                if (v2 & 0x03) != 0 {
                    return Err(GoldenDiffError::Base64Decode(
                        "non-zero trailing bits before '=' padding".into(),
                    ));
                }
                out.push((v0 << 2) | (v1 >> 4));
                out.push((v1 << 4) | (v2 >> 2));
            }
            _ => {
                let Some(v2) = decode_b64_sextet(c2) else {
                    return Err(GoldenDiffError::Base64Decode(format!(
                        "invalid base64 byte 0x{c2:02x} at offset {}",
                        idx * 4 + 2
                    )));
                };
                let Some(v3) = decode_b64_sextet(c3) else {
                    return Err(GoldenDiffError::Base64Decode(format!(
                        "invalid base64 byte 0x{c3:02x} at offset {}",
                        idx * 4 + 3
                    )));
                };
                out.push((v0 << 2) | (v1 >> 4));
                out.push((v1 << 4) | (v2 >> 2));
                out.push((v2 << 6) | v3);
            }
        }
    }
    Ok(out)
}

/// Decodes a Chrome DevTools Protocol (`Page.captureScreenshot`) base64 PNG string into a tight
/// straight-alpha [`RgbaImage`].
pub fn from_cdp_base64_png(base64_png: &str) -> Result<RgbaImage, GoldenDiffError> {
    let png_bytes = decode_base64_strict(base64_png)?;
    decode_png(&png_bytes)
}

/// Decodes two PNG byte buffers and compares them with [`diff_rgba`].
pub fn compare_png_bytes(
    expected_png: &[u8],
    actual_png: &[u8],
    config: &GoldenDiffConfig,
) -> Result<GoldenDiffReport, GoldenDiffError> {
    let expected = decode_png(expected_png)?;
    let actual = decode_png(actual_png)?;
    diff_rgba(expected.view(), actual.view(), config, None)
}

/// Decodes a CDP base64 PNG screenshot and asserts it against the checked-in golden reference at
/// `reference` (see [`crate::assert_cdp_golden!`]).
#[track_caller]
#[expect(
    clippy::panic,
    reason = "golden assertion helper: failing the test is its contract"
)]
pub fn assert_cdp_golden_file(
    reference: &Path,
    actual_base64_png: &str,
    config: &GoldenDiffConfig,
    target_tmpdir: Option<&str>,
) {
    let actual = match from_cdp_base64_png(actual_base64_png) {
        Ok(img) => img,
        Err(err) => panic!("CDP golden screenshot decode failed for {}: {err}", reference.display()),
    };
    assert_golden_file(reference, actual.view(), config, target_tmpdir);
}
