//! Zero-allocation steady-state guard (`CountingAlloc`) for Inline Mode flushing.

use std::hint::black_box;

use nativeview_backend_tui::{
    AnsiFlusher, CellAttrs, CellBuffer, ColorDepth, CursorShape, HardwareCursor, ScreenMode,
    TermColor,
};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_inline_flush_is_zero_alloc() {
    let (_, ctrl) = measure_allocs(|| {
        let v = Box::new(99u64);
        black_box(*v);
    });
    assert!(ctrl.allocs >= 1, "positive CountingAlloc control must allocate");

    let mut buf = CellBuffer::new(80, 8);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    flusher.set_screen_mode(ScreenMode::Inline { max_rows: Some(12) });
    flusher.set_term_rows(24);
    let mut out = Vec::with_capacity(32 * 1024);

    let paint = |buf: &mut CellBuffer, tick: u8| {
        for y in 0..8u16 {
            for x in 0..40u16 {
                let ch = char::from(b'a' + ((x as u8).wrapping_add(tick).wrapping_add(y as u8) % 26));
                buf.curr_mut().set_char(
                    x,
                    y,
                    ch,
                    TermColor::Rgb(210, 220, 235),
                    TermColor::Reset,
                    if y == 0 { CellAttrs::BOLD } else { CellAttrs::NONE },
                );
            }
        }
    };

    let hw = Some(HardwareCursor {
        col: 12,
        row: 3,
        visible: true,
        shape: CursorShape::Bar,
        blink: false,
        color: None,
    });

    // Warm up 2 frames.
    for tick in 0..2u8 {
        paint(&mut buf, tick);
        out.clear();
        flusher.flush(&buf, hw, &mut out);
        buf.finish_frame();
    }

    // Steady-state inline frames + write_above_inline must allocate 0 times.
    let (bytes, allocs) = measure_allocs(|| {
        let mut total = 0usize;
        for tick in 2..12u8 {
            paint(&mut buf, tick);
            out.clear();
            let dirty = flusher.flush(&buf, hw, &mut out);
            total += out.len() + dirty;
            buf.finish_frame();
        }
        black_box(total)
    });
    assert!(bytes > 0);
    assert_eq!(
        allocs.allocs, 0,
        "steady-state inline flush must allocate 0 times: {allocs:?}"
    );

    // `write_above_inline` + full inline repaint into a pre-sized `out` buffer must also be 0-alloc.
    let (above_bytes, above_allocs) = measure_allocs(|| {
        out.clear();
        flusher.write_above_inline("status: step 1\nstatus: step 2", &mut out);
        buf.mark_full_redraw();
        paint(&mut buf, 13);
        let dirty = flusher.flush(&buf, hw, &mut out);
        buf.finish_frame();
        black_box(out.len() + dirty)
    });
    assert!(above_bytes > 0);
    assert_eq!(
        above_allocs.allocs, 0,
        "write_above_inline + repaint must allocate 0 times: {above_allocs:?}"
    );
}
