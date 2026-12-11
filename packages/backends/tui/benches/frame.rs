//! Criterion benchmarks for `nativeview-backend-tui`: cell-grid diffing and ANSI escape-stream
//! flushing latency + emitted bytes per frame.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_tui::{
        AnsiFlusher, CellAttrs, CellBuffer, ColorDepth, CursorShape, HardwareCursor, TermColor,
    };

    fn bench_cell_diff_and_flush(c: &mut Criterion) {
        let mut buf = CellBuffer::new(120, 40);
        let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
        let mut out = Vec::with_capacity(64 * 1024);

        // Warm initial frame.
        for y in 0..40u16 {
            for x in 0..120u16 {
                buf.curr_mut().set_char(
                    x,
                    y,
                    if (x + y) % 2 == 0 { '.' } else { ' ' },
                    TermColor::Rgb(180, 190, 200),
                    TermColor::Rgb(18, 22, 28),
                    CellAttrs::NONE,
                );
            }
        }
        flusher.flush(&buf, None, &mut out);
        buf.finish_frame();

        let mut frame = 0u32;
        c.bench_function("tui_incremental_diff_and_flush_120x40", |b| {
            b.iter(|| {
                frame = frame.wrapping_add(1);
                // Repaint entire grid identically except one 40-cell status strip.
                for y in 0..40u16 {
                    for x in 0..120u16 {
                        let ch = if y == 0 && x < 40 {
                            char::from(b'0' + ((frame + u32::from(x)) % 10) as u8)
                        } else if (x + y) % 2 == 0 {
                            '.'
                        } else {
                            ' '
                        };
                        buf.curr_mut().set_char(
                            x,
                            y,
                            ch,
                            TermColor::Rgb(180, 190, 200),
                            TermColor::Rgb(18, 22, 28),
                            if y == 0 { CellAttrs::BOLD } else { CellAttrs::NONE },
                        );
                    }
                }
                out.clear();
                let dirty = flusher.flush(
                    &buf,
                    Some(HardwareCursor {
                        col: (frame % 40) as u16,
                        row: 0,
                        visible: true,
                        shape: CursorShape::Bar,
                    }),
                    &mut out,
                );
                buf.finish_frame();
                black_box((dirty, out.len()))
            });
        });
    }

    criterion_group!(benches, bench_cell_diff_and_flush);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
