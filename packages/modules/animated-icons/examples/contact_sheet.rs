//! Skia optical review contact-sheet renderer for `NVAP` v1 `.nvapack` animated icons.
//!
//! Renders a multi-frame × multi-size × light/dark contact sheet PNG using `nativeview-lottie-skia`
//! and `CpuSkiaSurface`:
//!
//! ```bash
//! cargo run -p nativeview-animated-icons --example contact_sheet -- \
//!   assets/animated-icons/signature.nvapack heart --out /tmp/heart-sheet.png \
//!   --frames 0,10,20,30,45,60 --sizes 24,32,48,192 --theme both
//! ```

use std::path::PathBuf;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_animated_icons::AnimatedIconPack;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_lottie::{LottieAsset, LottieSpec};
use nativeview_lottie_skia::LottieSkiaSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Layout, Typography};

fn render_cell(asset: &LottieAsset, frame: f32, size: u32, dark: bool) -> PixelBuffer {
    let sys = LottieSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(sys);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: size as f32,
            height: size as f32,
            scale_factor: 1.0,
        },
    );
    let hdr = asset.header();
    let span = (hdr.out_frame - hdr.in_frame).max(1e-4);
    let progress = ((frame - hdr.in_frame) / span).clamp(0.0, 1.0);
    let bg = if dark {
        ColorRgba::rgb(18, 18, 22)
    } else {
        ColorRgba::rgb(255, 255, 255)
    };
    let fg = if dark {
        ColorRgba::rgb(244, 244, 248)
    } else {
        ColorRgba::rgb(24, 24, 28)
    };

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(size as f32))
            .height(Length::points(size as f32));
        let node = tx.create();
        tx.edit::<Layout>(node)
            .width(Length::points(size as f32))
            .height(Length::points(size as f32));
        tx.edit::<Typography>(node).color(Rgba::from(fg));
        LottieSpec::new(asset.clone())
            .progress(Some(progress))
            .inherit_text_color(true)
            .apply_to(&mut tx, node);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit");
    let mut surface = CpuSkiaSurface::new_with_scale(size, size, 1.0).expect("cpu skia surface");
    let mut buf = PixelBuffer::new(size, size);
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, bg, Some((&store, reg)))
        .expect("paint");
    surface.copy_to_pixel_buffer(&mut buf).expect("read pixels");
    buf
}

fn main() {
    register_core_tables();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!(
            "usage: contact_sheet <pack.nvapack> <name> --out <sheet.png> \
             [--frames 0,10,20,30,45,60] [--sizes 24,32,48,192] [--theme light|dark|both]"
        );
        std::process::exit(2);
    }
    let pack_path = PathBuf::from(&args[0]);
    let icon_name = &args[1];
    let mut out_path = PathBuf::from("contact-sheet.png");
    let mut frames: Vec<f32> = vec![0.0, 10.0, 20.0, 30.0, 45.0, 60.0];
    let mut sizes: Vec<u32> = vec![24, 32, 48, 192];
    let mut theme_mode = "both".to_owned();

    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--out" | "-o" if i + 1 < args.len() => {
                out_path = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--frames" if i + 1 < args.len() => {
                frames = args[i + 1]
                    .split(',')
                    .filter_map(|s| s.trim().parse::<f32>().ok())
                    .collect();
                i += 2;
            }
            "--sizes" if i + 1 < args.len() => {
                sizes = args[i + 1]
                    .split(',')
                    .filter_map(|s| s.trim().parse::<u32>().ok())
                    .filter(|&s| s > 0 && s <= 1024)
                    .collect();
                i += 2;
            }
            "--theme" if i + 1 < args.len() => {
                theme_mode = args[i + 1].clone();
                i += 2;
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }

    let bytes = std::fs::read(&pack_path).expect("read nvapack");
    let pack = AnimatedIconPack::parse(&bytes).expect("parse nvapack");
    let resolved = pack
        .get(icon_name)
        .or_else(|| pack.get_name(icon_name))
        .expect("icon not found in pack");

    let themes: Vec<bool> = match theme_mode.as_str() {
        "light" => vec![false],
        "dark" => vec![true],
        _ => vec![false, true],
    };

    let pad = 12u32;
    let max_size = sizes.iter().copied().max().unwrap_or(64);
    let cols = frames.len().max(1) as u32;
    let total_w = pad + cols * (max_size + pad);
    let row_h_sum: u32 = sizes.iter().map(|&s| s + pad).sum();
    let total_h = pad + (themes.len() as u32) * (row_h_sum + pad);

    let mut canvas = vec![235u8; (total_w * total_h * 4) as usize];
    for px in canvas.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }

    let mut y_cursor = pad;
    for &dark in &themes {
        for &sz in &sizes {
            let mut x_cursor = pad;
            for &frame in &frames {
                let buf = render_cell(&resolved.asset, frame, sz, dark);
                let x_off = x_cursor + (max_size - sz) / 2;
                for row in 0..sz {
                    for col in 0..sz {
                        if let Some((r, g, b)) = buf.get_rgb(col, row) {
                            let dst = (((y_cursor + row) * total_w + (x_off + col)) * 4) as usize;
                            canvas[dst] = r;
                            canvas[dst + 1] = g;
                            canvas[dst + 2] = b;
                            canvas[dst + 3] = 255;
                        }
                    }
                }
                x_cursor += max_size + pad;
            }
            y_cursor += sz + pad;
        }
        y_cursor += pad;
    }

    let png = encode_rgba_png(total_w, total_h, &canvas);
    std::fs::write(&out_path, png).expect("write contact sheet PNG");
    println!(
        "rendered Skia contact sheet ({total_w}x{total_h}) -> {}",
        out_path.display()
    );
}

/// Minimal uncompressed-deflate PNG encoder (0 extra deps) for the example binary.
fn encode_rgba_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w * 4 + 1) as usize * h as usize);
    for row in 0..h as usize {
        raw.push(0); // filter = None
        let start = row * (w as usize) * 4;
        raw.extend_from_slice(&rgba[start..start + (w as usize) * 4]);
    }
    let zlib = zlib_store(&raw);
    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    write_png_chunk(&mut out, b"IDAT", &zlib);
    write_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 16);
    out.extend_from_slice(&[0x78, 0x01]);
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    let mut chunks = data.chunks(65535).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(chunk) = chunks.next() {
        let last = u8::from(chunks.peek().is_none());
        let len = chunk.len() as u16;
        out.push(last);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());
    out
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    let mut crc = 0xFFFF_FFFFu32;
    for &b in kind.iter().chain(payload.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}
