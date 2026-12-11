//! Zero-allocation steady-state guards (`CountingAlloc`) for `nativeview-backend-tui`:
//! covers both direct `CellBuffer` + `AnsiFlusher` and full `TuiBackend::commit` + `paint` +
//! `flush` on a live `NodeStore` scene.

use std::hint::black_box;

use nativeview_backend_tui::{
    AnsiFlusher, CellAttrs, CellBuffer, ColorDepth, CursorShape, HardwareCursor, TermColor,
    TuiBackend,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, TextContent, Visual};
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
    assert_eq!(
        allocs.allocs, 0,
        "steady-state draw/diff/flush must allocate 0 times: {allocs:?}"
    );
}

#[test]
fn steady_state_tui_backend_commit_paint_flush_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let card = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(192.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let mut card_nm = tx.spawn();
        card_nm
            .edit::<Layout>()
            .width(Length::points(240.0))
            .height(Length::points(96.0));
        card_nm
            .edit::<Visual>()
            .background(Rgba::rgb(30, 41, 59))
            .border_width(1.0)
            .border_color(Rgba::rgb(148, 163, 184))
            .border_radius(8.0)
            .opacity(1.0);
        let card_id = card_nm.id();

        let mut label_nm = tx.spawn();
        label_nm
            .edit::<Layout>()
            .width(Length::points(160.0))
            .height(Length::points(16.0));
        label_nm
            .edit::<TextContent>()
            .text("Native View TUI");
        let label_id = label_nm.id();

        tx.set_children(card_id, &[label_id]);
        tx.set_children(NodeId::ROOT, &[card_id]);
        tx.commit_into(&mut changes);
        card_id
    };

    let mut backend = TuiBackend::new(40, 12);
    let mut out = Vec::with_capacity(32 * 1024);

    // Warm 3 commits (composite opacity updates) so all compositor/store scratch buffers are warm.
    backend.commit(&store, &changes).expect("initial commit");
    backend.flush(None, &mut out);
    for step in 1..=3u8 {
        {
            let mut tx = store.tx();
            tx.edit::<Visual>(card).opacity(0.5 + f32::from(step) * 0.1);
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("warm commit");
        out.clear();
        backend.flush(None, &mut out);
    }

    let (bytes, allocs) = measure_allocs(|| {
        let mut total = 0usize;
        for step in 0..8u8 {
            {
                let mut tx = store.tx();
                tx.edit::<Visual>(card)
                    .opacity(0.6 + f32::from(step % 4) * 0.1);
                tx.commit_into(&mut changes);
            }
            let _ = backend.commit(&store, &changes);
            out.clear();
            let dirty = backend.flush(None, &mut out);
            total += out.len() + dirty;
        }
        black_box(total)
    });
    assert!(bytes > 0);
    assert_eq!(
        allocs.allocs, 0,
        "steady-state TuiBackend commit+paint+flush must allocate 0 times: {allocs:?}"
    );
}
