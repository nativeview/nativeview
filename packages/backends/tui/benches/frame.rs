//! Criterion benchmarks for `nativeview-backend-tui`: full `TuiBackend` commit + replay +
//! diff + ANSI flush latency and emitted bytes per frame.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::FocusMove;
    use nativeview_backend_tui::{
        AnsiFlusher, CellAttrs, CellBuffer, CellRect, ColorDepth, CursorShape, HardwareCursor,
        PixelBuffer, PixelPresenter, RasterFallback, RasterProtocol, TermColor, TuiBackend,
    };
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{
        FlexDirection, FontStyle, Interaction, Layout, Overflow, Scroll, TextContent,
        TextDecoration, Typography, Visual,
    };

    fn bench_tui_frame_and_flush(c: &mut Criterion) {
        let mut buf = CellBuffer::new(120, 40);
        let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
        let mut out = Vec::with_capacity(64 * 1024);

        for y in 0..40u16 {
            for x in 0..120u16 {
                buf.curr_mut().set_char(
                    x,
                    y,
                    if (x + y).is_multiple_of(2) { '.' } else { ' ' },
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
                        } else if (x + y).is_multiple_of(2) {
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
                        blink: false,
                        color: None,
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

        // DrawParagraph + scroll_by + traverse_focus steady-state benchmark.
        let mut p_store = NodeStore::new();
        let mut p_changes = ChangeSet::default();
        let p_scroll = {
            let mut tx = p_store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(960.0))
                .height(Length::points(640.0));
            tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(15, 23, 42));
            tx.edit::<Typography>(NodeId::ROOT).color(Rgba::rgb(241, 245, 249));

            let mut b1 = tx.spawn();
            b1.edit::<Layout>().width(Length::points(120.0)).height(Length::points(32.0));
            b1.edit::<Interaction>().focusable(true).tab_index(Some(0));
            let b1_id = b1.id();

            let mut b2 = tx.spawn();
            b2.edit::<Layout>().width(Length::points(120.0)).height(Length::points(32.0));
            b2.edit::<Interaction>().focusable(true).tab_index(Some(0));
            let b2_id = b2.id();

            let mut para = tx.spawn();
            para.edit::<Layout>().width(Length::points(640.0)).height(Length::points(32.0));
            para.edit::<Typography>()
                .font_style(FontStyle::Italic)
                .text_decoration(TextDecoration::UNDERLINE);
            para.edit::<TextContent>()
                .text("Rich paragraph benchmark exercising DrawParagraph cell replay & wrapping");
            let para_id = para.id();

            let mut sc = tx.spawn();
            sc.edit::<Layout>()
                .flex_direction(FlexDirection::Column)
                .width(Length::points(640.0))
                .height(Length::points(160.0));
            sc.edit::<Visual>()
                .border_width(1.0)
                .border_color(Rgba::rgb(100, 116, 139))
                .overflow_y(Overflow::Scroll);
            sc.edit::<Scroll>();
            let sc_id = sc.id();
            let mut rows = Vec::new();
            for i in 0..24u32 {
                let mut r = tx.spawn();
                r.edit::<Layout>().width(Length::points(600.0)).height(Length::points(16.0));
                r.edit::<TextContent>().text(&format!("Scroll row #{i:02}"));
                rows.push(r.id());
            }
            tx.set_children(sc_id, &rows);
            tx.set_children(NodeId::ROOT, &[b1_id, b2_id, para_id, sc_id]);
            tx.commit_into(&mut p_changes);
            sc_id
        };
        let mut p_backend = TuiBackend::new(120, 40);
        p_backend.commit(&p_store, &p_changes).expect("initial paragraph bench commit");
        p_backend.flush(None, &mut scene_out);

        let mut step = 0u32;
        c.bench_function("tui_backend_paragraph_scroll_focus_120x40", |b| {
            b.iter(|| {
                step = step.wrapping_add(1);
                let _ = p_backend.traverse_focus(&p_store, FocusMove::Next);
                let dy = if step.is_multiple_of(2) { 16.0 } else { -16.0 };
                let _ = p_backend.scroll_by(&p_store, p_scroll, 0.0, dy);
                scene_out.clear();
                let dirty = p_backend.flush(None, &mut scene_out);
                black_box((dirty, scene_out.len()))
            });
        });

        // PixelPresenter half-block + Kitty U=1 cache-hit benchmarks.
        let rgba: Vec<u8> = (0..(64 * 32))
            .flat_map(|i| [(i as u8), ((i * 5) as u8), ((i * 11) as u8), 255])
            .collect();
        let px = PixelBuffer::new(&rgba, 64, 32);
        let r_rect = CellRect::new(0, 0, 32, 16);
        let r_clip = CellRect::new(0, 0, 120, 40);

        let mut hb = PixelPresenter::new(RasterProtocol::Unicode(RasterFallback::HalfBlock));
        let mut r_buf = CellBuffer::new(120, 40);
        c.bench_function("tui_pixel_presenter_half_block_32x16", |b| {
            b.iter(|| {
                hb.begin_frame();
                let ok = hb.present(r_buf.curr_mut(), r_rect, r_clip, &px, 1.0, 0);
                scene_out.clear();
                let dirty = flusher.flush_with_rasters(&mut r_buf, None, Some(&mut hb), &mut scene_out);
                r_buf.finish_frame();
                black_box((ok, dirty))
            });
        });

        let mut kitty = PixelPresenter::new(RasterProtocol::KittyDirect);
        let mut k_buf = CellBuffer::new(120, 40);
        kitty.begin_frame();
        kitty.present(k_buf.curr_mut(), r_rect, r_clip, &px, 1.0, 0);
        scene_out.clear();
        flusher.flush_with_rasters(&mut k_buf, None, Some(&mut kitty), &mut scene_out);
        k_buf.finish_frame();
        c.bench_function("tui_pixel_presenter_kitty_cache_hit_32x16", |b| {
            b.iter(|| {
                kitty.begin_frame();
                let ok = kitty.present(k_buf.curr_mut(), r_rect, r_clip, &px, 1.0, 0);
                scene_out.clear();
                let dirty =
                    flusher.flush_with_rasters(&mut k_buf, None, Some(&mut kitty), &mut scene_out);
                k_buf.finish_frame();
                black_box((ok, dirty))
            });
        });

        // Sparse & scrolling list diff bandwidth benchmark exercising shortest-byte moves + EL.
        let mut list_buf = CellBuffer::new(120, 40);
        let mut list_flusher = AnsiFlusher::new(ColorDepth::TrueColor);
        let bg = TermColor::Rgb(15, 23, 42);
        let fg = TermColor::Rgb(226, 232, 240);
        let mut scroll_off = 0u32;
        let paint_list = |buf: &mut CellBuffer, offset: u32| {
            for y in 0..40u16 {
                for x in 0..120u16 {
                    buf.curr_mut().fill_cell_bg(x, y, bg);
                }
                let idx = offset.wrapping_add(u32::from(y));
                let len = 12 + ((idx % 18) as u16);
                for x in 0..len {
                    let ch = char::from(b'a' + (((idx + u32::from(x)) % 26) as u8));
                    buf.curr_mut().set_char(x, y, ch, fg, bg, CellAttrs::NONE);
                }
            }
        };
        paint_list(&mut list_buf, 0);
        scene_out.clear();
        list_flusher.flush(&list_buf, None, &mut scene_out);
        list_buf.finish_frame();

        c.bench_function("tui_flusher_list_scroll_bandwidth_120x40", |b| {
            b.iter(|| {
                scroll_off = scroll_off.wrapping_add(1);
                paint_list(&mut list_buf, scroll_off);
                scene_out.clear();
                let dirty = list_flusher.flush(&list_buf, None, &mut scene_out);
                list_buf.finish_frame();
                black_box((dirty, scene_out.len()))
            });
        });
    }

    criterion_group!(benches, bench_tui_frame_and_flush);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
