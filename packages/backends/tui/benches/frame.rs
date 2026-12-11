//! Criterion benchmarks for `nativeview-backend-tui`: full `TuiBackend` commit + replay +
//! diff + ANSI flush latency and emitted bytes per frame.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_tui::{
        AnsiFlusher, CellAttrs, CellBuffer, ColorDepth, CursorShape, HardwareCursor, TermColor,
        TuiBackend,
    };
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{FlexDirection, Layout, TextContent, Visual};

    fn bench_tui_frame_and_flush(c: &mut Criterion) {
        let mut buf = CellBuffer::new(120, 40);
        let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
        let mut out = Vec::with_capacity(64 * 1024);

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

        // Full StoreBackend commit + compositor replay + diff + flush benchmark.
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let cards: Vec<NodeId> = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(960.0))
                .height(Length::points(640.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Visual>(NodeId::ROOT)
                .background(Rgba::rgb(15, 23, 42));
            let mut ids = Vec::new();
            for i in 0..16u32 {
                let mut card = tx.spawn();
                card.edit::<Layout>()
                    .width(Length::points(480.0))
                    .height(Length::points(32.0));
                card.edit::<Visual>()
                    .background(Rgba::rgb(30, 41, 59))
                    .border_width(1.0)
                    .border_color(Rgba::rgb(100, 116, 139))
                    .border_radius(4.0)
                    .opacity(1.0);
                let cid = card.id();
                let mut lbl = tx.spawn();
                lbl.edit::<Layout>()
                    .width(Length::points(320.0))
                    .height(Length::points(16.0));
                lbl.edit::<TextContent>()
                    .text(&format!("Panel item #{i}"));
                let lid = lbl.id();
                tx.set_children(cid, &[lid]);
                ids.push(cid);
            }
            tx.set_children(NodeId::ROOT, &ids);
            tx.commit_into(&mut changes);
            ids
        };

        let mut backend = TuiBackend::new(120, 40);
        backend
            .commit(&store, &changes)
            .expect("initial tui bench commit");
        let mut scene_out = Vec::with_capacity(64 * 1024);
        backend.flush(None, &mut scene_out);

        let mut tick = 0u32;
        c.bench_function("tui_backend_commit_paint_flush_120x40", |b| {
            b.iter(|| {
                tick = tick.wrapping_add(1);
                {
                    let mut tx = store.tx();
                    let target = cards[(tick as usize) % cards.len()];
                    tx.edit::<Visual>(target)
                        .opacity(0.6 + ((tick % 5) as f32) * 0.08);
                    tx.commit_into(&mut changes);
                }
                let _ = backend.commit(&store, &changes);
                scene_out.clear();
                let dirty = backend.flush(None, &mut scene_out);
                black_box((dirty, scene_out.len()))
            });
        });
    }

    criterion_group!(benches, bench_tui_frame_and_flush);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
