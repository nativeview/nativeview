//! Branch-free per-filter-type PNG scanline unfiltering (both out-of-place and in-place),
//! RGBA8888 row expansion, and streaming premultiplied box-filter / point-sample downscaling.

use super::PngHeader;
use super::super::ImageDecodeError;

/// Unfilters one PNG scanline from `src` into `dst` using per-filter-type loops with zero
/// per-byte `i >= bpp` branching in the inner body.
#[cfg(test)]
pub(crate) fn unfilter_scanline(
    filter: u8,
    src: &[u8],
    prev: &[u8],
    dst: &mut [u8],
    bpp: usize,
) -> Result<(), ImageDecodeError> {
    debug_assert_eq!(prev.len(), src.len());
    debug_assert_eq!(dst.len(), src.len());
    dst.copy_from_slice(src);
    unfilter_scanline_in_place(filter, dst, prev, bpp)
}

/// Unfilters one PNG scanline directly inside `cur` (requiring only 2 scanline buffers total).
pub(crate) fn unfilter_scanline_in_place(
    filter: u8,
    cur: &mut [u8],
    prev: &[u8],
    bpp: usize,
) -> Result<(), ImageDecodeError> {
    let len = cur.len();
    debug_assert_eq!(prev.len(), len);
    let head = bpp.min(len);
    match filter {
        0 => {}
        1 => {
            for i in head..len {
                cur[i] = cur[i].wrapping_add(cur[i - bpp]);
            }
        }
        2 => {
            for (d, &p) in cur.iter_mut().zip(prev.iter()) {
                *d = d.wrapping_add(p);
            }
        }
        3 => {
            for (d, &p) in cur[..head].iter_mut().zip(&prev[..head]) {
                *d = d.wrapping_add(p >> 1);
            }
            for i in head..len {
                let avg = ((cur[i - bpp] as u16 + prev[i] as u16) >> 1) as u8;
                cur[i] = cur[i].wrapping_add(avg);
            }
        }
        4 => {
            for (d, &p) in cur[..head].iter_mut().zip(&prev[..head]) {
                *d = d.wrapping_add(p);
            }
            for i in head..len {
                let a = cur[i - bpp];
                let b = prev[i];
                let c = prev[i - bpp];
                cur[i] = cur[i].wrapping_add(paeth_predictor(a, b, c));
            }
        }
        other => {
            return Err(ImageDecodeError::InvalidPng(format!(
                "unknown PNG scanline filter {other}"
            )));
        }
    }
    Ok(())
}

#[inline]
pub(crate) fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let a = a as i32;
    let b = b as i32;
    let c = c as i32;
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

#[inline]
fn read_packed_sample(row: &[u8], bit_depth: u8, index: usize) -> Result<u8, ImageDecodeError> {
    let sample = match bit_depth {
        1 => {
            let b = *row
                .get(index >> 3)
                .ok_or_else(|| ImageDecodeError::InvalidPng("scanline read out of bounds".to_string()))?;
            (b >> (7 - (index & 7))) & 1
        }
        2 => {
            let b = *row
                .get(index >> 2)
                .ok_or_else(|| ImageDecodeError::InvalidPng("scanline read out of bounds".to_string()))?;
            (b >> (6 - ((index & 3) * 2))) & 3
        }
        4 => {
            let b = *row
                .get(index >> 1)
                .ok_or_else(|| ImageDecodeError::InvalidPng("scanline read out of bounds".to_string()))?;
            (b >> (4 - ((index & 1) * 4))) & 15
        }
        8 => *row
            .get(index)
            .ok_or_else(|| ImageDecodeError::InvalidPng("scanline read out of bounds".to_string()))?,
        _ => 0,
    };
    Ok(sample)
}

#[inline]
fn read_row_slice(row: &[u8], px: usize, stride: usize) -> Result<&[u8], ImageDecodeError> {
    let start = px
        .checked_mul(stride)
        .ok_or_else(|| ImageDecodeError::InvalidPng("scanline pixel offset overflow".to_string()))?;
    let end = start
        .checked_add(stride)
        .ok_or_else(|| ImageDecodeError::InvalidPng("scanline pixel offset overflow".to_string()))?;
    row.get(start..end)
        .ok_or_else(|| ImageDecodeError::InvalidPng("scanline read out of bounds".to_string()))
}

#[inline]
fn scale_subbyte_gray(v: u8, bit_depth: u8) -> u8 {
    match bit_depth {
        1 => v * 255,
        2 => v * 85,
        4 => v * 17,
        _ => v,
    }
}

#[inline]
fn parse_trns_keys(trns: Option<&[u8]>) -> (Option<u16>, Option<(u16, u16, u16)>) {
    let gray = trns
        .filter(|t| t.len() >= 2)
        .map(|t| u16::from_be_bytes([t[0], t[1]]));
    let rgb = trns.filter(|t| t.len() >= 6).map(|t| {
        (
            u16::from_be_bytes([t[0], t[1]]),
            u16::from_be_bytes([t[2], t[3]]),
            u16::from_be_bytes([t[4], t[5]]),
        )
    });
    (gray, rgb)
}

#[inline]
fn decode_pixel_at(
    hdr: PngHeader,
    row: &[u8],
    px: usize,
    palette: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
    trns_gray16: Option<u16>,
    trns_rgb16: Option<(u16, u16, u16)>,
) -> Result<(u8, u8, u8, u8), ImageDecodeError> {
    match (hdr.color_type, hdr.bit_depth) {
        (0, d @ (1 | 2 | 4 | 8)) => {
            let raw = read_packed_sample(row, d, px)?;
            let g8 = scale_subbyte_gray(raw, d);
            let alpha = if trns_gray16 == Some(raw as u16) { 0 } else { 255 };
            Ok((g8, g8, g8, alpha))
        }
        (0, 16) => {
            let s = read_row_slice(row, px, 2)?;
            let raw = u16::from_be_bytes([s[0], s[1]]);
            let g8 = (raw >> 8) as u8;
            let alpha = if trns_gray16 == Some(raw) { 0 } else { 255 };
            Ok((g8, g8, g8, alpha))
        }
        (2, 8) => {
            let s = read_row_slice(row, px, 3)?;
            let (r, g, b) = (s[0], s[1], s[2]);
            let alpha = if trns_rgb16 == Some((r as u16, g as u16, b as u16)) {
                0
            } else {
                255
            };
            Ok((r, g, b, alpha))
        }
        (2, 16) => {
            let s = read_row_slice(row, px, 6)?;
            let r16 = u16::from_be_bytes([s[0], s[1]]);
            let g16 = u16::from_be_bytes([s[2], s[3]]);
            let b16 = u16::from_be_bytes([s[4], s[5]]);
            let alpha = if trns_rgb16 == Some((r16, g16, b16)) { 0 } else { 255 };
            Ok(((r16 >> 8) as u8, (g16 >> 8) as u8, (b16 >> 8) as u8, alpha))
        }
        (3, d @ (1 | 2 | 4 | 8)) => {
            let idx = read_packed_sample(row, d, px)? as usize;
            let pal = palette.ok_or_else(|| {
                ImageDecodeError::InvalidPng("missing PLTE for indexed PNG".to_string())
            })?;
            let rgb = *pal.get(idx).ok_or_else(|| {
                ImageDecodeError::InvalidPng(format!("palette index {idx} out of bounds"))
            })?;
            let alpha = trns.and_then(|t| t.get(idx).copied()).unwrap_or(255);
            Ok((rgb[0], rgb[1], rgb[2], alpha))
        }
        (4, 8) => {
            let s = read_row_slice(row, px, 2)?;
            Ok((s[0], s[0], s[0], s[1]))
        }
        (4, 16) => {
            let s = read_row_slice(row, px, 4)?;
            Ok((s[0], s[0], s[0], s[2]))
        }
        (6, 8) => {
            let s = read_row_slice(row, px, 4)?;
            Ok((s[0], s[1], s[2], s[3]))
        }
        (6, 16) => {
            let s = read_row_slice(row, px, 8)?;
            Ok((s[0], s[2], s[4], s[6]))
        }
        _ => Err(ImageDecodeError::InvalidPng(
            "unsupported color_type/bit_depth combination".to_string(),
        )),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_row_to_rgba(
    hdr: PngHeader,
    row: &[u8],
    pass_w: u32,
    palette: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
    x_start: u32,
    x_step: u32,
    row_dst_base: usize,
    out_rgba: &mut [u8],
) -> Result<(), ImageDecodeError> {
    if x_start == 0 && x_step == 1 && pass_w == hdr.width && trns.is_none() {
        let out_start = row_dst_base.checked_mul(4).ok_or_else(|| {
            ImageDecodeError::InvalidPng("RGBA buffer index overflow".to_string())
        })?;
        let out_bytes = (pass_w as usize)
            .checked_mul(4)
            .ok_or_else(|| ImageDecodeError::InvalidPng("RGBA buffer index overflow".to_string()))?;
        let out_end = out_start
            .checked_add(out_bytes)
            .ok_or_else(|| ImageDecodeError::InvalidPng("RGBA buffer index overflow".to_string()))?;
        if let Some(dst_row) = out_rgba.get_mut(out_start..out_end) {
            if hdr.color_type == 6 && hdr.bit_depth == 8 && row.len() >= out_bytes {
                dst_row.copy_from_slice(&row[..out_bytes]);
                return Ok(());
            }
            if hdr.color_type == 2 && hdr.bit_depth == 8 && row.len() >= (pass_w as usize) * 3 {
                for (dst_px, src_px) in dst_row
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(row.as_chunks::<3>().0.iter())
                {
                    dst_px[0] = src_px[0];
                    dst_px[1] = src_px[1];
                    dst_px[2] = src_px[2];
                    dst_px[3] = 255;
                }
                return Ok(());
            }
        }
    }

    let (trns_gray16, trns_rgb16) = parse_trns_keys(trns);
    for px in 0..pass_w as usize {
        let (r, g, b, a) =
            decode_pixel_at(hdr, row, px, palette, trns, trns_gray16, trns_rgb16)?;
        let px_u32 = u32::try_from(px)
            .map_err(|_| ImageDecodeError::InvalidPng("Adam7 X coordinate overflow".to_string()))?;
        let dst_x = px_u32
            .checked_mul(x_step)
            .and_then(|dx| x_start.checked_add(dx))
            .ok_or_else(|| ImageDecodeError::InvalidPng("Adam7 X coordinate overflow".to_string()))?;
        if dst_x >= hdr.width {
            return Err(ImageDecodeError::InvalidPng(
                "Adam7 X coordinate out of bounds".to_string(),
            ));
        }
        let out_idx = row_dst_base
            .checked_add(dst_x as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| ImageDecodeError::InvalidPng("RGBA buffer index overflow".to_string()))?;
        let out_end = out_idx
            .checked_add(4)
            .ok_or_else(|| ImageDecodeError::InvalidPng("RGBA buffer index overflow".to_string()))?;
        let dst_px = out_rgba.get_mut(out_idx..out_end).ok_or_else(|| {
            ImageDecodeError::InvalidPng("RGBA pixel write out of bounds".to_string())
        })?;
        dst_px[0] = r;
        dst_px[1] = g;
        dst_px[2] = b;
        dst_px[3] = a;
    }
    Ok(())
}

/// Box-filter accumulator word (`u32` or `u64`), chosen per decode by [`box_filter_fits_u32`] so
/// the common case keeps a 20 B/cell working set while no valid input can overflow a channel sum.
pub(crate) trait BoxSum: Copy + Default + From<u32> + std::ops::AddAssign + Into<u64> {}
impl<T: Copy + Default + From<u32> + std::ops::AddAssign + Into<u64>> BoxSum for T {}

/// Returns `true` when every box-filter cell sum (`<= ceil(nat/dst)` source pixels per axis,
/// each channel `<= 255`) fits in a `u32` accumulator; otherwise callers must use `u64`.
#[inline]
pub(crate) fn box_filter_fits_u32(nat_w: u32, nat_h: u32, dst_w: u32, dst_h: u32) -> bool {
    let cell_px = u64::from(nat_w.div_ceil(dst_w.max(1))) * u64::from(nat_h.div_ceil(dst_h.max(1)));
    cell_px.saturating_mul(255) <= u64::from(u32::MAX)
}

#[inline]
fn accum_pixel<T: BoxSum>(cell: &mut [T; 5], r: u8, g: u8, b: u8, a: u8) {
    if a == 255 {
        cell[0] += T::from(u32::from(r));
        cell[1] += T::from(u32::from(g));
        cell[2] += T::from(u32::from(b));
        cell[3] += T::from(255);
    } else if a > 0 {
        let au = u32::from(a);
        cell[0] += T::from((u32::from(r) * au + 127) / 255);
        cell[1] += T::from((u32::from(g) * au + 127) / 255);
        cell[2] += T::from((u32::from(b) * au + 127) / 255);
        cell[3] += T::from(au);
    }
    cell[4] += T::from(1);
}

/// Inverse of nearest-center point sampling `src(d) = floor((2d + 1) * nat / (2 * dst))`: returns
/// the unique destination index sampling source coordinate `src`, or `None` when `src` is skipped.
/// Every destination index `0..dst` is produced by exactly one `src` for any `dst <= nat`.
#[inline]
pub(crate) fn point_sample_dst_index(src: u32, nat: u32, dst: u32) -> Option<usize> {
    let (s, n, d) = (u64::from(src), u64::from(nat), u64::from(dst));
    if n == 0 || d == 0 {
        return None;
    }
    // Smallest `dd` with `src(dd) >= s` ⇔ `(2dd + 1) * n >= 2 * d * s`.
    let dd = (2 * d * s).saturating_sub(n).div_ceil(2 * n);
    (dd < d && ((2 * dd + 1) * n) / (2 * d) == s).then_some(dd as usize)
}

/// Accumulates one non-interlaced unfiltered PNG scanline into a 1-output-row box-filter
/// accumulator `acc` (`len == dst_w`) using division-free integer DDA stepping.
pub(crate) fn accumulate_row_box_filter<T: BoxSum>(
    hdr: PngHeader,
    row: &[u8],
    palette: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
    dst_w: u32,
    acc: &mut [[T; 5]],
) -> Result<(), ImageDecodeError> {
    let nat_w = hdr.width as usize;
    let dw = dst_w as usize;
    debug_assert_eq!(acc.len(), dw);
    debug_assert!(dw <= nat_w && dw > 0);

    // Fast span-partitioned specialization for 8-bit RGB (color_type=2) and RGBA (color_type=6)
    // without tRNS: loops over output pixels `dx` and accumulates contiguous source spans `x0..x1`
    // in CPU registers (zero inner-loop branches or `acc[dx]` bounds checks, enabling SIMD).
    if trns.is_none() && hdr.bit_depth == 8 && hdr.color_type == 2 && row.len() >= nat_w * 3 {
        let pixels = &row.as_chunks::<3>().0[..nat_w];
        let mut x0 = 0usize;
        for (dx, cell) in acc.iter_mut().enumerate() {
            let x1 = ((dx + 1) * nat_w).div_ceil(dw);
            let span = &pixels[x0..x1];
            let mut sr = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            for p in span {
                sr += u32::from(p[0]);
                sg += u32::from(p[1]);
                sb += u32::from(p[2]);
            }
            let count = span.len() as u32;
            cell[0] += T::from(sr);
            cell[1] += T::from(sg);
            cell[2] += T::from(sb);
            cell[3] += T::from(count * 255);
            cell[4] += T::from(count);
            x0 = x1;
        }
        return Ok(());
    }
    if trns.is_none() && hdr.bit_depth == 8 && hdr.color_type == 6 && row.len() >= nat_w * 4 {
        let pixels = &row.as_chunks::<4>().0[..nat_w];
        let mut x0 = 0usize;
        for (dx, cell) in acc.iter_mut().enumerate() {
            let x1 = ((dx + 1) * nat_w).div_ceil(dw);
            let span = &pixels[x0..x1];
            let mut sr = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            let mut sa = 0u32;
            for p in span {
                let a = p[3];
                if a == 255 {
                    sr += u32::from(p[0]);
                    sg += u32::from(p[1]);
                    sb += u32::from(p[2]);
                    sa += 255;
                } else if a > 0 {
                    let au = u32::from(a);
                    sr += (u32::from(p[0]) * au + 127) / 255;
                    sg += (u32::from(p[1]) * au + 127) / 255;
                    sb += (u32::from(p[2]) * au + 127) / 255;
                    sa += au;
                }
            }
            cell[0] += T::from(sr);
            cell[1] += T::from(sg);
            cell[2] += T::from(sb);
            cell[3] += T::from(sa);
            cell[4] += T::from(span.len() as u32);
            x0 = x1;
        }
        return Ok(());
    }

    let (trns_gray16, trns_rgb16) = parse_trns_keys(trns);
    let mut dx = 0usize;
    let mut rem = 0usize;
    for px in 0..nat_w {
        let (r, g, b, a) =
            decode_pixel_at(hdr, row, px, palette, trns, trns_gray16, trns_rgb16)?;
        accum_pixel(&mut acc[dx], r, g, b, a);
        rem += dw;
        if rem >= nat_w {
            rem -= nat_w;
            dx += 1;
        }
    }
    Ok(())
}

/// Flushes one accumulated box-filter row into straight-alpha RGBA8888 `out_row` and zeroes `acc`.
#[inline]
pub(crate) fn flush_box_filter_row<T: BoxSum>(acc: &mut [[T; 5]], out_row: &mut [u8]) {
    for (cell, dst_px) in acc.iter_mut().zip(out_row.as_chunks_mut::<4>().0.iter_mut()) {
        let [sum_r, sum_g, sum_b, sum_a, count] = cell.map(Into::<u64>::into);
        let out_a = (sum_a + count / 2).checked_div(count).map_or(0, |a| a.min(255) as u8);
        *dst_px = if out_a == 0 {
            [0, 0, 0, 0]
        } else {
            // `sum_* <= 255 * pixels` and `pixels <= 2^28`, so `* 255` stays far below `u64::MAX`.
            let half = sum_a / 2;
            let r = ((sum_r * 255 + half) / sum_a).min(255) as u8;
            let g = ((sum_g * 255 + half) / sum_a).min(255) as u8;
            let b = ((sum_b * 255 + half) / sum_a).min(255) as u8;
            [r, g, b, out_a]
        };
        *cell = [T::default(); 5];
    }
}

/// Accumulates one Adam7 scanline into a bounded 2D box-filter accumulator (`dst_w * dst_h <= 65536`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn accumulate_adam7_row_box_filter<T: BoxSum>(
    hdr: PngHeader,
    row: &[u8],
    pass_w: u32,
    palette: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
    x_start: u32,
    x_step: u32,
    dst_w: u32,
    dst_y: usize,
    acc: &mut [[T; 5]],
) -> Result<(), ImageDecodeError> {
    let (trns_gray16, trns_rgb16) = parse_trns_keys(trns);
    let row_base = dst_y * (dst_w as usize);
    let nat_w = u64::from(hdr.width);
    let dw = u64::from(dst_w);
    for px in 0..pass_w as usize {
        let src_x = (px as u32)
            .checked_mul(x_step)
            .and_then(|dx| x_start.checked_add(dx))
            .ok_or_else(|| ImageDecodeError::InvalidPng("Adam7 X coordinate overflow".to_string()))?;
        if src_x >= hdr.width {
            return Err(ImageDecodeError::InvalidPng(
                "Adam7 X coordinate out of bounds".to_string(),
            ));
        }
        let (r, g, b, a) =
            decode_pixel_at(hdr, row, px, palette, trns, trns_gray16, trns_rgb16)?;
        let dx = ((u64::from(src_x) * dw) / nat_w) as usize;
        if let Some(cell) = acc.get_mut(row_base + dx) {
            accum_pixel(cell, r, g, b, a);
        }
    }
    Ok(())
}

/// Exact nearest-center point-sampling of an Adam7 scanline directly into `out_rgba` for large
/// downscaled targets (`dst_w * dst_h > 256 * 256`) with zero extra accumulator memory.
#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_adam7_row_point_sample(
    hdr: PngHeader,
    row: &[u8],
    pass_w: u32,
    palette: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
    x_start: u32,
    x_step: u32,
    src_y: u32,
    dst_w: u32,
    dst_h: u32,
    out_rgba: &mut [u8],
) -> Result<(), ImageDecodeError> {
    let Some(dy) = point_sample_dst_index(src_y, hdr.height, dst_h) else {
        return Ok(());
    };
    let (trns_gray16, trns_rgb16) = parse_trns_keys(trns);
    let row_base = dy * (dst_w as usize);
    for px in 0..pass_w as usize {
        let src_x = (px as u32)
            .checked_mul(x_step)
            .and_then(|dx| x_start.checked_add(dx))
            .ok_or_else(|| ImageDecodeError::InvalidPng("Adam7 X coordinate overflow".to_string()))?;
        if src_x >= hdr.width {
            return Err(ImageDecodeError::InvalidPng(
                "Adam7 X coordinate out of bounds".to_string(),
            ));
        }
        let Some(dx) = point_sample_dst_index(src_x, hdr.width, dst_w) else {
            continue;
        };
        let (r, g, b, a) =
            decode_pixel_at(hdr, row, px, palette, trns, trns_gray16, trns_rgb16)?;
        let out_idx = (row_base + dx) * 4;
        if let Some(dst_px) = out_rgba.get_mut(out_idx..out_idx + 4) {
            dst_px[0] = r;
            dst_px[1] = g;
            dst_px[2] = b;
            dst_px[3] = a;
        }
    }
    Ok(())
}
