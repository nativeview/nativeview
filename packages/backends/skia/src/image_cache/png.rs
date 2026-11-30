//! Strictly bounds-checked RFC 2083 PNG encoder & zero-copy streaming downscaling decoder.
//!
//! Eliminates both compressed `IDAT` copies and full-frame inflated intermediate buffers:
//! - Pass 1 validates chunk bounds, CRCs, `IHDR`, `PLTE` (stack-allocated), and `tRNS` (stack-allocated)
//!   with zero heap allocations.
//! - Pass 2 feeds `flate2::bufread::ZlibDecoder` directly from a zero-copy `IdatChunkReader<'a>`
//!   and streams 1 scanline at a time through in-place unfiltering into either full-res RGBA,
//!   a 1-output-row non-interlaced box-filter accumulator (~34 KiB working set for 4000×3000 → 128×96),
//!   or a bounded (`<= 256×256`, `<= 1.25 MiB`) Adam7 box-filter / exact-center point sampler.

use std::io::Read;

use flate2::bufread::ZlibDecoder;

use nve_layout::image_place::compute_scaled_dimensions;
pub use super::png_chunks::{encode_rgb_png, encode_rgba_png, peek_png_dimensions};
pub(crate) use super::png_chunks::PngHeader;
use super::png_chunks::{parse_png_chunks, IdatChunkReader};
use super::png_rows::{
    accumulate_adam7_row_box_filter, accumulate_row_box_filter, box_filter_fits_u32,
    expand_adam7_row_point_sample, expand_row_to_rgba, flush_box_filter_row,
    unfilter_scanline_in_place, BoxSum,
};
#[cfg(test)]
use super::png_rows::unfilter_scanline;
use super::{checked_rgba_len, DecodedImage, ImageDecodeError};

/// Maximum downscaled Adam7 output pixel count eligible for 2D box-filter accumulation (`<= 1.25 MiB`).
const MAX_ADAM7_BOX_FILTER_PIXELS: u64 = 256 * 256;

const ADAM7_PASSES: [(u32, u32, u32, u32); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

#[inline]
fn read_scanline<R: Read>(
    decoder: &mut R,
    cur_row: &mut [u8],
) -> Result<u8, ImageDecodeError> {
    let mut filter = [0u8; 1];
    decoder
        .read_exact(&mut filter)
        .map_err(|e| ImageDecodeError::InvalidPng(format!("truncated PNG scanline: {e}")))?;
    decoder
        .read_exact(cur_row)
        .map_err(|e| ImageDecodeError::InvalidPng(format!("truncated PNG scanline: {e}")))?;
    Ok(filter[0])
}

#[inline]
fn verify_zlib_trailer<R: Read>(decoder: &mut R) -> Result<(), ImageDecodeError> {
    let mut probe = [0u8; 1];
    match decoder.read(&mut probe) {
        Ok(0) => Ok(()),
        Ok(1..) => Ok(()),
        Err(e) => Err(ImageDecodeError::InvalidPng(format!("zlib inflate error: {e}"))),
    }
}

/// Strictly bounds-checked RFC 2083 PNG decoder producing straight-alpha RGBA8888 pixels at full
/// natural resolution via zero-copy scanline streaming.
pub fn decode_png(bytes: &[u8]) -> Result<DecodedImage, ImageDecodeError> {
    decode_png_scaled(bytes, None)
}

/// Strictly bounds-checked RFC 2083 streaming PNG decoder downscaling directly to `max_edge`
/// (`None` or `Some(0)` decodes at full natural resolution) with bounded scanline working memory.
pub fn decode_png_scaled(
    bytes: &[u8],
    max_edge: Option<u32>,
) -> Result<DecodedImage, ImageDecodeError> {
    let meta = parse_png_chunks(bytes)?;
    let hdr = meta.hdr;
    let (dst_w, dst_h) = compute_scaled_dimensions(hdr.width, hdr.height, max_edge.unwrap_or(0));
    let out_len = checked_rgba_len(dst_w, dst_h)?;
    let mut rgba = vec![0u8; out_len];

    let reader = IdatChunkReader::new(bytes, meta.first_idat_chunk_offset, meta.idat_end_offset);
    let mut decoder = ZlibDecoder::new(reader);
    let palette = meta.palette();
    let trns = meta.trns();
    let bpp = hdr.filter_bpp();

    let fits_u32 = box_filter_fits_u32(hdr.width, hdr.height, dst_w, dst_h);
    let d = &mut decoder;
    match (dst_w == hdr.width && dst_h == hdr.height, hdr.interlace == 0, fits_u32) {
        (true, _, _) => stream_full_res(hdr, d, palette, trns, bpp, &mut rgba)?,
        (false, true, true) => stream_downscale_non_interlaced::<_, u32>(
            hdr, d, palette, trns, bpp, dst_w, dst_h, &mut rgba,
        )?,
        (false, true, false) => stream_downscale_non_interlaced::<_, u64>(
            hdr, d, palette, trns, bpp, dst_w, dst_h, &mut rgba,
        )?,
        (false, false, true) => {
            stream_downscale_adam7::<_, u32>(hdr, d, palette, trns, bpp, dst_w, dst_h, &mut rgba)?
        }
        (false, false, false) => {
            stream_downscale_adam7::<_, u64>(hdr, d, palette, trns, bpp, dst_w, dst_h, &mut rgba)?
        }
    }
    verify_zlib_trailer(&mut decoder)?;

    DecodedImage::from_scaled_rgba(dst_w, dst_h, hdr.width, hdr.height, rgba)
}

fn stream_full_res<R: Read>(
    hdr: PngHeader,
    decoder: &mut R,
    palette: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
    bpp: usize,
    rgba: &mut [u8],
) -> Result<(), ImageDecodeError> {
    let max_row_bytes = hdr.scanline_bytes(hdr.width)?;
    let mut prev_row = vec![0u8; max_row_bytes];
    let mut cur_row = vec![0u8; max_row_bytes];

    if hdr.interlace == 0 {
        for y in 0..hdr.height {
            let filter = read_scanline(decoder, &mut cur_row)?;
            unfilter_scanline_in_place(filter, &mut cur_row, &prev_row, bpp)?;
            let row_dst_base = (y as usize) * (hdr.width as usize);
            expand_row_to_rgba(
                hdr, &cur_row, hdr.width, palette, trns, 0, 1, row_dst_base, rgba,
            )?;
            std::mem::swap(&mut prev_row, &mut cur_row);
        }
        return Ok(());
    }

    for &(xs, ys, xstep, ystep) in &ADAM7_PASSES {
        if xs >= hdr.width || ys >= hdr.height {
            continue;
        }
        let pw = (hdr.width - xs).div_ceil(xstep);
        let ph = (hdr.height - ys).div_ceil(ystep);
        let row_bytes = hdr.scanline_bytes(pw)?;
        prev_row[..row_bytes].fill(0);
        for py in 0..ph {
            let filter = read_scanline(decoder, &mut cur_row[..row_bytes])?;
            unfilter_scanline_in_place(filter, &mut cur_row[..row_bytes], &prev_row[..row_bytes], bpp)?;
            let dst_y = ys + py * ystep;
            let row_dst_base = (dst_y as usize) * (hdr.width as usize);
            expand_row_to_rgba(
                hdr,
                &cur_row[..row_bytes],
                pw,
                palette,
                trns,
                xs,
                xstep,
                row_dst_base,
                rgba,
            )?;
            std::mem::swap(&mut prev_row, &mut cur_row);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn stream_downscale_non_interlaced<R: Read, T: BoxSum>(
    hdr: PngHeader,
    decoder: &mut R,
    palette: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
    bpp: usize,
    dst_w: u32,
    dst_h: u32,
    rgba: &mut [u8],
) -> Result<(), ImageDecodeError> {
    let row_bytes = hdr.scanline_bytes(hdr.width)?;
    let mut prev_row = vec![0u8; row_bytes];
    let mut cur_row = vec![0u8; row_bytes];
    let mut acc = vec![[T::default(); 5]; dst_w as usize];

    let nat_h = hdr.height as usize;
    let dh = dst_h as usize;
    let dst_row_bytes = (dst_w as usize) * 4;
    let mut cur_dy = 0usize;
    let mut rem_y = 0usize;

    for sy in 0..nat_h {
        let filter = read_scanline(decoder, &mut cur_row)?;
        unfilter_scanline_in_place(filter, &mut cur_row, &prev_row, bpp)?;
        accumulate_row_box_filter(hdr, &cur_row, palette, trns, dst_w, &mut acc)?;
        std::mem::swap(&mut prev_row, &mut cur_row);

        rem_y += dh;
        let advance = rem_y >= nat_h;
        if advance {
            rem_y -= nat_h;
        }
        if advance || sy + 1 == nat_h {
            let out_off = cur_dy * dst_row_bytes;
            flush_box_filter_row(&mut acc, &mut rgba[out_off..out_off + dst_row_bytes]);
            if advance && cur_dy + 1 < dh {
                cur_dy += 1;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn stream_downscale_adam7<R: Read, T: BoxSum>(
    hdr: PngHeader,
    decoder: &mut R,
    palette: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
    bpp: usize,
    dst_w: u32,
    dst_h: u32,
    rgba: &mut [u8],
) -> Result<(), ImageDecodeError> {
    let max_row_bytes = hdr.scanline_bytes(hdr.width)?;
    let mut prev_row = vec![0u8; max_row_bytes];
    let mut cur_row = vec![0u8; max_row_bytes];
    let use_box_acc = u64::from(dst_w) * u64::from(dst_h) <= MAX_ADAM7_BOX_FILTER_PIXELS;
    let mut acc = if use_box_acc {
        vec![[T::default(); 5]; (dst_w as usize) * (dst_h as usize)]
    } else {
        Vec::new()
    };

    for &(xs, ys, xstep, ystep) in &ADAM7_PASSES {
        if xs >= hdr.width || ys >= hdr.height {
            continue;
        }
        let pw = (hdr.width - xs).div_ceil(xstep);
        let ph = (hdr.height - ys).div_ceil(ystep);
        let row_bytes = hdr.scanline_bytes(pw)?;
        prev_row[..row_bytes].fill(0);
        for py in 0..ph {
            let filter = read_scanline(decoder, &mut cur_row[..row_bytes])?;
            unfilter_scanline_in_place(filter, &mut cur_row[..row_bytes], &prev_row[..row_bytes], bpp)?;
            let src_y = ys + py * ystep;
            if use_box_acc {
                let dst_y = ((u64::from(src_y) * u64::from(dst_h)) / u64::from(hdr.height)) as usize;
                accumulate_adam7_row_box_filter(
                    hdr,
                    &cur_row[..row_bytes],
                    pw,
                    palette,
                    trns,
                    xs,
                    xstep,
                    dst_w,
                    dst_y,
                    &mut acc,
                )?;
            } else {
                expand_adam7_row_point_sample(
                    hdr,
                    &cur_row[..row_bytes],
                    pw,
                    palette,
                    trns,
                    xs,
                    xstep,
                    src_y,
                    dst_w,
                    dst_h,
                    rgba,
                )?;
            }
            std::mem::swap(&mut prev_row, &mut cur_row);
        }
    }

    if use_box_acc {
        let dw = dst_w as usize;
        for dy in 0..dst_h as usize {
            let acc_slice = &mut acc[dy * dw..(dy + 1) * dw];
            let out_slice = &mut rgba[dy * dw * 4..(dy + 1) * dw * 4];
            flush_box_filter_row(acc_slice, out_slice);
        }
    }
    Ok(())
}

/// Legacy single-pass helper retained for unit-test coverage of Adam7 bounds/overflow checks.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn decode_pass(
    hdr: PngHeader,
    pass_data: &[u8],
    palette: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
    x_start: u32,
    y_start: u32,
    x_step: u32,
    y_step: u32,
    pass_w: u32,
    pass_h: u32,
    out_rgba: &mut [u8],
) -> Result<(), ImageDecodeError> {
    let row_bytes = hdr.scanline_bytes(pass_w)?;
    let stride = row_bytes
        .checked_add(1)
        .ok_or_else(|| ImageDecodeError::InvalidPng("scanline stride overflow".to_string()))?;
    let bpp = hdr.filter_bpp();
    let mut prev_row = vec![0u8; row_bytes];
    let mut cur_row = vec![0u8; row_bytes];

    for py in 0..pass_h {
        let src_off = (py as usize)
            .checked_mul(stride)
            .ok_or_else(|| ImageDecodeError::InvalidPng("scanline offset overflow".to_string()))?;
        let &filter = pass_data
            .get(src_off)
            .ok_or_else(|| ImageDecodeError::InvalidPng("truncated PNG scanline".to_string()))?;
        let row_start = src_off
            .checked_add(1)
            .ok_or_else(|| ImageDecodeError::InvalidPng("scanline offset overflow".to_string()))?;
        let row_end = row_start
            .checked_add(row_bytes)
            .ok_or_else(|| ImageDecodeError::InvalidPng("scanline offset overflow".to_string()))?;
        let filtered = pass_data
            .get(row_start..row_end)
            .ok_or_else(|| ImageDecodeError::InvalidPng("truncated PNG scanline".to_string()))?;
        unfilter_scanline(filter, filtered, &prev_row, &mut cur_row, bpp)?;

        let dst_y = py
            .checked_mul(y_step)
            .and_then(|dy| y_start.checked_add(dy))
            .ok_or_else(|| ImageDecodeError::InvalidPng("Adam7 Y coordinate overflow".to_string()))?;
        if dst_y >= hdr.height {
            return Err(ImageDecodeError::InvalidPng(
                "Adam7 Y coordinate out of bounds".to_string(),
            ));
        }
        let row_dst_base = (dst_y as usize)
            .checked_mul(hdr.width as usize)
            .ok_or_else(|| ImageDecodeError::InvalidPng("pixel row offset overflow".to_string()))?;
        expand_row_to_rgba(
            hdr,
            &cur_row,
            pass_w,
            palette,
            trns,
            x_start,
            x_step,
            row_dst_base,
            out_rgba,
        )?;
        std::mem::swap(&mut prev_row, &mut cur_row);
    }
    Ok(())
}
