#![cfg(all(feature = "desktop", feature = "ui"))]

//! End-to-end headless desktop render verification for Wave 4:
//! - `nativeview::desktop::render_headless_screenshot` registers `TextInputSkiaSystem` via
//!   `StandardSkiaDesktopBridge`, so `Input` value & placeholder paint on frame 1.
//! - `DesktopPreviewOptions::initial_color_scheme` drives `ThemeProvider(config: ThemeConfig::new(AppBrand::Editorial))`
//!   deterministically into Warm Alabaster (`Light`) and Archival Obsidian (`Dark`).

use nativeview::abi::ColorScheme;
use nativeview::backends::skia_desktop::DesktopPreviewOptions;
use nativeview::desktop::render_headless_screenshot;
use nativeview::prelude::*;
use nativeview::view::{component, view, View};

#[component]
fn EditorialFormApp() -> impl View {
    view! {
        ThemeProvider(config: ThemeConfig::new(AppBrand::Editorial)) {
            Node(
                style: move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .width_px(360.0)
                        .height_px(200.0)
                        .flex_col()
                        .gap(12.0)
                        .padding(16.0)
                        .bg(t.surface.canvas)
                        .color(t.text.primary)
                },
            ) {
                Input(
                    value: "Test input",
                    placeholder: "Value input",
                    nv_style: TypedStyle::new().width_px(320.0),
                )
                Input(
                    value: "",
                    placeholder: "Enter note...",
                    nv_style: TypedStyle::new().width_px(320.0),
                )
            }
        }
    }
}

fn parse_ppm_p6(bytes: &[u8]) -> (usize, usize, &[u8]) {
    assert!(bytes.starts_with(b"P6\n"), "expected P6 PPM header");
    let mut nl = 0usize;
    let mut pos = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            nl += 1;
            if nl == 3 {
                pos = i + 1;
                break;
            }
        }
    }
    let header = std::str::from_utf8(&bytes[..pos]).expect("utf8 ppm header");
    let mut lines = header.lines();
    assert_eq!(lines.next(), Some("P6"));
    let dims: Vec<usize> = lines
        .next()
        .expect("dims line")
        .split_whitespace()
        .map(|s| s.parse().expect("u32 dim"))
        .collect();
    assert_eq!(dims.len(), 2);
    assert_eq!(lines.next(), Some("255"));
    let rgb = &bytes[pos..];
    assert_eq!(rgb.len(), dims[0] * dims[1] * 3);
    (dims[0], dims[1], rgb)
}

fn pixel_at(rgb: &[u8], w: usize, x: usize, y: usize) -> (u8, u8, u8) {
    let idx = (y * w + x) * 3;
    (rgb[idx], rgb[idx + 1], rgb[idx + 2])
}

fn count_diff_from_rgb(
    rgb: &[u8],
    w: usize,
    bounds: (usize, usize, usize, usize),
    bg: (u8, u8, u8),
    tol: i16,
) -> usize {
    let (x0, y0, x1, y1) = bounds;
    let mut count = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let (r, g, b) = pixel_at(rgb, w, x, y);
            if (i16::from(r) - i16::from(bg.0)).abs() > tol
                || (i16::from(g) - i16::from(bg.1)).abs() > tol
                || (i16::from(b) - i16::from(bg.2)).abs() > tol
            {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn desktop_editorial_renders_light_and_dark_with_frame1_input_ink() {
    let engine = nativeview::skia::CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }

    let tmp_dir = std::env::temp_dir();
    let light_path = tmp_dir.join(format!("nv_wave4_light_{}.ppm", std::process::id()));
    let dark_path = tmp_dir.join(format!("nv_wave4_dark_{}.ppm", std::process::id()));
    let _ = std::fs::remove_file(&light_path);
    let _ = std::fs::remove_file(&dark_path);

    let base_opts = DesktopPreviewOptions {
        width: 360.0,
        height: 200.0,
        scale_factor: 1.0,
        ..DesktopPreviewOptions::default()
    };

    render_headless_screenshot(
        DesktopPreviewOptions {
            initial_color_scheme: Some(ColorScheme::Light),
            ..base_opts.clone()
        },
        light_path.clone(),
        || EditorialFormApp::builder().build(),
    )
    .expect("render light editorial frame");

    render_headless_screenshot(
        DesktopPreviewOptions {
            initial_color_scheme: Some(ColorScheme::Dark),
            ..base_opts
        },
        dark_path.clone(),
        || EditorialFormApp::builder().build(),
    )
    .expect("render dark editorial frame");

    let light_bytes = std::fs::read(&light_path).expect("read light ppm");
    let dark_bytes = std::fs::read(&dark_path).expect("read dark ppm");
    let _ = std::fs::remove_file(&light_path);
    let _ = std::fs::remove_file(&dark_path);

    let (lw, lh, lrgb) = parse_ppm_p6(&light_bytes);
    let (dw, dh, drgb) = parse_ppm_p6(&dark_bytes);
    assert_eq!((lw, lh), (360, 200));
    assert_eq!((dw, dh), (360, 200));

    // Bottom-right canvas corners match Warm Alabaster (#F0EDE6) vs Archival Obsidian (#0D0D0C).
    let light_canvas = pixel_at(lrgb, lw, 350, 190);
    let dark_canvas = pixel_at(drgb, dw, 350, 190);
    assert_eq!(light_canvas, (0xF0, 0xED, 0xE6), "light Editorial canvas must be Warm Alabaster");
    assert_eq!(dark_canvas, (0x0D, 0x0D, 0x0C), "dark Editorial canvas must be Archival Obsidian");

    // Input 1 interior (y in 20..50, x in 20..300) paints "Test input" ink on frame 1 in both polarities.
    let light_in1_bg = pixel_at(lrgb, lw, 310, 35);
    let dark_in1_bg = pixel_at(drgb, dw, 310, 35);
    let light_val_ink = count_diff_from_rgb(lrgb, lw, (20, 20, 200, 50), light_in1_bg, 12);
    let dark_val_ink = count_diff_from_rgb(drgb, dw, (20, 20, 200, 50), dark_in1_bg, 12);
    assert!(light_val_ink > 40, "Light frame-1 Input value must paint interior ink (got {light_val_ink})");
    assert!(dark_val_ink > 40, "Dark frame-1 Input value must paint interior ink (got {dark_val_ink})");

    // Input 2 interior (y in 70..100, x in 20..220) paints "Enter note..." placeholder on frame 1.
    let light_in2_bg = pixel_at(lrgb, lw, 310, 85);
    let dark_in2_bg = pixel_at(drgb, dw, 310, 85);
    let light_ph_ink = count_diff_from_rgb(lrgb, lw, (20, 70, 220, 100), light_in2_bg, 10);
    let dark_ph_ink = count_diff_from_rgb(drgb, dw, (20, 70, 220, 100), dark_in2_bg, 10);
    assert!(light_ph_ink > 40, "Light frame-1 Input placeholder must paint interior ink (got {light_ph_ink})");
    assert!(dark_ph_ink > 40, "Dark frame-1 Input placeholder must paint interior ink (got {dark_ph_ink})");
}
