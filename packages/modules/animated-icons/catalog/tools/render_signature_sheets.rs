//! Optical & structural verifier for the 48-icon Multicolor Signature Animated Icon Pack.
//!
//! Validates every JSON file with `nativeview_lottie::LottieAsset::from_json`, checks slots,
//! markers, word integrity, optical edge clipping, and renders 4 PNG contact sheets (12 icons
//! each, Light `#FFFFFF` + Dark `#0F172A`, 5 key frames at 64x64 + 24x24 legibility strip) via
//! `nativeview_lottie_skia` (`CpuSkiaSurface`) into `/tmp/signature_sheets/`.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_lottie::{validate_lottie_words, LottieAsset, LottieSpec};
use nativeview_lottie_skia::LottieSkiaSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, Layout};
use skia_safe::{surfaces, Color, Color4f, EncodedImageFormat, Paint, PaintStyle, Rect};

const ICON_ORDER: &[(&str, bool)] = &[
    // Sheet 1 (1..12): Social (10) + first 2 Nav
    ("chat-bubble", false),
    ("repost", false),
    ("heart", true),
    ("analytics", false),
    ("bookmark", true),
    ("send", false),
    ("thumbs-up", false),
    ("flame", false),
    ("sparkles", false),
    ("share", false),
    ("home", true),
    ("chats", true),
    // Sheet 2 (13..24): Remaining Nav (10) + first 2 Controls
    ("search", true),
    ("bell", true),
    ("explore", true),
    ("folder", true),
    ("profile", true),
    ("settings", true),
    ("inbox", true),
    ("calendar", true),
    ("bolt", true),
    ("apps", true),
    ("check-circle", false),
    ("alert-circle", false),
    // Sheet 3 (25..36): Controls (12)
    ("lock", true),
    ("mic-off", true),
    ("bell-off", true),
    ("eye-off", true),
    ("wifi-off", true),
    ("volume", true),
    ("play-pause", true),
    ("sun-moon", true),
    ("copy", false),
    ("download", false),
    ("upload", false),
    ("trash", true),
    // Sheet 4 (37..48): Remaining Controls (2) + Productivity/Media (10)
    ("pin", true),
    ("sliders", true),
    ("refresh", false),
    ("link", false),
    ("shield-check", false),
    ("clock", false),
    ("tag", false),
    ("mail", false),
    ("camera", false),
    ("music", false),
    ("palette", false),
    ("terminal", false),
];

const LIGHT_BG: ColorRgba = ColorRgba::rgb(255, 255, 255);
const DARK_BG: ColorRgba = ColorRgba::rgb(15, 23, 42); // #0F172A

struct Renderer {
    backend: SkiaBackend,
    surf64: CpuSkiaSurface,
    surf24: CpuSkiaSurface,
}

impl Renderer {
    fn new() -> Self {
        register_core_tables();
        let mut backend = SkiaBackend::new();
        backend.register_table_system(LottieSkiaSystem::new());
        Self {
            backend,
            surf64: CpuSkiaSurface::new_with_scale(64, 64, 1.0).expect("cpu surface 64"),
            surf24: CpuSkiaSurface::new_with_scale(24, 24, 1.0).expect("cpu surface 24"),
        }
    }

    fn render(&mut self, asset: &LottieAsset, size: u32, progress: f32, bg: ColorRgba) -> PixelBuffer {
        self.backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: size as f32,
                height: size as f32,
                scale_factor: 1.0,
            },
        );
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
            LottieSpec::new(asset.clone())
                .marker(asset, "action")
                .progress(Some(progress))
                .apply_to(&mut tx, node);
            tx.set_children(NodeId::ROOT, &[node]);
            tx.commit_into(&mut changes);
        }
        self.backend.commit(&store, &changes).expect("commit");
        let mut buf = PixelBuffer::new(size, size);
        let (scene, reg) = self.backend.scene_paint_parts();
        let surface = if size == 64 {
            &mut self.surf64
        } else {
            &mut self.surf24
        };
        surface
            .render_scene_cached_with_plugins(scene, 1.0, bg, Some((&store, reg)))
            .expect("render");
        surface.copy_to_pixel_buffer(&mut buf).expect("readback");
        buf
    }
}

fn check_frame_metrics(buf: &PixelBuffer, bg: ColorRgba) -> (usize, usize) {
    let w = buf.width();
    let h = buf.height();
    let mut painted = 0usize;
    let mut edge_hits = 0usize;
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = buf.get_rgb(x, y).unwrap_or((bg.r, bg.g, bg.b));
            let diff = (i32::from(r) - i32::from(bg.r)).abs()
                + (i32::from(g) - i32::from(bg.g)).abs()
                + (i32::from(b) - i32::from(bg.b)).abs();
            if diff > 18 {
                painted += 1;
                if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                    edge_hits += 1;
                }
            }
        }
    }
    (painted, edge_hits)
}

fn blit_buffer(
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    ox: usize,
    oy: usize,
    src: &PixelBuffer,
) {
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    for y in 0..sh {
        let dy = oy + y;
        if dy >= dst_h {
            continue;
        }
        for x in 0..sw {
            let dx = ox + x;
            if dx >= dst_w {
                continue;
            }
            let (r, g, b) = src.get_rgb(x as u32, y as u32).unwrap_or((0, 0, 0));
            let i = (dy * dst_w + dx) * 4;
            dst[i] = r;
            dst[i + 1] = g;
            dst[i + 2] = b;
            dst[i + 3] = 255;
        }
    }
}

fn fill_rect(
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    rgb: (u8, u8, u8),
) {
    for y in y0..(y0 + h).min(dst_h) {
        for x in x0..(x0 + w).min(dst_w) {
            let i = (y * dst_w + x) * 4;
            dst[i] = rgb.0;
            dst[i + 1] = rgb.1;
            dst[i + 2] = rgb.2;
            dst[i + 3] = 255;
        }
    }
}

fn stroke_rect(
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    rgb: (u8, u8, u8),
) {
    fill_rect(dst, dst_w, dst_h, x0, y0, w, 1, rgb);
    fill_rect(dst, dst_w, dst_h, x0, y0 + h.saturating_sub(1), w, 1, rgb);
    fill_rect(dst, dst_w, dst_h, x0, y0, 1, h, rgb);
    fill_rect(dst, dst_w, dst_h, x0 + w.saturating_sub(1), y0, 1, h, rgb);
}

fn glyph_3x5(c: char) -> [u8; 5] {
    match c.to_ascii_uppercase() {
        'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
        'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
        'C' => [0b011, 0b100, 0b100, 0b100, 0b011],
        'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
        'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        'G' => [0b011, 0b100, 0b101, 0b101, 0b011],
        'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
        'J' => [0b001, 0b001, 0b001, 0b101, 0b010],
        'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
        'M' => [0b101, 0b111, 0b111, 0b101, 0b101],
        'N' => [0b110, 0b101, 0b101, 0b101, 0b101],
        'O' => [0b010, 0b101, 0b101, 0b101, 0b010],
        'P' => [0b110, 0b101, 0b110, 0b100, 0b100],
        'Q' => [0b010, 0b101, 0b101, 0b111, 0b011],
        'R' => [0b110, 0b101, 0b110, 0b101, 0b101],
        'S' => [0b011, 0b100, 0b010, 0b001, 0b110],
        'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
        'U' => [0b101, 0b101, 0b101, 0b101, 0b111],
        'V' => [0b101, 0b101, 0b101, 0b101, 0b010],
        'W' => [0b101, 0b101, 0b111, 0b111, 0b101],
        'X' => [0b101, 0b101, 0b010, 0b101, 0b101],
        'Y' => [0b101, 0b101, 0b010, 0b010, 0b010],
        'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b110, 0b001, 0b010, 0b100, 0b111],
        '3' => [0b110, 0b001, 0b010, 0b001, 0b110],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b110, 0b001, 0b110],
        '6' => [0b011, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b110],
        '-' => [0b000, 0b000, 0b111, 0b000, 0b000],
        '%' => [0b101, 0b001, 0b010, 0b100, 0b101],
        '#' => [0b101, 0b111, 0b101, 0b111, 0b101],
        _ => [0b000, 0b000, 0b000, 0b000, 0b000],
    }
}

fn draw_text(
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    x0: usize,
    y0: usize,
    text: &str,
    scale: usize,
    rgb: (u8, u8, u8),
) {
    let mut cx = x0;
    for ch in text.chars() {
        let g = glyph_3x5(ch);
        for (ry, row) in g.iter().enumerate() {
            for rx in 0..3 {
                if (row & (1 << (2 - rx))) != 0 {
                    fill_rect(dst, dst_w, dst_h, cx + rx * scale, y0 + ry * scale, scale, scale, rgb);
                }
            }
        }
        cx += 4 * scale;
    }
}

fn save_rgba_png(path: &Path, w: i32, h: i32, rgba: &[u8]) {
    let mut surface = surfaces::raster_n32_premul((w, h)).expect("skia png surface");
    let info = skia_safe::ImageInfo::new(
        (w, h),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Opaque,
        None,
    );
    let img = skia_safe::images::raster_from_data(
        &info,
        skia_safe::Data::new_copy(rgba),
        (w as usize) * 4,
    )
    .expect("image from rgba");
    let mut paint = Paint::new(Color4f::from(Color::WHITE), None);
    paint.set_style(PaintStyle::Fill);
    surface.canvas().draw_image(&img, (0.0, 0.0), Some(&paint));
    let _ = Rect::from_wh(w as f32, h as f32);
    let data = surface
        .image_snapshot()
        .encode(None, EncodedImageFormat::PNG, None)
        .expect("encode png");
    fs::write(path, data.as_bytes()).expect("write png");
}

fn main() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(4)
        .expect("repo root")
        .to_path_buf();
    let sig_dir = repo_root.join("packages/modules/animated-icons/catalog/signature");
    let out_dir = PathBuf::from("/tmp/signature_sheets");
    fs::create_dir_all(&out_dir).expect("create /tmp/signature_sheets");

    assert_eq!(ICON_ORDER.len(), 48);

    let mut assets: Vec<(&str, bool, LottieAsset)> = Vec::with_capacity(48);
    for &(name, stateful) in ICON_ORDER {
        let path = sig_dir.join(format!("{name}.json"));
        let raw = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let asset = LottieAsset::from_json(&raw)
            .unwrap_or_else(|e| panic!("parse {name}.json failed: {e}"));
        assert!(
            validate_lottie_words(asset.as_words()),
            "{name}: validate_lottie_words failed"
        );
        let hdr = asset.header();
        assert!(
            hdr.slot_count >= 4,
            "{name}: expected >= 4 slots, got {}",
            hdr.slot_count
        );
        for req_slot in ["color.primary", "color.secondary", "color.accent", "color.surface"] {
            assert!(asset.slot(req_slot).is_some(), "{name}: missing slot {req_slot}");
        }
        assert!(asset.marker("rest").is_some(), "{name}: missing rest marker");
        assert!(asset.marker("action").is_some(), "{name}: missing action marker");
        if stateful {
            for m in ["active", "select", "deselect"] {
                assert!(asset.marker(m).is_some(), "{name}: missing stateful marker {m}");
            }
        }
        assets.push((name, stateful, asset));
    }
    println!("PASS: All 48 signature JSON files parsed, validated, and verified for slots & markers!");

    let mut renderer = Renderer::new();
    let progresses = [0.0f32, 0.25, 0.50, 0.75, 1.0];

    let label_w = 112usize;
    let tile = 64usize;
    let gap = 6usize;
    let mini_w = 34usize;
    let panel_w = 5 * (tile + gap) + mini_w + 10;
    let sheet_w = label_w + panel_w * 2 + 12;
    let header_h = 30usize;
    let row_h = 74usize;
    let sheet_h = header_h + 12 * row_h + 8;

    let mut total_clip_warnings = 0usize;
    let mut total_empty_errors = 0usize;

    for sheet_idx in 0..4 {
        let mut rgba = vec![245u8; sheet_w * sheet_h * 4];
        fill_rect(&mut rgba, sheet_w, sheet_h, 0, 0, sheet_w, sheet_h, (241, 245, 249));
        // Panel backgrounds
        let light_x = label_w;
        let dark_x = label_w + panel_w + 6;
        fill_rect(&mut rgba, sheet_w, sheet_h, light_x, 0, panel_w, sheet_h, (255, 255, 255));
        fill_rect(&mut rgba, sheet_w, sheet_h, dark_x, 0, panel_w, sheet_h, (15, 23, 42));

        // Column headers
        draw_text(&mut rgba, sheet_w, sheet_h, 10, 10, &format!("SHEET {}", sheet_idx + 1), 2, (30, 41, 59));
        for (pi, p_lbl) in ["0%", "25%", "50%", "75%", "100%"].iter().enumerate() {
            let cx_l = light_x + 8 + pi * (tile + gap) + 18;
            let cx_d = dark_x + 8 + pi * (tile + gap) + 18;
            draw_text(&mut rgba, sheet_w, sheet_h, cx_l, 10, p_lbl, 2, (71, 85, 105));
            draw_text(&mut rgba, sheet_w, sheet_h, cx_d, 10, p_lbl, 2, (148, 163, 184));
        }
        draw_text(&mut rgba, sheet_w, sheet_h, light_x + 8 + 5 * (tile + gap) + 2, 10, "24", 2, (71, 85, 105));
        draw_text(&mut rgba, sheet_w, sheet_h, dark_x + 8 + 5 * (tile + gap) + 2, 10, "24", 2, (148, 163, 184));

        for local_row in 0..12 {
            let global_idx = sheet_idx * 12 + local_row;
            let (name, _stateful, ref asset) = assets[global_idx];
            let ry = header_h + local_row * row_h;

            // Row label
            draw_text(
                &mut rgba,
                sheet_w,
                sheet_h,
                8,
                ry + 28,
                name,
                2,
                (15, 23, 42),
            );
            // Subtle row divider
            fill_rect(&mut rgba, sheet_w, sheet_h, 0, ry + row_h - 1, label_w, 1, (203, 213, 225));

            for (pi, &prog) in progresses.iter().enumerate() {
                let lbuf = renderer.render(asset, 64, prog, LIGHT_BG);
                let dbuf = renderer.render(asset, 64, prog, DARK_BG);

                let (lp, le) = check_frame_metrics(&lbuf, LIGHT_BG);
                let (dp, de) = check_frame_metrics(&dbuf, DARK_BG);
                if lp < 20 || dp < 20 {
                    eprintln!("EMPTY/FAINT FRAME: {name} @ {prog:.2} light_px={lp} dark_px={dp}");
                    total_empty_errors += 1;
                }
                if le > 0 || de > 0 {
                    eprintln!("CLIP WARNING: {name} @ {prog:.2} light_edge={le} dark_edge={de}");
                    total_clip_warnings += 1;
                }

                let tx_l = light_x + 8 + pi * (tile + gap);
                let tx_d = dark_x + 8 + pi * (tile + gap);
                let ty = ry + 4;
                blit_buffer(&mut rgba, sheet_w, sheet_h, tx_l, ty, &lbuf);
                blit_buffer(&mut rgba, sheet_w, sheet_h, tx_d, ty, &dbuf);
                stroke_rect(&mut rgba, sheet_w, sheet_h, tx_l, ty, tile, tile, (226, 232, 240));
                stroke_rect(&mut rgba, sheet_w, sheet_h, tx_d, ty, tile, tile, (30, 41, 59));
            }

            // 24px legibility strip (rest 0% stacked above mid 50%)
            let mini_x_l = light_x + 8 + 5 * (tile + gap) + 4;
            let mini_x_d = dark_x + 8 + 5 * (tile + gap) + 4;
            for (mi, &mprog) in [0.0f32, 0.50f32].iter().enumerate() {
                let my = ry + 8 + mi * 30;
                let ml = renderer.render(asset, 24, mprog, LIGHT_BG);
                let md = renderer.render(asset, 24, mprog, DARK_BG);
                blit_buffer(&mut rgba, sheet_w, sheet_h, mini_x_l, my, &ml);
                blit_buffer(&mut rgba, sheet_w, sheet_h, mini_x_d, my, &md);
                stroke_rect(&mut rgba, sheet_w, sheet_h, mini_x_l, my, 24, 24, (226, 232, 240));
                stroke_rect(&mut rgba, sheet_w, sheet_h, mini_x_d, my, 24, 24, (30, 41, 59));
            }
        }

        let out_path = out_dir.join(format!("sheet_0{}.png", sheet_idx + 1));
        save_rgba_png(&out_path, sheet_w as i32, sheet_h as i32, &rgba);
        println!("Wrote {}", out_path.display());
    }

    println!(
        "SUMMARY: 48 icons verified, empty_errors={total_empty_errors}, clip_warnings={total_clip_warnings}"
    );
    assert_eq!(total_empty_errors, 0, "found empty/faint icon frames");
}
