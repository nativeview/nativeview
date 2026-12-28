//! The `nv_scrollbar_*` C ABI that self-drawing C++ backends (Windows D2D) paint and drag overlay
//! scrollbar thumbs with matches `nativeview_layout`'s geometry (the Skia backend's source).

use nativeview_abi::NvLayoutRect;
use nativeview_engine::LayoutRect;
use nativeview_layout::{SCROLLBAR_THUMB_COLOR, scrollbar_thumbs, scrollbar_thumbs_rtl};
use nv_runtime::c_api::scrollbar::{
    nv_scrollbar_drag_offset, nv_scrollbar_thumb_rgba, nv_scrollbar_thumbs,
    nv_scrollbar_thumbs_rtl,
};

const SENTINEL: NvLayoutRect = NvLayoutRect {
    x: -1.0,
    y: -1.0,
    width: -1.0,
    height: -1.0,
};

fn rect(x: f32, y: f32, width: f32, height: f32) -> NvLayoutRect {
    NvLayoutRect {
        x,
        y,
        width,
        height,
    }
}

fn as_abi(r: Option<LayoutRect>) -> NvLayoutRect {
    r.map_or(NvLayoutRect::default(), |t| {
        rect(t.x, t.y, t.width, t.height)
    })
}

fn call(
    r: NvLayoutRect,
    scroll: (f32, f32),
    content: (f32, f32),
) -> (u8, NvLayoutRect, NvLayoutRect) {
    let (mut v, mut h) = (SENTINEL, SENTINEL);
    // SAFETY: both out pointers are valid, writable locals.
    let n = unsafe {
        nv_scrollbar_thumbs(
            r, scroll.0, scroll.1, content.0, content.1, &raw mut v, &raw mut h,
        )
    };
    (n, v, h)
}

#[test]
fn thumbs_match_the_layout_geometry_on_every_overflow_shape() {
    let r = rect(10.0, 20.0, 100.0, 100.0);
    let lr = LayoutRect {
        x: 10.0,
        y: 20.0,
        width: 100.0,
        height: 100.0,
    };
    for (content, scroll, count) in [
        ((100.0, 100.0), (0.0, 0.0), 0u8),
        ((100.0, 400.0), (0.0, 150.0), 1),
        ((400.0, 100.0), (300.0, 0.0), 1),
        ((400.0, 400.0), (120.0, 60.0), 2),
    ] {
        let (n, v, h) = call(r, scroll, content);
        let (ev, eh) = scrollbar_thumbs(lr, scroll, content, (0.0, 0.0));
        assert_eq!(n, count, "{content:?}");
        // Absent thumbs are written as all-zero rects, never left untouched.
        assert_eq!((v, h), (as_abi(ev), as_abi(eh)), "{content:?}");
    }
}

#[test]
fn null_out_pointers_are_skipped_but_still_counted() {
    // SAFETY: null out pointers are documented as allowed.
    let n = unsafe {
        nv_scrollbar_thumbs(
            rect(0.0, 0.0, 100.0, 100.0),
            0.0,
            0.0,
            400.0,
            400.0,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    };
    assert_eq!(n, 2);
}

#[test]
fn drag_offset_maps_thumb_travel_and_clamps() {
    let r = rect(0.0, 0.0, 100.0, 200.0);
    // track 194, thumb 48.5, travel 145.5 onto 600.
    assert!((nv_scrollbar_drag_offset(r, 100.0, 800.0, 1, 0.0, 72.75) - 300.0).abs() < 1e-3);
    assert_eq!(
        nv_scrollbar_drag_offset(r, 100.0, 800.0, 1, 0.0, 1e6),
        600.0
    );
    assert_eq!(nv_scrollbar_drag_offset(r, 100.0, 800.0, 1, 0.0, -1e6), 0.0);
    assert_eq!(nv_scrollbar_drag_offset(r, 100.0, 800.0, 0, 7.0, 50.0), 7.0); // x does not overflow
    assert_eq!(
        nv_scrollbar_drag_offset(r, 100.0, 800.0, 1, 5.0, f32::NAN),
        5.0
    );
}

#[test]
fn thumb_colour_is_the_shared_constant() {
    assert_eq!(nv_scrollbar_thumb_rgba(), SCROLLBAR_THUMB_COLOR.to_u32());
    assert_eq!(
        nv_scrollbar_thumb_rgba().to_le_bytes(),
        [148, 163, 184, 150]
    );
}

#[test]
fn rtl_thumbs_flip_vertical_to_left_and_map_negative_horizontal_scroll() {
    let r = rect(10.0, 20.0, 200.0, 100.0);
    let lr = LayoutRect {
        x: 10.0,
        y: 20.0,
        width: 200.0,
        height: 100.0,
    };
    for scroll in [(0.0, 0.0), (-200.0, 50.0), (-400.0, 200.0)] {
        let (mut v, mut h) = (SENTINEL, SENTINEL);
        // SAFETY: both out pointers are valid, writable locals.
        let n = unsafe {
            nv_scrollbar_thumbs_rtl(r, scroll.0, scroll.1, 600.0, 300.0, 1, &raw mut v, &raw mut h)
        };
        let (ev, eh) = scrollbar_thumbs_rtl(lr, scroll, (600.0, 300.0), (0.0, 0.0), true);
        assert_eq!(n, 2);
        assert_eq!((v, h), (as_abi(ev), as_abi(eh)));
        // Vertical thumb sits on the left edge under RTL (x = 10 + 3 = 13).
        assert!((v.x - 13.0).abs() < 1e-3, "expected left-edge RTL thumb, got {v:?}");
    }
    let (mut v0, mut h_start) = (SENTINEL, SENTINEL);
    let (mut v1, mut h_end) = (SENTINEL, SENTINEL);
    // SAFETY: valid locals.
    unsafe {
        nv_scrollbar_thumbs_rtl(r, 0.0, 0.0, 600.0, 300.0, 1, &raw mut v0, &raw mut h_start);
        nv_scrollbar_thumbs_rtl(r, -400.0, 0.0, 600.0, 300.0, 1, &raw mut v1, &raw mut h_end);
    }
    assert!(
        h_start.x > h_end.x,
        "RTL horizontal thumb at scroll_x=0 ({h_start:?}) must sit right of scroll_x=-max ({h_end:?})"
    );
}
