//! Zero-allocation overlay scrollbar C ABI (`nv_scrollbar_*`) for self-drawing C++ backends
//! (Windows D2D): thumb geometry, thumb-drag offset mapping, and thumb colour, single-sourced
//! from [`nativeview_layout`] (the same functions the Skia backend paints with).

use std::panic::{AssertUnwindSafe, catch_unwind};

use nativeview_abi::NvLayoutRect;
use nativeview_engine::LayoutRect;
use nativeview_layout::{SCROLLBAR_THUMB_COLOR, scrollbar_thumb_drag_offset, scrollbar_thumbs};

#[inline]
fn layout_rect(r: NvLayoutRect) -> LayoutRect {
    LayoutRect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

/// Writes `thumb` (an all-zero rect when absent) to a non-null `dst`; `1` when the thumb exists.
///
/// # Safety
/// A non-null `dst` must be writable.
#[inline]
unsafe fn write_thumb(thumb: Option<LayoutRect>, dst: *mut NvLayoutRect) -> u8 {
    if !dst.is_null() {
        let out = thumb.map_or(NvLayoutRect::default(), |t| NvLayoutRect {
            x: t.x,
            y: t.y,
            width: t.width,
            height: t.height,
        });
        // SAFETY: the caller guarantees a non-null `dst` is writable.
        unsafe { dst.write(out) };
    }
    u8::from(thumb.is_some())
}

/// Overlay thumbs of a scroll container painted at `rect` with offset `(scroll_x, scroll_y)` and
/// content extent `(content_width, content_height)` (no overscroll). Writes each thumb (an
/// all-zero rect when that axis shows none) to its non-null out pointer and returns how many
/// thumbs exist (`0..=2`). A thumb's corner radius is half its thickness.
///
/// # Safety
/// Non-null `out_vertical` / `out_horizontal` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_scrollbar_thumbs(
    rect: NvLayoutRect,
    scroll_x: f32,
    scroll_y: f32,
    content_width: f32,
    content_height: f32,
    out_vertical: *mut NvLayoutRect,
    out_horizontal: *mut NvLayoutRect,
) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        let (v, h) = scrollbar_thumbs(
            layout_rect(rect),
            (scroll_x, scroll_y),
            (content_width, content_height),
            (0.0, 0.0),
        );
        // SAFETY: the caller guarantees non-null out pointers are writable.
        unsafe { write_thumb(v, out_vertical) + write_thumb(h, out_horizontal) }
    }))
    .unwrap_or(0)
}

/// Scroll offset along one axis (`vertical != 0`: y) after that axis's thumb was dragged `delta`
/// px from a press made at offset `start` (clamped to the scroll range; `start` when the axis
/// does not overflow or on a panic).
#[unsafe(no_mangle)]
pub extern "C" fn nv_scrollbar_drag_offset(
    rect: NvLayoutRect,
    content_width: f32,
    content_height: f32,
    vertical: u8,
    start: f32,
    delta: f32,
) -> f32 {
    catch_unwind(|| {
        scrollbar_thumb_drag_offset(
            layout_rect(rect),
            (content_width, content_height),
            vertical != 0,
            start,
            delta,
        )
    })
    .unwrap_or(start)
}

/// Overlay thumb colour, packed `r | g << 8 | b << 16 | a << 24`.
#[unsafe(no_mangle)]
pub extern "C" fn nv_scrollbar_thumb_rgba() -> u32 {
    SCROLLBAR_THUMB_COLOR.to_u32()
}
