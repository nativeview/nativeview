//! Optical review contact-sheet PNG renderer for `nv icons preview-animated`.
//!
//! Evaluates `LottieEvalScratch` across requested frames, pixel sizes, and light/dark themes and
//! rasterizes directly onto `tiny_skia::Pixmap` (already compiled by `nativeview-cli`, avoiding
//! heavy C++ Skia dependencies in CLI builds).

use std::path::Path;

use clap::ValueEnum;
use nativeview_abi::ColorRgba;
use nativeview_animated_icons::AnimatedIconPack;
use nativeview_lottie::policy::LOTTIE_MAX_MATTE_DEPTH;
use nativeview_lottie::{
    compute_fit_transform, DrawPaint, LottieAsset, LottieEvalOptions, LottieEvalScratch,
    LottieFillRule, LottieFit, LottieGradientKind, LottieStrokeCap, LottieStrokeJoin, PathCmd,
};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient,
    Paint, PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, SpreadMode, Stroke,
    StrokeDash, Transform,
};

/// Theme mode for optical review contact sheets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum PreviewTheme {
    Light,
    Dark,
    #[default]
    Both,
}

pub fn run_preview_animated(
    pack_path: &Path,
    name: &str,
    out_path: &Path,
    frames: &[f32],
    sizes: &[u32],
    theme: PreviewTheme,
) -> Result<(), String> {
    let bytes = std::fs::read(pack_path).map_err(|e| format!("{}: {e}", pack_path.display()))?;
    let pack =
        AnimatedIconPack::parse(&bytes).map_err(|e| format!("{}: {e}", pack_path.display()))?;
    let resolved = pack
        .get(name)
        .or_else(|| pack.get_name(name))
        .ok_or_else(|| format!("animated icon {name:?} not found in {}", pack_path.display()))?;

    let frames: Vec<f32> = if frames.is_empty() {
        vec![0.0, 10.0, 20.0, 30.0, 45.0, 60.0]
    } else {
        frames.to_vec()
    };
    let sizes: Vec<u32> = if sizes.is_empty() {
        vec![24, 32, 48, 192]
    } else {
        sizes.iter().copied().filter(|&s| s > 0 && s <= 1024).collect()
    };
    if sizes.is_empty() {
        return Err("at least one valid size in 1..=1024 is required".into());
    }

    let pixmap = render_contact_sheet(&resolved.asset, &frames, &sizes, theme)?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    pixmap
        .save_png(out_path)
        .map_err(|e| format!("{}: {e}", out_path.display()))?;
    println!(
        "rendered animated icon contact sheet ({}x{}) -> {}",
        pixmap.width(),
        pixmap.height(),
        out_path.display()
    );
    Ok(())
}

/// Renders an optical contact sheet of `asset` across `(theme, size, frame)` cells into a
/// `tiny_skia::Pixmap`.
pub fn render_contact_sheet(
    asset: &LottieAsset,
    frames: &[f32],
    sizes: &[u32],
    theme: PreviewTheme,
) -> Result<Pixmap, String> {
    let themes: &[bool] = match theme {
        PreviewTheme::Light => &[false],
        PreviewTheme::Dark => &[true],
        PreviewTheme::Both => &[false, true],
    };

    let pad = 12u32;
    let max_size = sizes.iter().copied().max().unwrap_or(48);
    let cols = frames.len().max(1) as u32;
    let total_w = pad + cols * (max_size + pad);
    let block_h: u32 = sizes.iter().map(|&s| s + pad).sum();
    let total_h = pad + (themes.len() as u32) * (block_h + pad);

    let mut sheet =
        Pixmap::new(total_w, total_h).ok_or("failed to allocate contact sheet pixmap")?;
    sheet.fill(Color::from_rgba8(228, 228, 234, 255));

    let mut scratch = LottieEvalScratch::with_capacity(64, 512);
    let mut y_cursor = pad;
    for &dark in themes {
        for &sz in sizes {
            let mut x_cursor = pad;
            for &frame in frames {
                let cell = render_cell(asset, frame, sz, dark, &mut scratch)?;
                let x_off = (x_cursor + (max_size - sz) / 2) as i32;
                let y_off = y_cursor as i32;
                sheet.draw_pixmap(
                    x_off,
                    y_off,
                    cell.as_ref(),
                    &tiny_skia::PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
                x_cursor += max_size + pad;
            }
            y_cursor += sz + pad;
        }
        y_cursor += pad;
    }
    Ok(sheet)
}

fn render_cell(
    asset: &LottieAsset,
    frame: f32,
    size: u32,
    dark: bool,
    scratch: &mut LottieEvalScratch,
) -> Result<Pixmap, String> {
    let mut pix = Pixmap::new(size, size).ok_or("failed to allocate cell pixmap")?;
    let bg = if dark {
        Color::from_rgba8(18, 18, 22, 255)
    } else {
        Color::from_rgba8(255, 255, 255, 255)
    };
    let fg = if dark {
        ColorRgba::rgb(244, 244, 248)
    } else {
        ColorRgba::rgb(24, 24, 28)
    };
    pix.fill(bg);

    let view = asset.view();
    let hdr = view.header();
    let clamped_frame = frame.clamp(hdr.in_frame, hdr.out_frame);
    scratch.evaluate_frame_with_options(
        view,
        clamped_frame,
        LottieEvalOptions {
            slots: None,
            primary_color: Some(fg),
            mirror_x: false,
        },
    );

    let fit = compute_fit_transform(
        hdr.width,
        hdr.height,
        size as f32,
        size as f32,
        LottieFit::Contain,
    );
    let ts = Transform::from_row(fit.a, fit.b, fit.c, fit.d, fit.tx, fit.ty);
    render_scratch_to_pixmap(&mut pix, scratch, ts);
    Ok(pix)
}

struct MatteLayer {
    content: Pixmap,
    mask: Pixmap,
    in_mask: bool,
    inverted: bool,
}

fn render_scratch_to_pixmap(root: &mut Pixmap, scratch: &LottieEvalScratch, ts: Transform) {
    let w = root.width();
    let h = root.height();
    let mut mattes: Vec<MatteLayer> = Vec::new();
    let mut skip_depth: usize = 0;
    let mut skip_mask_depth: usize = 0;

    for cmd in scratch.commands() {
        match cmd.paint {
            DrawPaint::BeginMatteLayer => {
                if skip_depth > 0 || mattes.len() >= LOTTIE_MAX_MATTE_DEPTH {
                    skip_depth += 1;
                    continue;
                }
                if let (Some(content), Some(mask)) = (Pixmap::new(w, h), Pixmap::new(w, h)) {
                    mattes.push(MatteLayer {
                        content,
                        mask,
                        in_mask: false,
                        inverted: false,
                    });
                } else {
                    skip_depth = 1;
                }
                continue;
            }
            DrawPaint::BeginMatteMask { inverted } => {
                if skip_depth > 0 {
                    if skip_mask_depth == 0 {
                        skip_mask_depth = skip_depth;
                    }
                    continue;
                }
                if let Some(top) = mattes.last_mut() {
                    top.in_mask = true;
                    top.inverted = inverted;
                }
                continue;
            }
            DrawPaint::EndMatteLayer => {
                if skip_depth > 0 {
                    if skip_depth == skip_mask_depth {
                        skip_mask_depth = 0;
                    }
                    skip_depth -= 1;
                    continue;
                }
                if let Some(mut top) = mattes.pop() {
                    let mask_paint = PixmapPaint {
                        opacity: 1.0,
                        blend_mode: if top.inverted {
                            BlendMode::DestinationOut
                        } else {
                            BlendMode::DestinationIn
                        },
                        quality: FilterQuality::Nearest,
                    };
                    top.content.draw_pixmap(
                        0,
                        0,
                        top.mask.as_ref(),
                        &mask_paint,
                        Transform::identity(),
                        None,
                    );
                    let parent: &mut Pixmap = match mattes.last_mut() {
                        Some(p) if p.in_mask => &mut p.mask,
                        Some(p) => &mut p.content,
                        None => root,
                    };
                    parent.draw_pixmap(
                        0,
                        0,
                        top.content.as_ref(),
                        &PixmapPaint::default(),
                        Transform::identity(),
                        None,
                    );
                }
                continue;
            }
            _ => {}
        }

        if skip_mask_depth > 0 {
            continue;
        }
        let Some(path) = build_path(scratch.path_cmds_for(cmd)) else {
            continue;
        };
        let pix: &mut Pixmap = match mattes.last_mut() {
            Some(top) if top.in_mask => &mut top.mask,
            Some(top) => &mut top.content,
            None => root,
        };
        match cmd.paint {
            DrawPaint::Fill { color, rule } => {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                paint.set_color(to_color(color));
                pix.fill_path(
                    &path,
                    &paint,
                    match rule {
                        LottieFillRule::NonZero => FillRule::Winding,
                        LottieFillRule::EvenOdd => FillRule::EvenOdd,
                    },
                    ts,
                    None,
                );
            }
            DrawPaint::Stroke {
                color,
                width,
                cap,
                join,
                miter_limit,
                dash_start,
                dash_end,
                dash_offset,
            } => {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                paint.set_color(to_color(color));
                let stroke = to_stroke(
                    width,
                    cap,
                    join,
                    miter_limit,
                    scratch.dashes_for(dash_start, dash_end),
                    dash_offset,
                );
                pix.stroke_path(&path, &paint, &stroke, ts, None);
            }
            DrawPaint::GradientFill {
                kind,
                start,
                end,
                focal,
                stop_start,
                stop_end,
                rule,
            } => {
                if let Some(paint) = build_gradient_paint(
                    kind,
                    start,
                    end,
                    focal,
                    scratch.gradient_stops_for(stop_start, stop_end),
                ) {
                    pix.fill_path(&path, &paint, match rule { LottieFillRule::NonZero => FillRule::Winding, LottieFillRule::EvenOdd => FillRule::EvenOdd }, ts, None);
                }
            }
            DrawPaint::GradientStroke {
                kind,
                start,
                end,
                focal,
                stop_start,
                stop_end,
                width,
                cap,
                join,
                miter_limit,
                dash_start,
                dash_end,
                dash_offset,
            } => {
                if let Some(paint) = build_gradient_paint(
                    kind,
                    start,
                    end,
                    focal,
                    scratch.gradient_stops_for(stop_start, stop_end),
                ) {
                    let stroke = to_stroke(
                        width,
                        cap,
                        join,
                        miter_limit,
                        scratch.dashes_for(dash_start, dash_end),
                        dash_offset,
                    );
                    pix.stroke_path(&path, &paint, &stroke, ts, None);
                }
            }
            DrawPaint::BeginMatteLayer
            | DrawPaint::BeginMatteMask { .. }
            | DrawPaint::EndMatteLayer => {}
        }
    }
}

fn build_path(cmds: &[PathCmd]) -> Option<tiny_skia::Path> {
    if cmds.is_empty() {
        return None;
    }
    let mut pb = PathBuilder::new();
    for &c in cmds {
        match c {
            PathCmd::MoveTo(x, y) => pb.move_to(x, y),
            PathCmd::LineTo(x, y) => pb.line_to(x, y),
            PathCmd::CubicTo(x1, y1, x2, y2, x, y) => pb.cubic_to(x1, y1, x2, y2, x, y),
            PathCmd::Close => pb.close(),
        }
    }
    pb.finish()
}

fn to_color(c: ColorRgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

fn to_stroke(
    width: f32,
    cap: LottieStrokeCap,
    join: LottieStrokeJoin,
    miter_limit: f32,
    dashes: &[f32],
    dash_offset: f32,
) -> Stroke {
    let mut s = Stroke {
        width: width.max(0.0),
        miter_limit: miter_limit.max(1.0),
        line_cap: match cap {
            LottieStrokeCap::Butt => LineCap::Butt,
            LottieStrokeCap::Round => LineCap::Round,
            LottieStrokeCap::Square => LineCap::Square,
        },
        line_join: match join {
            LottieStrokeJoin::Miter => LineJoin::Miter,
            LottieStrokeJoin::Round => LineJoin::Round,
            LottieStrokeJoin::Bevel => LineJoin::Bevel,
        },
        dash: None,
    };
    if !dashes.is_empty() {
        let mut pat: Vec<f32> = dashes.iter().copied().filter(|d| d.is_finite() && *d >= 0.0).collect();
        if pat.len() % 2 == 1 {
            pat.extend_from_within(..);
        }
        if !pat.is_empty() {
            s.dash = StrokeDash::new(pat, dash_offset);
        }
    }
    s
}

fn build_gradient_paint(
    kind: LottieGradientKind,
    start: [f32; 2],
    end: [f32; 2],
    focal: [f32; 2],
    stops: &[nativeview_lottie::GradientStop],
) -> Option<Paint<'static>> {
    if stops.is_empty() {
        return None;
    }
    let ts_stops: Vec<GradientStop> = stops
        .iter()
        .map(|s| GradientStop::new(s.offset.clamp(0.0, 1.0), to_color(s.color)))
        .collect();
    let shader = match kind {
        LottieGradientKind::Linear => LinearGradient::new(
            Point::from_xy(start[0], start[1]),
            Point::from_xy(end[0], end[1]),
            ts_stops,
            SpreadMode::Pad,
            Transform::identity(),
        )?,
        LottieGradientKind::Radial => {
            let r = ((end[0] - start[0]).hypot(end[1] - start[1])).max(1e-3);
            RadialGradient::new(
                Point::from_xy(focal[0], focal[1]),
                0.0,
                Point::from_xy(start[0], start[1]),
                r,
                ts_stops,
                SpreadMode::Pad,
                Transform::identity(),
            )?
        }
    };
    Some(Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_animated_icons::{AnimatedIconFlags, AnimatedIconPackBuilder};

    #[test]
    fn preview_animated_renders_valid_png_contact_sheet() {
        let json = r#"{
          "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 24, "h": 24,
          "slots": { "color.primary": { "p": { "a": 0, "k": [0.1, 0.4, 0.9, 1] } } },
          "layers": [{
            "ty": 4, "ind": 1, "ip": 0, "op": 60,
            "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[12,12]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
            "shapes": [{"ty":"gr","it":[
              {"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[16,16]}},
              {"ty":"fl","c":{"sid":"color.primary","a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"r":1},
              {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
            ]}]
          }]
        }"#;
        let asset = LottieAsset::from_json(json).expect("lottie");
        let mut b = AnimatedIconPackBuilder::new("sig");
        b.add_icon("dot", &asset, AnimatedIconFlags::HAS_SLOTS)
            .expect("add");
        let dir = tempfile::tempdir().expect("tempdir");
        let pack_path = dir.path().join("sig.nvapack");
        let png_path = dir.path().join("sheet.png");
        std::fs::write(&pack_path, b.build().expect("build")).expect("write");

        run_preview_animated(
            &pack_path,
            "sig:dot",
            &png_path,
            &[0.0, 30.0, 60.0],
            &[24, 48],
            PreviewTheme::Both,
        )
        .expect("preview");
        let png_bytes = std::fs::read(&png_path).expect("read png");
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png_bytes.len() > 256);
    }

    #[test]
    fn inverted_alpha_matte_punches_clean_transparent_hole() {
        let json = r#"{
          "v": "5.12.0", "fr": 60, "ip": 0, "op": 30, "w": 32, "h": 32,
          "layers": [
            {
              "ty": 4, "ind": 1, "td": 1, "ip": 0, "op": 30,
              "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[16,16]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
              "shapes": [{"ty":"gr","it":[
                {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[12,12]},"r":{"a":0,"k":0}},
                {"ty":"fl","c":{"a":0,"k":[1,1,1,1]},"o":{"a":0,"k":100},"r":1},
                {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
              ]}]
            },
            {
              "ty": 4, "ind": 2, "tt": 2, "ip": 0, "op": 30,
              "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[16,16]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
              "shapes": [{"ty":"gr","it":[
                {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[28,28]},"r":{"a":0,"k":0}},
                {"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":100},"r":1},
                {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
              ]}]
            }
          ]
        }"#;
        let asset = LottieAsset::from_json(json).expect("matte asset");
        let mut scratch = LottieEvalScratch::default();
        scratch.evaluate_frame(asset.view(), 0.0);

        // 1. Direct transparent canvas: inverted matte punches an alpha == 0 hole in center.
        let mut pix = Pixmap::new(32, 32).expect("pixmap");
        render_scratch_to_pixmap(&mut pix, &scratch, Transform::identity());
        let center = pix.pixel(16, 16).expect("center");
        let border = pix.pixel(6, 16).expect("border");
        assert_eq!(center.alpha(), 0, "center must be punched transparent");
        assert_eq!(border.red(), 255);
        assert_eq!(border.alpha(), 255);

        // 2. Through `render_cell` on light background: center shows clean white background.
        let cell = render_cell(&asset, 0.0, 32, false, &mut scratch).expect("cell");
        let cell_center = cell.pixel(16, 16).expect("cell center");
        let cell_border = cell.pixel(6, 16).expect("cell border");
        assert_eq!((cell_center.red(), cell_center.green(), cell_center.blue()), (255, 255, 255));
        assert_eq!((cell_border.red(), cell_border.green(), cell_border.blue()), (255, 0, 0));
    }
}
