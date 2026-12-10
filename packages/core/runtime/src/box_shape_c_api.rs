//! Stateless single-source C ABI (`nv_box_shape_*`) resolving flat `nv.res.box_shape` resource
//! bytes into platform-agnostic cubic Bézier path verbs and exact zero-allocation hit-testing.
//!
//! Shared across C++ (Windows D2D, Linux GTK/Qt), Swift (macOS/iOS), Kotlin (Android), and Dart
//! (Flutter) hosts so every backend renders and hit-tests the exact same geometry as Rust/Skia
//! without duplicating polygon filleting, superellipse math, or ray-casting.

use std::panic::{AssertUnwindSafe, catch_unwind};

use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_tables::clip::squircle::PathVerb;
use nativeview_tables::shape::{
    BoxShapeRes, BoxShapeView, box_shape_view_contains_point, emit_box_shape_view,
};

/// Path verb tag: `MoveTo(x, y)` (2 floats in `out_coords`).
pub const NV_PATH_VERB_MOVE_TO: u8 = 0;
/// Path verb tag: `LineTo(x, y)` (2 floats in `out_coords`).
pub const NV_PATH_VERB_LINE_TO: u8 = 1;
/// Path verb tag: `CubicTo(cx1, cy1, cx2, cy2, x, y)` (6 floats in `out_coords`).
pub const NV_PATH_VERB_CUBIC_TO: u8 = 2;
/// Path verb tag: `Close` (0 floats in `out_coords`).
pub const NV_PATH_VERB_CLOSE: u8 = 3;

/// Hard upper bound on input `u32` words to guard against malformed huge lengths.
const MAX_SHAPE_WORDS: usize = 65_536;
/// Stack buffer capacity (in `u32` words) for unaligned byte-slice fallback decoding.
const STACK_WORDS: usize = 256;

/// Decodes and validates raw little-endian `u32` words from `shape_bytes[..shape_len]` and invokes
/// `f` with the zero-copy [`BoxShapeView`], returning `None` on invalid/malformed input.
///
/// Zero heap allocations for all 4-byte-aligned little-endian buffers (standard `NvSceneView`
/// resource slices) and for unaligned inputs up to `STACK_WORDS * 4` bytes.
///
/// # Safety
/// If `shape_bytes` is non-null and `shape_len > 0`, `shape_bytes[..shape_len]` must be readable.
unsafe fn with_validated_shape<R>(
    shape_bytes: *const u8,
    shape_len: u32,
    f: impl FnOnce(BoxShapeView<'_>) -> R,
) -> Option<R> {
    if shape_bytes.is_null() || shape_len == 0 || (shape_len & 3) != 0 {
        return None;
    }
    let word_count = (shape_len / 4) as usize;
    if word_count > MAX_SHAPE_WORDS {
        return None;
    }

    #[cfg(target_endian = "little")]
    if (shape_bytes as usize).is_multiple_of(core::mem::align_of::<u32>()) {
        // SAFETY: caller guarantees `shape_bytes[..shape_len]` is readable, `shape_len` is a
        // multiple of 4, pointer is `u32`-aligned, and target is little-endian.
        let words = unsafe { core::slice::from_raw_parts(shape_bytes.cast::<u32>(), word_count) };
        let vw = ValidatedWords::<BoxShapeRes>::try_new(words)?;
        return Some(f(BoxShapeRes::view(vw)));
    }

    // SAFETY: caller guarantees `shape_bytes[..shape_len]` is readable.
    let bytes = unsafe { core::slice::from_raw_parts(shape_bytes, shape_len as usize) };
    let (chunks, _) = bytes.as_chunks::<4>();
    if word_count <= STACK_WORDS {
        let mut buf = [0u32; STACK_WORDS];
        for (dst, &chunk) in buf[..word_count].iter_mut().zip(chunks) {
            *dst = u32::from_le_bytes(chunk);
        }
        let vw = ValidatedWords::<BoxShapeRes>::try_new(&buf[..word_count])?;
        Some(f(BoxShapeRes::view(vw)))
    } else {
        let mut buf = Vec::with_capacity(word_count);
        for &chunk in chunks {
            buf.push(u32::from_le_bytes(chunk));
        }
        let vw = ValidatedWords::<BoxShapeRes>::try_new(&buf)?;
        Some(f(BoxShapeRes::view(vw)))
    }
}

#[inline]
unsafe fn write_u32(dst: *mut u32, val: u32) {
    if !dst.is_null() {
        // SAFETY: caller guarantees any non-null out pointer is writable.
        unsafe { dst.write(val) };
    }
}

/// Resolves validated flat `nv.res.box_shape` bytes into clockwise path verbs (`NV_PATH_VERB_*`)
/// and flattened `f32` coordinates anchored at `(x, y, width, height)` with concentric offset
/// `inset_px` (`> 0` shrinks inward, `< 0` expands outward).
///
/// Returns:
/// - `1` on valid shape when all verbs and coordinates fit in the caller's buffers;
/// - `2` on valid shape when truncated (required counts are written to `out_verb_count` and
///   `out_coord_count` so the caller can resize and re-invoke);
/// - `0` on invalid/malformed bytes, non-finite inputs, or non-positive `(width, height)`.
///
/// # Safety
/// - When `shape_len > 0`, `shape_bytes` must point to `shape_len` readable bytes.
/// - Non-null `out_verbs` must be writable for `verb_cap` bytes.
/// - Non-null `out_coords` must be writable for `coord_cap` `f32`s.
/// - Non-null `out_verb_count` / `out_coord_count` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_box_shape_resolve(
    shape_bytes: *const u8,
    shape_len: u32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    inset_px: f32,
    out_verbs: *mut u8,
    verb_cap: u32,
    out_coords: *mut f32,
    coord_cap: u32,
    out_verb_count: *mut u32,
    out_coord_count: *mut u32,
) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: caller guarantees non-null count pointers are writable.
        unsafe {
            write_u32(out_verb_count, 0);
            write_u32(out_coord_count, 0);
        }
        if !x.is_finite()
            || !y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
            || !inset_px.is_finite()
        {
            return 0;
        }
        // SAFETY: caller guarantees `shape_bytes[..shape_len]` is readable when non-null.
        let res = unsafe {
            with_validated_shape(shape_bytes, shape_len, |view| {
                let mut v_count = 0u32;
                let mut c_count = 0u32;
                let mut truncated = false;

                emit_box_shape_view(view, x, y, width, height, inset_px, |verb| {
                    let (tag, coords, n_coords): (u8, [f32; 6], u32) = match verb {
                        PathVerb::MoveTo(px, py) => {
                            (NV_PATH_VERB_MOVE_TO, [px, py, 0.0, 0.0, 0.0, 0.0], 2)
                        }
                        PathVerb::LineTo(px, py) => {
                            (NV_PATH_VERB_LINE_TO, [px, py, 0.0, 0.0, 0.0, 0.0], 2)
                        }
                        PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: px, y: py } => {
                            (NV_PATH_VERB_CUBIC_TO, [c1x, c1y, c2x, c2y, px, py], 6)
                        }
                        PathVerb::Close => (NV_PATH_VERB_CLOSE, [0.0; 6], 0),
                    };

                    if !out_verbs.is_null() && v_count < verb_cap {
                        // SAFETY: `v_count < verb_cap` and caller guarantees `out_verbs[..verb_cap]` is writable.
                        out_verbs.add(v_count as usize).write(tag);
                    } else {
                        truncated = true;
                    }
                    v_count = v_count.saturating_add(1);

                    if n_coords > 0 {
                        if !out_coords.is_null()
                            && c_count.checked_add(n_coords).is_some_and(|end| end <= coord_cap)
                        {
                            // SAFETY: `c_count + n_coords <= coord_cap` and `out_coords[..coord_cap]` is writable.
                            core::ptr::copy_nonoverlapping(
                                coords.as_ptr(),
                                out_coords.add(c_count as usize),
                                n_coords as usize,
                            );
                        } else {
                            truncated = true;
                        }
                        c_count = c_count.saturating_add(n_coords);
                    }
                });

                (v_count, c_count, truncated)
            })
        };

        let Some((v_count, c_count, truncated)) = res else {
            return 0;
        };
        // SAFETY: caller guarantees non-null count pointers are writable.
        unsafe {
            write_u32(out_verb_count, v_count);
            write_u32(out_coord_count, c_count);
        }
        if truncated { 2 } else { 1 }
    }))
    .unwrap_or(0)
}

/// Evaluates whether local point `(px, py)` inside a box `(0..width, 0..height)` lies inside the
/// validated flat `nv.res.box_shape` bytes.
///
/// Returns `1` if inside, or `0` if outside, malformed, or given non-finite/non-positive inputs.
///
/// # Safety
/// When `shape_len > 0`, `shape_bytes` must point to `shape_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_box_shape_contains_point(
    shape_bytes: *const u8,
    shape_len: u32,
    px: f32,
    py: f32,
    width: f32,
    height: f32,
) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        if !px.is_finite()
            || !py.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
        {
            return 0;
        }
        // SAFETY: caller guarantees `shape_bytes[..shape_len]` is readable when non-null.
        unsafe {
            with_validated_shape(shape_bytes, shape_len, |view| {
                u8::from(box_shape_view_contains_point(view, px, py, width, height))
            })
        }
        .unwrap_or(0)
    }))
    .unwrap_or(0)
}
