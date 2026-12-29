//! Zero-allocation steady-state guards (`CountingAlloc`) for `nativeview-backend-tui`:
//! covers both direct `CellBuffer` + `AnsiFlusher` and full `TuiBackend::commit` + `paint` +
//! `flush` on a live `NodeStore` scene.

use std::hint::black_box;

use nativeview_abi::{ColorRgba, FocusMove};
use nativeview_backend_tui::{
    AnsiFlusher, CellAttrs, CellBuffer, ColorDepth, CursorShape, HardwareCursor, TermColor,
    TuiBackend,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    FlexDirection, FontStyle, Interaction, Layout, Overflow, Scroll, TextContent, TextDecoration,
    Typography, Visual,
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

    for depth in [ColorDepth::TrueColor, ColorDepth::Ansi256, ColorDepth::Ansi16] {
        flusher.set_color_depth(depth);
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
                    blink: false,
                    color: None,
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
                        blink: false,
                        color: None,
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
            "steady-state draw/diff/flush ({depth:?}) must allocate 0 times: {allocs:?}"
        );
    }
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
            backend
                .commit(&store, &changes)
                .expect("steady-state commit must succeed");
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

#[test]
fn steady_state_draw_paragraph_scroll_and_focus_traversal_are_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroll_id = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(480.0))
            .height(Length::points(256.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));
        tx.edit::<Typography>(NodeId::ROOT)
            .color(Rgba::rgb(241, 245, 249));

        // Focusable buttons for `traverse_focus`
        let mut b1 = tx.spawn();
        b1.edit::<Layout>()
            .width(Length::points(120.0))
            .height(Length::points(32.0));
        b1.edit::<Visual>().background(Rgba::rgb(37, 99, 235));
        b1.edit::<Interaction>().focusable(true).tab_index(Some(0));
        let b1_id = b1.id();

        let mut b2 = tx.spawn();
        b2.edit::<Layout>()
            .width(Length::points(120.0))
            .height(Length::points(32.0));
        b2.edit::<Visual>().background(Rgba::rgb(51, 65, 85));
        b2.edit::<Interaction>().focusable(true).tab_index(Some(0));
        let b2_id = b2.id();

        // Styled paragraph triggering `LocalPaintOp::DrawParagraph` (italic + underline)
        let mut para = tx.spawn();
        para.edit::<Layout>()
            .width(Length::points(400.0))
            .height(Length::points(32.0));
        para.edit::<Typography>()
            .font_style(FontStyle::Italic)
            .text_decoration(TextDecoration::UNDERLINE);
        para.edit::<TextContent>()
            .text("Styled paragraph exercising DrawParagraph replay with UTF-8 café & CJK 界");
        let para_id = para.id();

        // Scrollable container for `scroll_by`
        let mut scroller = tx.spawn();
        scroller
            .edit::<Layout>()
            .flex_direction(FlexDirection::Column)
            .width(Length::points(400.0))
            .height(Length::points(96.0));
        scroller
            .edit::<Visual>()
            .background(Rgba::rgb(24, 33, 52))
            .border_width(1.0)
            .border_color(Rgba::rgb(100, 116, 139))
            .overflow_y(Overflow::Scroll);
        scroller.edit::<Scroll>();
        let sid = scroller.id();

        let mut rows = Vec::new();
        for i in 0..12u32 {
            let mut r = tx.spawn();
            r.edit::<Layout>()
                .width(Length::points(360.0))
                .height(Length::points(16.0));
            r.edit::<TextContent>().text(&format!("Scroll item {i:02}"));
            rows.push(r.id());
        }
        tx.set_children(sid, &rows);
        tx.set_children(NodeId::ROOT, &[b1_id, b2_id, para_id, sid]);
        tx.commit_into(&mut changes);
        sid
    };

    let mut backend = TuiBackend::new(60, 16);
    let mut out = Vec::with_capacity(64 * 1024);

    // Warm commit + scroll + focus traversal (both scrolled and unscrolled) + flush so all
    // scratch buffers reach steady capacity.
    backend.commit(&store, &changes).expect("initial commit");
    backend.flush(None, &mut out);
    for step in 0..4 {
        let _ = backend.traverse_focus(&store, FocusMove::Next);
        out.clear();
        backend.flush(None, &mut out);
        let dy = if step % 2 == 0 { 16.0 } else { -16.0 };
        let _ = backend.scroll_by(&store, scroll_id, 0.0, dy);
        out.clear();
        backend.flush(None, &mut out);
    }

    let (tf_allocs, sc_allocs, fl_allocs, bytes) = {
        let mut total = 0usize;
        let mut tf_n = 0usize;
        let mut sc_n = 0usize;
        let mut fl_n = 0usize;
        let mut tf_b = 0usize;
        let mut sc_b = 0usize;
        let mut fl_b = 0usize;
        for step in 0..20 {
            let (_, a) = measure_allocs(|| {
                let _ = black_box(backend.traverse_focus(&store, FocusMove::Next));
            });
            tf_n += a.allocs;
            tf_b += a.bytes;
            out.clear();
            let (n1, a) = measure_allocs(|| backend.flush(None, &mut out));
            fl_n += a.allocs;
            fl_b += a.bytes;
            total += n1;

            let dy = if step % 2 == 0 { 16.0 } else { -16.0 };
            let (_, a) = measure_allocs(|| {
                let _ = black_box(backend.scroll_by(&store, scroll_id, 0.0, dy));
            });
            sc_n += a.allocs;
            sc_b += a.bytes;
            out.clear();
            let (n2, a) = measure_allocs(|| backend.flush(None, &mut out));
            fl_n += a.allocs;
            fl_b += a.bytes;
            total += n2;
        }
        ((tf_n, tf_b), (sc_n, sc_b), (fl_n, fl_b), black_box(total))
    };
    assert!(bytes > 0);
    assert_eq!(
        (tf_allocs.0, sc_allocs.0, fl_allocs.0),
        (0, 0, 0),
        "steady-state DrawParagraph + scroll_by + traverse_focus must allocate 0 times: \
         traverse_focus={tf_allocs:?}, scroll_by={sc_allocs:?}, flush={fl_allocs:?}"
    );
}

#[test]
fn steady_state_pixel_presenter_half_block_and_kitty_cache_hit_are_zero_alloc() {
    use nativeview_backend_tui::{
        AnsiFlusher, CellAttrs, CellBuffer, CellRect, ColorDepth, PixelBuffer, PixelPresenter,
        RasterFallback, RasterProtocol, TermColor,
    };

    // Positive CountingAlloc control so the guard can never pass vacuously.
    let (_, ctrl) = measure_allocs(|| {
        black_box(Box::new(0xDEAD_BEEFu64));
    });
    assert!(ctrl.allocs >= 1 && ctrl.bytes >= 8, "CountingAlloc control failed: {ctrl:?}");

    let rgba_a: Vec<u8> = (0..(16 * 16))
        .flat_map(|i| [(i as u8), ((i * 3) as u8), ((i * 7) as u8), 255])
        .collect();
    let rgba_b: Vec<u8> = (0..(16 * 16))
        .flat_map(|i| [((i * 5) as u8), (i as u8), ((i * 2) as u8), 255])
        .collect();
    let pixels_a = PixelBuffer::new(&rgba_a, 16, 16);
    let pixels_b = PixelBuffer::new(&rgba_b, 16, 16);
    let rect = CellRect::new(1, 1, 8, 4);
    let clip = CellRect::new(0, 0, 20, 10);

    // 1. Half-block steady state alternating two buffers -> dirty > 0, !out.is_empty(), 0 allocs.
    let mut hb_presenter = PixelPresenter::new(RasterProtocol::Unicode(RasterFallback::HalfBlock));
    let mut buf = CellBuffer::new(20, 10);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::with_capacity(16384);

    for px in [&pixels_a, &pixels_b] {
        hb_presenter.begin_frame();
        assert!(hb_presenter.present(buf.curr_mut(), rect, clip, px, 1.0, 0));
        out.clear();
        flusher.flush_with_rasters(&mut buf, None, Some(&mut hb_presenter), &mut out);
        buf.finish_frame();
    }

    let (hb_dirty, hb_allocs) = measure_allocs(|| {
        let mut total_dirty = 0usize;
        for step in 0..8 {
            let px = if step % 2 == 0 { &pixels_a } else { &pixels_b };
            out.clear();
            hb_presenter.begin_frame();
            assert!(hb_presenter.present(buf.curr_mut(), rect, clip, px, 1.0, 0));
            let d = flusher.flush_with_rasters(&mut buf, None, Some(&mut hb_presenter), &mut out);
            assert!(d > 0 && !out.is_empty(), "half-block flush must emit real diff bytes");
            total_dirty += d;
            buf.finish_frame();
        }
        total_dirty
    });
    assert!(hb_dirty > 0);
    assert_eq!(
        hb_allocs.allocs, 0,
        "half-block steady-state present+flush must allocate 0 bytes: {hb_allocs:?}"
    );

    // 2. Kitty U=1 cache-hit steady state alternating two warm slots + dirty sibling -> 0 allocs.
    let mut kitty_presenter = PixelPresenter::new(RasterProtocol::KittyDirect);
    let mut kbuf = CellBuffer::new(20, 10);
    let mut kout = Vec::with_capacity(16384);

    for px in [&pixels_a, &pixels_b] {
        kitty_presenter.begin_frame();
        assert!(kitty_presenter.present(kbuf.curr_mut(), rect, clip, px, 1.0, 0));
        kout.clear();
        flusher.flush_with_rasters(&mut kbuf, None, Some(&mut kitty_presenter), &mut kout);
        kbuf.finish_frame();
    }

    let (kitty_dirty, kitty_allocs) = measure_allocs(|| {
        let mut total_dirty = 0usize;
        for step in 0..8 {
            let px = if step % 2 == 0 { &pixels_a } else { &pixels_b };
            let ch = if step % 2 == 0 { 'A' } else { 'B' };
            kout.clear();
            kitty_presenter.begin_frame();
            assert!(kitty_presenter.present(kbuf.curr_mut(), rect, clip, px, 1.0, 0));
            kbuf.curr_mut()
                .set_char(0, 0, ch, TermColor::Rgb(255, 255, 255), TermColor::Reset, CellAttrs::NONE);
            let d = flusher.flush_with_rasters(&mut kbuf, None, Some(&mut kitty_presenter), &mut kout);
            assert!(d > 0 && !kout.is_empty(), "Kitty cache-hit flush must emit real diff bytes");
            total_dirty += d;
            kbuf.finish_frame();
        }
        total_dirty
    });
    assert!(kitty_dirty > 0);
    assert_eq!(
        kitty_allocs.allocs, 0,
        "Kitty U=1 cache-hit steady-state present+flush must allocate 0 bytes: {kitty_allocs:?}"
    );

    // 3. iTerm2 cache-hit steady state alternating two warm slots -> 0 allocs.
    let mut iterm2_presenter = PixelPresenter::new(RasterProtocol::Iterm2);
    let mut ibuf = CellBuffer::new(20, 10);
    let mut iout = Vec::with_capacity(16384);

    for px in [&pixels_a, &pixels_b] {
        iterm2_presenter.begin_frame();
        assert!(iterm2_presenter.present(ibuf.curr_mut(), rect, clip, px, 1.0, 0));
        iout.clear();
        flusher.flush_with_rasters(&mut ibuf, None, Some(&mut iterm2_presenter), &mut iout);
        ibuf.finish_frame();
    }

    let (iterm2_bytes, iterm2_allocs) = measure_allocs(|| {
        let mut total_bytes = 0usize;
        for step in 0..8 {
            let px = if step % 2 == 0 { &pixels_a } else { &pixels_b };
            iout.clear();
            iterm2_presenter.begin_frame();
            assert!(iterm2_presenter.present(ibuf.curr_mut(), rect, clip, px, 1.0, 0));
            let _ = flusher.flush_with_rasters(&mut ibuf, None, Some(&mut iterm2_presenter), &mut iout);
            assert!(!iout.is_empty(), "iTerm2 alternating cache-hit must re-emit cached payload");
            total_bytes += iout.len();
            ibuf.finish_frame();
        }
        total_bytes
    });
    assert!(iterm2_bytes > 0);
    assert_eq!(
        iterm2_allocs.allocs, 0,
        "iTerm2 cache-hit steady-state present+flush must allocate 0 bytes: {iterm2_allocs:?}"
    );
}

#[test]
fn steady_state_flush_cursor_moves_el_blink_and_osc12_are_zero_alloc() {
    let mut buf = CellBuffer::new(80, 24);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::with_capacity(32 * 1024);

    let paint_sparse_and_el = |buf: &mut CellBuffer, step: u8| {
        let bg = if step % 2 == 0 {
            TermColor::Rgb(15, 23, 42)
        } else {
            TermColor::Reset
        };
        for y in 0..24u16 {
            for x in 0..80u16 {
                buf.curr_mut().fill_cell_bg(x, y, bg);
            }
            // Write short prefix + occasional right-edge cell (`xenl`), leaving blank tails for EL.
            let prefix_len = 6 + u16::from((step.wrapping_add(y as u8)) % 10);
            for x in 0..prefix_len {
                let ch = char::from(b'A' + ((x as u8 + step) % 26));
                buf.curr_mut().set_char(
                    x,
                    y,
                    ch,
                    TermColor::Rgb(226, 232, 240),
                    bg,
                    if y == 0 { CellAttrs::BOLD } else { CellAttrs::NONE },
                );
            }
            if (y + u16::from(step)) % 5 == 0 {
                buf.curr_mut().set_char(
                    79,
                    y,
                    'R',
                    TermColor::Rgb(250, 204, 21),
                    bg,
                    CellAttrs::NONE,
                );
            }
        }
    };

    // Warm 2 frames.
    for step in 0..2u8 {
        paint_sparse_and_el(&mut buf, step);
        out.clear();
        flusher.flush(
            &buf,
            Some(HardwareCursor {
                col: 10,
                row: 2,
                visible: true,
                shape: CursorShape::Bar,
                blink: step % 2 == 0,
                color: Some(ColorRgba::rgb(0x38, 0xbd, 0xf8)),
            }),
            &mut out,
        );
        buf.finish_frame();
    }

    let ((total_bytes, saw_el, saw_osc12, saw_osc112), allocs) = measure_allocs(|| {
        let mut bytes = 0usize;
        let mut el = false;
        let mut osc12 = false;
        let mut osc112 = false;
        for step in 2..14u8 {
            paint_sparse_and_el(&mut buf, step);
            out.clear();
            let hw = HardwareCursor {
                col: u16::from(step * 3) % 80,
                row: u16::from(step) % 24,
                visible: true,
                shape: match step % 3 {
                    0 => CursorShape::Block,
                    1 => CursorShape::Underline,
                    _ => CursorShape::Bar,
                },
                blink: step % 2 == 0,
                color: if step % 3 == 0 {
                    None
                } else {
                    Some(ColorRgba::rgb(step.wrapping_mul(17), 180, 248))
                },
            };
            let dirty = flusher.flush(&buf, Some(hw), &mut out);
            assert!(dirty > 0);
            el |= out.windows(3).any(|w| w == b"\x1b[K");
            osc12 |= out.windows(6).any(|w| w == b"\x1b]12;#");
            osc112 |= out.windows(7).any(|w| w == b"\x1b]112\x1b\\");
            bytes += out.len();
            buf.finish_frame();
        }
        black_box((bytes, el, osc12, osc112))
    });

    assert!(total_bytes > 0);
    assert!(saw_el, "zero-alloc test must exercise EL (\\x1b[K) path");
    assert!(saw_osc12, "zero-alloc test must exercise OSC 12 path");
    assert!(saw_osc112, "zero-alloc test must exercise OSC 112 reset path");
    assert_eq!(
        allocs.allocs, 0,
        "steady-state flush (cursor moves + EL + blink + OSC 12/112) must allocate 0 times: {allocs:?}"
    );
}

#[test]
fn steady_state_terminal_chrome_flush_is_zero_alloc() {
    use nativeview_backend_tui::flush::chrome::{
        write_osc0_title, write_osc7501_status, write_osc7577_resume, write_osc94_indicator,
    };
    use nativeview_backend_tui::{
        Osc94Indicator, ProgramResume, ProgramStatus, ProgramStatusKind,
    };

    let mut buf = CellBuffer::new(40, 8);
    let mut flusher = AnsiFlusher::new(ColorDepth::TrueColor);
    let mut out = Vec::with_capacity(16 * 1024);

    let status_working = ProgramStatus::blocked(Some(ProgramStatusKind::Permission))
        .with_app("nv")
        .with_id("build/core")
        .with_percent(65)
        .with_title("Build")
        .with_message("Approve deployment to staging?");
    let resume = ProgramResume::new(["nv-shell", "--session", "abc123"]).with_dir("/tmp/project");

    // Pre-populate chrome and flush once so steady-state frames have active chrome.
    flusher.chrome_mut().set_title(Some("NativeView TUI".into()));
    flusher.chrome_mut().set_indicator(Some(Osc94Indicator::Normal(40)));
    flusher.chrome_mut().set_status(Some(status_working.clone()));
    flusher.chrome_mut().set_resume(Some(resume.clone()));
    flusher.flush(&buf, None, &mut out);
    buf.commit_present();

    let (bytes, allocs) = measure_allocs(|| {
        let mut total = 0usize;
        for step in 0..16u8 {
            // 1. Unchanged chrome steady-state frame flush (cell diff + active clean chrome).
            buf.curr_mut().set_char(
                u16::from(step % 10),
                0,
                char::from(b'A' + (step % 26)),
                TermColor::Rgb(220, 230, 240),
                TermColor::Reset,
                CellAttrs::NONE,
            );
            out.clear();
            flusher.flush(&buf, None, &mut out);
            total += out.len();
            buf.commit_present();

            // 2. Updating indicator (Copy) + flushing dirty chrome is 0-alloc.
            flusher
                .chrome_mut()
                .set_indicator(Some(Osc94Indicator::Normal((step * 5) % 101)));
            out.clear();
            flusher.flush(&buf, None, &mut out);
            total += out.len();

            // 3. Direct wire encoders (OSC 0, OSC 9;4, OSC 7501 Base64, OSC 7577 SHA-256) are 0-alloc.
            out.clear();
            write_osc0_title(&mut out, Some("NativeView TUI\x07 — Live"));
            write_osc94_indicator(&mut out, Some(Osc94Indicator::Warning(step * 4)));
            write_osc7501_status(&mut out, Some(&status_working));
            write_osc7577_resume(&mut out, "dummy-token-replace-me", 74_877, 1_795_543_200, &resume);
            total += out.len();
        }
        black_box(total)
    });

    assert!(bytes > 0);
    assert_eq!(
        allocs.allocs, 0,
        "steady-state TerminalChrome + OSC 0/9;4/7501/7577 emission must allocate 0 times: {allocs:?}"
    );
}

#[test]
fn ascii_integer_formatting_edge_values_are_exact_and_zero_alloc() {
    use nativeview_backend_tui::flush::chrome::{
        write_osc7577_clear, write_osc94_indicator,
    };
    use nativeview_backend_tui::Osc94Indicator;

    let mut out = Vec::with_capacity(4096);
    let (_, allocs) = measure_allocs(|| {
        for pct in [0u8, 1, 9, 10, 99, 100] {
            out.clear();
            write_osc94_indicator(&mut out, Some(Osc94Indicator::Normal(pct)));
            let expected = match pct {
                0 => b"\x1b]9;4;1;0\x1b\\".as_slice(),
                1 => b"\x1b]9;4;1;1\x1b\\",
                9 => b"\x1b]9;4;1;9\x1b\\",
                10 => b"\x1b]9;4;1;10\x1b\\",
                99 => b"\x1b]9;4;1;99\x1b\\",
                _ => b"\x1b]9;4;1;100\x1b\\",
            };
            assert_eq!(out.as_slice(), expected);
        }

        for &(pid, ts, prefix) in &[
            (1u32, 1u64, b"\x1b]7577;pid=1:time=1:clear=1:mac=".as_slice()),
            (9, 10, b"\x1b]7577;pid=9:time=10:clear=1:mac="),
            (65_535, 999_999, b"\x1b]7577;pid=65535:time=999999:clear=1:mac="),
            (
                u32::MAX,
                u64::MAX,
                b"\x1b]7577;pid=4294967295:time=18446744073709551615:clear=1:mac=",
            ),
        ] {
            out.clear();
            assert!(write_osc7577_clear(&mut out, "tok", pid, ts));
            assert!(out.starts_with(prefix));
            assert_eq!(out.last(), Some(&0x07));
        }
        black_box(out.len())
    });
    assert_eq!(
        allocs.allocs, 0,
        "OSC 9;4 and OSC 7577 integer ASCII formatting must allocate 0 times: {allocs:?}"
    );
}
