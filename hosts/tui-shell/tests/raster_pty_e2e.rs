//! Real Unix PTY + `vt100` E2E verification for all four Milestone 4a raster TUI leaves:
//! `ImageTuiSystem`, `SvgTuiSystem`, `CanvasTuiSystem`, and `ShaderTuiSystem`.
//!
//! Exercises both:
//! 1. Pure-Unicode HalfBlock output routed through a live kernel PTY (`libc::openpty`) and parsed
//!    by `vt100::Parser` into verified RGB terminal cells across all 4 leaves.
//! 2. Kitty `U=1` Unicode placeholder escape streams routed through a live kernel PTY, verifying
//!    4 distinct `a=T` + `U=1` uploads, `U+10EEEE` placeholder cells, and upload-cache hits with
//!    zero redundant transmissions on steady-state repaints.

#![cfg(unix)]

use std::fs::File;
use std::io::{self, Read, Write};
use std::num::NonZeroU16;
use std::os::fd::{FromRawFd, RawFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{RasterProtocol, TuiBackend};
use nativeview_canvas::{Canvas, DrawListRecorder};
use nativeview_engine::StoreBackend;
use nativeview_image::{encode_rgba_png, DecodeMode, Image, ImageCache, ImageFit, ImageSrc};
use nativeview_shader::{ShaderPreset, ShaderUniforms, ShaderView};
use nativeview_shader_tui::ShaderTuiSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_svg_tui::SvgTuiCache;
use nativeview_tables::tables::{FlexDirection, Layout};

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
                    // One final non-blocking drain after writer closes slave.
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
fn pty_vt100_renders_image_svg_canvas_and_shader_in_half_block_mode() {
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

    // Every leaf occupies an 8-column strip: [0..8]=Image, [8..16]=Svg, [16..24]=Canvas, [24..32]=Shader.
    for (name, col_start) in [
        ("image", 0u16),
        ("svg", 8u16),
        ("canvas", 16u16),
        ("shader", 24u16),
    ] {
        let mut rgb_cells = 0usize;
        for r in 0..4u16 {
            for c in col_start..(col_start + 8) {
                let cell = screen.cell(r, c).expect("vt100 cell");
                if matches!(cell.fgcolor(), vt100::Color::Rgb(_, _, _))
                    || matches!(cell.bgcolor(), vt100::Color::Rgb(_, _, _))
                {
                    rgb_cells += 1;
                }
            }
        }
        assert!(
            rgb_cells >= 16,
            "expected RGB rendered half-block cells for {name} strip, got {rgb_cells}"
        );
    }
}

#[test]
fn pty_kitty_u1_emits_uploads_placeholders_and_hits_cache_on_repaint() {
    let (master, slave) = open_pty(32, 4).expect("openpty");
    let (store, changes) = build_four_leaf_scene();

    let mut backend = TuiBackend::new(32, 4);
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    register_four_leaves(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let mut frame1 = Vec::new();
    backend.flush(None, &mut frame1);
    let raw1 = write_and_drain_pty(master, slave, frame1);
    let s1 = String::from_utf8_lossy(&raw1);
    let upload_count = s1.matches("\x1b_Ga=T").count();
    assert_eq!(
        upload_count, 4,
        "expected 4 Kitty a=T uploads (image, svg, canvas, shader), got {upload_count}"
    );
    assert!(s1.contains("U=1"), "expected Kitty U=1 placeholder protocol");
    assert!(
        s1.contains('\u{10EEEE}'),
        "expected U+10EEEE Unicode placeholder cells"
    );

    // Steady-state repaint must hit the content-hash cache and emit zero new Kitty uploads.
    backend.paint_with_store(&store);
    let mut frame2 = Vec::new();
    backend.flush(None, &mut frame2);
    let s2 = String::from_utf8_lossy(&frame2);
    assert!(
        !s2.contains("\x1b_Ga=T"),
        "unchanged frame must hit Kitty upload cache without re-transmitting"
    );
}
