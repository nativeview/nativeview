//! Zero-allocation steady-state guards (`CountingAlloc`) for `nativeview-backend-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{
    AnsiFlusher, CellAttrs, CellBuffer, ColorDepth, CursorShape, HardwareCursor, TermColor,
};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_draw_diff_flush_is_zero_alloc() {
    // Positive control: verify CountingAlloc catches real heap allocations.
    let (_, control_allocs) = measure_allocs(|| {
        let v = Box::new(42u64);
        black_box(*v);
    });
    assert!(control_allocs.allocs >= 1, "positive control must allocate");

    let mut buf = CellBuffer::new(80, 24);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::with_capacity(32 * 1024);

    let paint_frame = |buf: &mut CellBuffer, tick: u8| {
        let uri_id = buf.curr_mut().intern_uri("https://nativeview.org");
        let family = "👩\u{200d}👩\u{200d}👧\u{200d}👦";
        for y in 0..24u16 {
            for x in 0..80u16 {
                let ch = char::from(b'a' + ((x as u8).wrapping_add(tick) % 26));
                buf.curr_mut().set_char(
                    x,
                    y,
                    ch,
                    TermColor::Rgb(200, 210, 220),
                    TermColor::Rgb(20, 24, 30),
                    if y == 0 { CellAttrs::BOLD } else { CellAttrs::NONE },
                );
            }
        }
        buf.curr_mut().set_grapheme(
            2,
            1,
            family,
            2,
            TermColor::Rgb(255, 255, 255),
            TermColor::Rgb(20, 24, 30),
            CellAttrs::NONE,
            uri_id,
        );
    };

    // Warm two frames so both prev and curr arenas/URI tables reach steady-state capacity.
    for tick in 0..2u8 {
        paint_frame(&mut buf, tick);
        out.clear();
        flusher.flush(
            &buf,
            Some(HardwareCursor {
                col: 5,
                row: 1,
                visible: true,
                shape: CursorShape::Bar,
            }),
            &mut out,
        );
        buf.finish_frame();
    }

    let (bytes, allocs) = measure_allocs(|| {
        let mut total_bytes = 0usize;
        for tick in 2..10u8 {
            paint_frame(&mut buf, tick);
            out.clear();
            let dirty = flusher.flush(
                &buf,
                Some(HardwareCursor {
                    col: 5,
                    row: 1,
                    visible: true,
                    shape: CursorShape::Bar,
                }),
                &mut out,
            );
            total_bytes += out.len() + dirty;
            buf.finish_frame();
        }
        black_box(total_bytes)
    });
    assert!(bytes > 0);
    assert_eq!(allocs.allocs, 0, "steady-state draw/diff/flush must allocate 0 times: {allocs:?}");
}
