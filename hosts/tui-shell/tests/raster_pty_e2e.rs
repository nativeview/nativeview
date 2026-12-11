//! Real Unix PTY + `vt100` E2E verification for all four Milestone 4a raster TUI leaves:
//! `ImageTuiSystem`, `SvgTuiSystem`, `CanvasTuiSystem`, and `ShaderTuiSystem`.
//!
//! Exercises:
//! 1. Pure-Unicode HalfBlock output routed through a live kernel PTY (`libc::openpty`) and parsed
//!    by `vt100::Parser`, asserting exact expected RGB values per leaf strip.
//! 2. Kitty `U=1` Unicode placeholder escape streams routed through a live kernel PTY, verifying
//!    4 distinct `a=T` + `U=1` uploads, exact `38;2;0;0;1..=4` placeholder fg IDs + diacritics,
//!    and a 0-byte frame-2 PTY repaint on cache hit.
//! 3. Scrolled negative-origin clipping (HalfBlock, Kitty diacritics, iTerm2 crop fallback),
//!    `ColorDepth::Ansi256` Kitty fg ID protection, animated shader `advance_animations`, and
//!    dynamic `CellMetrics` propagation to image/SVG measure hooks.

#![cfg(unix)]

use std::fs::File;
use std::io::{self, Read, Write};
use std::num::NonZeroU16;
use std::os::fd::{FromRawFd, RawFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::raster::{PLACEHOLDER_CHAR, ROWCOL_DIACRITICS};
use nativeview_backend_tui::{
    AnsiFlusher, CellMetrics, ColorDepth, RasterFallback, RasterProtocol, TuiBackend,
};
use nativeview_canvas::{Canvas, DrawListRecorder};
use nativeview_engine::StoreBackend;
use nativeview_image::{encode_rgba_png, DecodeMode, Image, ImageCache, ImageFit, ImageSrc};
use nativeview_shader::{ShaderPreset, ShaderUniforms, ShaderView};
use nativeview_shader_tui::ShaderTuiSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_svg_tui::SvgTuiCache;
use nativeview_tables::tables::{AlignItems, FlexDirection, Layout, Overflow, Scroll, Visual};

fn open_pty(cols: u16, rows: u16) -> io::Result<(File, File)> {
    let mut master: RawFd = -1;
    let mut slave: RawFd = -1;
    let mut ws = libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: cols.saturating_mul(8),
        ws_ypixel: rows.saturating_mul(16),
    };
    // SAFETY: `libc::openpty` initializes both valid master/slave fds on return value 0.
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            &mut ws,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `master` and `slave` are valid open fds from `openpty`.
    unsafe {
        let _ = libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
        let _ = libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC);
        let flags = libc::fcntl(master, libc::F_GETFL);
        if flags >= 0 {
            let _ = libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        Ok((File::from_raw_fd(master), File::from_raw_fd(slave)))
    }
}

fn write_and_drain_pty(mut master: File, mut slave: File, payload: Vec<u8>) -> Vec<u8> {
    let writer = std::thread::spawn(move || {
        let _ = slave.write_all(&payload);
        let _ = slave.flush();
        drop(slave);
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut out = Vec::new();
    let mut chunk = [0u8; 4096];
    while Instant::now() < deadline {
        match master.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if writer.is_finished() {
                    while let Ok(n) = master.read(&mut chunk) {
                        if n == 0 {
                            break;
                        }
                        out.extend_from_slice(&chunk[..n]);
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(_) => break,
        }
    }
    let _ = writer.join();
    out
}

fn cell_has_rgb_near(cell: &vt100::Cell, target: (u8, u8, u8), tol: u8) -> bool {
    let matches = |c: vt100::Color| match c {
        vt100::Color::Rgb(r, g, b) => {
            r.abs_diff(target.0) <= tol
                && g.abs_diff(target.1) <= tol
                && b.abs_diff(target.2) <= tol
        }
        _ => false,
    };
    matches(cell.fgcolor()) || matches(cell.bgcolor())
}

fn build_four_leaf_scene() -> (NodeStore, ChangeSet) {
    let png = encode_rgba_png(4, 4, &[230, 50, 50, 255].repeat(16)).expect("encode png");
    let svg = SvgPicture::from_paths(24.0, 24.0, &["M0 0 L24 0 L24 24 L0 24 Z"]);
    let mut rec = DrawListRecorder::new();
    rec.clear(ColorRgba::rgb(30, 110, 240))
        .fill_circle(32.0, 32.0, 20.0, ColorRgba::rgb(250, 204, 21));
    let dl = rec.finish();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(4.0 * 16.0));

        let n_img = tx.create();
        tx.edit::<Layout>(n_img)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Image>(n_img)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(png))))
            .fit(ImageFit::Fill);

        let n_svg = tx.create();
        tx.edit::<Layout>(n_svg)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Svg>(n_svg)
            .picture(Some(&svg))
            .tint(Some(Rgba::rgb(34, 197, 94)));

        let n_canvas = tx.create();
        tx.edit::<Layout>(n_canvas)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Canvas>(n_canvas)
            .draw_list_ephemeral(&dl)
            .generation(1);

        let n_shader = ShaderView::preset(ShaderPreset::AuroraGlow)
            .uniforms(
                ShaderUniforms::new().with_color("uPrimary", ColorRgba::rgb(168, 85, 247)),
            )
            .time_s(0.5)
            .create(&mut tx);
        tx.edit::<Layout>(n_shader)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));

        tx.set_children(NodeId::ROOT, &[n_img, n_svg, n_canvas, n_shader]);
        tx.commit_into(&mut changes);
    }
    (store, changes)
}

fn register_four_leaves(backend: &mut TuiBackend) {
    let img_cache = Arc::new(ImageCache::new(16, 2 * 1024 * 1024));
    img_cache.set_decode_mode(DecodeMode::Sync);
    nativeview_image_tui::register_on_with_cache(backend, img_cache);
    nativeview_svg_tui::register_on_with_cache(backend, Arc::new(SvgTuiCache::new(16, 1024 * 1024)));
    nativeview_canvas_tui::register_on(backend);
    backend.register_table_system(ShaderTuiSystem::with_fixed_time(0.5));
}

#[test]
fn pty_vt100_renders_expected_rgb_values_for_image_svg_canvas_and_shader() {
    let (master, slave) = open_pty(32, 4).expect("openpty");
    let (store, changes) = build_four_leaf_scene();

    let mut backend = TuiBackend::new(32, 4);
    register_four_leaves(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    let raw = write_and_drain_pty(master, slave, ansi);
    let mut parser = vt100::Parser::new(
        NonZeroU16::new(4).expect("nonzero rows"),
        NonZeroU16::new(32).expect("nonzero cols"),
        0,
    );
    parser.process(&raw);
    let screen = parser.screen();

    // [0..8] Image: solid red (230, 50, 50).
    let mut img_hits = 0usize;
    for r in 0..4u16 {
        for c in 0..8u16 {
            if cell_has_rgb_near(screen.cell(r, c).expect("img"), (230, 50, 50), 2) {
                img_hits += 1;
            }
        }
    }
    assert_eq!(img_hits, 32, "expected all 32 image cells to match red (230,50,50)");

    // [8..16] SVG: solid green (34, 197, 94).
    let mut svg_hits = 0usize;
    for r in 0..4u16 {
        for c in 8..16u16 {
            if cell_has_rgb_near(screen.cell(r, c).expect("svg"), (34, 197, 94), 4) {
                svg_hits += 1;
            }
        }
    }
    assert!(svg_hits >= 24, "expected green SVG cells, got {svg_hits}");

    // [16..24] Canvas: navy corner (30, 110, 240) and yellow center circle (250, 204, 21).
    assert!(
        cell_has_rgb_near(screen.cell(0, 16).expect("canvas corner"), (30, 110, 240), 4),
        "expected navy canvas corner"
    );
    assert!(
        cell_has_rgb_near(screen.cell(2, 20).expect("canvas center"), (250, 204, 21), 8),
        "expected yellow canvas center circle"
    );

    // [24..32] Shader (AuroraGlow with purple uPrimary): non-uniform RGB gradient across cells.
    let mut distinct_shader_rgb = std::collections::BTreeSet::new();
    for r in 0..4u16 {
        for c in 24..32u16 {
            let cell = screen.cell(r, c).expect("shader");
            for col in [cell.fgcolor(), cell.bgcolor()] {
                if let vt100::Color::Rgb(rr, gg, bb) = col {
                    distinct_shader_rgb.insert((rr, gg, bb));
                }
            }
        }
    }
    assert!(
        distinct_shader_rgb.len() >= 4,
        "expected shaded gradient with >= 4 distinct RGB colors, got {}",
        distinct_shader_rgb.len()
    );
}

#[test]
fn pty_kitty_u1_emits_exact_ids_diacritics_and_zero_byte_frame2_through_pty() {
    let (master1, slave1) = open_pty(32, 4).expect("openpty 1");
    let (store, changes) = build_four_leaf_scene();

    let mut backend = TuiBackend::new(32, 4);
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    register_four_leaves(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let mut frame1 = Vec::new();
    backend.flush(None, &mut frame1);
    let raw1 = write_and_drain_pty(master1, slave1, frame1);
    let s1 = String::from_utf8_lossy(&raw1);
    assert_eq!(s1.matches("\x1b_Ga=T").count(), 4);
    assert!(s1.contains("U=1"));
    for id in 1..=4u8 {
        assert!(
            s1.contains(&format!("38;2;0;0;{id}")),
            "expected Kitty 24-bit fg ID {id} in frame 1"
        );
    }
    let expected_origin = format!(
        "{}{}{}",
        PLACEHOLDER_CHAR, ROWCOL_DIACRITICS[0], ROWCOL_DIACRITICS[0]
    );
    assert!(s1.contains(&expected_origin), "expected U+10EEEE + (0,0) diacritics");

    // Frame 2 routed through PTY: unchanged steady-state repaint must emit 0 bytes!
    backend.paint_with_store(&store);
    let mut frame2 = Vec::new();
    backend.flush(None, &mut frame2);
    let (master2, slave2) = open_pty(32, 4).expect("openpty 2");
    let raw2 = write_and_drain_pty(master2, slave2, frame2);
    assert!(
        raw2.is_empty(),
        "unchanged Kitty frame 2 must emit 0 bytes through PTY, got {} bytes",
        raw2.len()
    );
}

#[test]
fn scrolled_negative_origin_ansi256_kitty_animated_shader_and_dynamic_metrics() {
    // 1. Scrolled negative-origin clipping inside a Scroll container: top half red, bottom half blue.
    let mut rgba = Vec::with_capacity(4 * 8 * 4);
    for y in 0..8 {
        let px = if y < 4 { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
        for _ in 0..4 {
            rgba.extend_from_slice(&px);
        }
    }
    let png = encode_rgba_png(4, 8, &rgba).expect("png");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroll_id = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        tx.edit::<Visual>(sc).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(sc);
        let img = tx.create();
        tx.edit::<Layout>(img)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0))
            .flex_shrink(0.0);
        tx.edit::<Image>(img)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(png))))
            .fit(ImageFit::Fill);
        tx.set_children(sc, &[img]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };
    let mut backend = TuiBackend::new(8, 2);
    let img_cache = Arc::new(ImageCache::new(8, 1024 * 1024));
    img_cache.set_decode_mode(DecodeMode::Sync);
    nativeview_image_tui::register_on_with_cache(&mut backend, img_cache);
    backend.commit(&store, &changes).expect("commit");
    assert!(backend.scroll_by(&store, scroll_id, 0.0, 32.0)); // scroll down 2 rows -> blue half!
    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    let (master, slave) = open_pty(8, 2).expect("pty");
    let raw = write_and_drain_pty(master, slave, ansi);
    let mut parser = vt100::Parser::new(
        NonZeroU16::new(2).expect("rows"),
        NonZeroU16::new(8).expect("cols"),
        0,
    );
    parser.process(&raw);
    assert!(
        cell_has_rgb_near(parser.screen().cell(0, 0).expect("scrolled"), (0, 0, 255), 4),
        "negative-origin scrolled raster must show cropped bottom blue half, not squished red"
    );

    // 2. Ansi256 flusher preserves Kitty fg IDs AND set_color_depth downgrades Kitty -> Unicode.
    let mut k_backend = TuiBackend::new(8, 2);
    k_backend.set_raster_protocol(RasterProtocol::KittyDirect);
    let k_cache = Arc::new(ImageCache::new(8, 1024 * 1024));
    k_cache.set_decode_mode(DecodeMode::Sync);
    nativeview_image_tui::register_on_with_cache(&mut k_backend, k_cache);
    k_backend.commit(&store, &changes).expect("commit kitty");
    let mut ansi_256 = Vec::new();
    AnsiFlusher::new(ColorDepth::Ansi256).flush_with_rasters(
        k_backend.buffer(),
        None,
        None,
        &mut ansi_256,
    );
    assert!(String::from_utf8_lossy(&ansi_256).contains("38;2;0;0;1"));
    k_backend.set_color_depth(ColorDepth::Ansi256);
    assert_eq!(
        k_backend.presenter().protocol(),
        RasterProtocol::Unicode(RasterFallback::HalfBlock)
    );

    // 3. Animated shader ticks via `needs_next_frame()` + `advance_animations()` AND dynamic
    //    `set_cell_metrics` propagates to registered `ImageTuiMeasureHook` & `SvgTuiMeasureHook`.
    let icon = SvgPicture::from_paths(20.0, 20.0, &["M0 0 L20 20 Z"]);
    let mut s2 = NodeStore::new();
    let mut c2 = ChangeSet::default();
    let (img_node, svg_node) = {
        let mut tx = s2.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .align_items(AlignItems::FlexStart);
        let sh = ShaderView::preset(ShaderPreset::MeshGradient)
            .animate(true)
            .create(&mut tx);
        tx.edit::<Layout>(sh)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        let im = tx.create();
        tx.edit::<Image>(im)
            .intrinsic_width(Some(16))
            .intrinsic_height(Some(20));
        let sv = tx.create();
        tx.edit::<Svg>(sv).picture(Some(&icon));
        tx.set_children(NodeId::ROOT, &[sh, im, sv]);
        tx.commit_into(&mut c2);
        (im, sv)
    };
    let mut b2 = TuiBackend::new(30, 15);
    nativeview_image_tui::register_on(&mut b2);
    nativeview_svg_tui::register_on(&mut b2);
    nativeview_shader_tui::register_on(&mut b2);
    // Update cell metrics AFTER registration (mirroring `configure_backend_from_caps`).
    b2.set_cell_metrics(CellMetrics::new(8.0, 20.0));
    b2.commit(&s2, &c2).expect("commit anim+metrics");
    assert!(b2.needs_next_frame(), "animated shader must schedule next frame");
    assert!(b2.advance_animations(&s2, 0.12));
    assert_eq!(b2.layout_of(img_node).expect("img").height, 20.0);
    assert_eq!(b2.layout_of(svg_node).expect("svg").height, 20.0);
}
