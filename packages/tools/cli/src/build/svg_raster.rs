//! Deterministic pure-Rust `usvg::Tree` -> `tiny_skia::Pixmap` SVG rasterizer.

use nativeview_image::cache::decode_png;
use tiny_skia::{
    BlendMode, Color, ColorU8, FillRule, FilterQuality, GradientStop, LineCap, LineJoin,
    LinearGradient, Mask, MaskType, Paint, PathBuilder, Pixmap, PixmapPaint, Point,
    RadialGradient, Shader, SpreadMode, Stroke, StrokeDash, Transform,
};

pub(crate) fn rgba_to_premul_pixmap(width: u32, height: u32, rgba: &[u8]) -> Result<Pixmap, String> {
    let mut pm = Pixmap::new(width, height)
        .ok_or_else(|| format!("invalid PNG dimensions {width}x{height}"))?;
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() < expected {
        return Err(format!("decoded PNG buffer truncated ({} < {expected})", rgba.len()));
    }
    for (dst_px, src) in pm.pixels_mut().iter_mut().zip(rgba.as_chunks::<4>().0.iter()) {
        *dst_px = ColorU8::from_rgba(src[0], src[1], src[2], src[3]).premultiply();
    }
    Ok(pm)
}

fn to_ts(t: usvg::Transform) -> Transform {
    Transform::from_row(t.sx, t.ky, t.kx, t.sy, t.tx, t.ty)
}

fn to_blend_mode(mode: usvg::BlendMode) -> BlendMode {
    match mode {
        usvg::BlendMode::Normal => BlendMode::SourceOver,
        usvg::BlendMode::Multiply => BlendMode::Multiply,
        usvg::BlendMode::Screen => BlendMode::Screen,
        usvg::BlendMode::Overlay => BlendMode::Overlay,
        usvg::BlendMode::Darken => BlendMode::Darken,
        usvg::BlendMode::Lighten => BlendMode::Lighten,
        usvg::BlendMode::ColorDodge => BlendMode::ColorDodge,
        usvg::BlendMode::ColorBurn => BlendMode::ColorBurn,
        usvg::BlendMode::HardLight => BlendMode::HardLight,
        usvg::BlendMode::SoftLight => BlendMode::SoftLight,
        usvg::BlendMode::Difference => BlendMode::Difference,
        usvg::BlendMode::Exclusion => BlendMode::Exclusion,
        usvg::BlendMode::Hue => BlendMode::Hue,
        usvg::BlendMode::Saturation => BlendMode::Saturation,
        usvg::BlendMode::Color => BlendMode::Color,
        usvg::BlendMode::Luminosity => BlendMode::Luminosity,
        usvg::BlendMode::PlusLighter => BlendMode::Plus,
    }
}

fn to_spread_mode(mode: usvg::SpreadMethod) -> SpreadMode {
    match mode {
        usvg::SpreadMethod::Pad => SpreadMode::Pad,
        usvg::SpreadMethod::Reflect => SpreadMode::Reflect,
        usvg::SpreadMethod::Repeat => SpreadMode::Repeat,
    }
}

fn convert_usvg_path(path: &usvg::tiny_skia_path::Path) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for seg in path.segments() {
        match seg {
            usvg::tiny_skia_path::PathSegment::MoveTo(p) => pb.move_to(p.x, p.y),
            usvg::tiny_skia_path::PathSegment::LineTo(p) => pb.line_to(p.x, p.y),
            usvg::tiny_skia_path::PathSegment::QuadTo(p1, p2) => pb.quad_to(p1.x, p1.y, p2.x, p2.y),
            usvg::tiny_skia_path::PathSegment::CubicTo(p1, p2, p3) => {
                pb.cubic_to(p1.x, p1.y, p2.x, p2.y, p3.x, p3.y)
            }
            usvg::tiny_skia_path::PathSegment::Close => pb.close(),
        }
    }
    pb.finish()
}

fn convert_stops(stops: &[usvg::Stop], extra_opacity: f32) -> Vec<GradientStop> {
    stops
        .iter()
        .map(|s| {
            let c = s.color();
            let a = (s.opacity().get() * extra_opacity).clamp(0.0, 1.0);
            GradientStop::new(
                s.offset().get(),
                Color::from_rgba8(c.red, c.green, c.blue, (a * 255.0).round() as u8),
            )
        })
        .collect()
}

fn build_usvg_paint(paint: &usvg::Paint, opacity: f32) -> Option<Paint<'static>> {
    let mut out = Paint { anti_alias: true, ..Paint::default() };
    match paint {
        usvg::Paint::Color(c) => {
            let a = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
            out.set_color_rgba8(c.red, c.green, c.blue, a);
        }
        usvg::Paint::LinearGradient(g) => {
            let stops = convert_stops(g.stops(), opacity);
            out.shader = LinearGradient::new(
                Point::from_xy(g.x1(), g.y1()),
                Point::from_xy(g.x2(), g.y2()),
                stops,
                to_spread_mode(g.spread_method()),
                to_ts(g.transform()),
            )?;
        }
        usvg::Paint::RadialGradient(g) => {
            let stops = convert_stops(g.stops(), opacity);
            out.shader = RadialGradient::new(
                Point::from_xy(g.fx(), g.fy()),
                0.0,
                Point::from_xy(g.cx(), g.cy()),
                g.r().get(),
                stops,
                to_spread_mode(g.spread_method()),
                to_ts(g.transform()),
            )?;
        }
        usvg::Paint::Pattern(_) => {
            out.shader = Shader::SolidColor(Color::TRANSPARENT);
            return None;
        }
    }
    Some(out)
}

fn render_clip_mask(clip: &usvg::ClipPath, ts: Transform, width: u32, height: u32) -> Option<Mask> {
    let mut pm = Pixmap::new(width, height)?;
    let clip_ts = ts.pre_concat(to_ts(clip.transform()));
    render_clip_group(clip.root(), clip_ts, &mut pm);
    let mut mask = Mask::from_pixmap(pm.as_ref(), MaskType::Alpha);
    if let Some(nested) = clip.clip_path()
        && let Some(nested_mask) = render_clip_mask(nested, ts, width, height)
    {
        for (a, b) in mask.data_mut().iter_mut().zip(nested_mask.data().iter()) {
            *a = ((u16::from(*a) * u16::from(*b) + 127) / 255) as u8;
        }
    }
    Some(mask)
}

fn render_clip_group(group: &usvg::Group, ts: Transform, pm: &mut Pixmap) {
    let gts = ts.pre_concat(to_ts(group.transform()));
    let mut white = Paint { anti_alias: true, ..Paint::default() };
    white.set_color_rgba8(255, 255, 255, 255);
    for child in group.children() {
        match child {
            usvg::Node::Group(g) => render_clip_group(g, gts, pm),
            usvg::Node::Path(p) if p.is_visible() => {
                if let Some(path) = convert_usvg_path(p.data()) {
                    let rule = p.fill().map_or(FillRule::Winding, |f| match f.rule() {
                        usvg::FillRule::NonZero => FillRule::Winding,
                        usvg::FillRule::EvenOdd => FillRule::EvenOdd,
                    });
                    pm.fill_path(&path, &white, rule, gts, None);
                }
            }
            usvg::Node::Text(t) => render_clip_group(t.flattened(), gts, pm),
            _ => {}
        }
    }
}

fn render_usvg_path(path: &usvg::Path, ts: Transform, pm: &mut Pixmap) {
    if !path.is_visible() {
        return;
    }
    let Some(sk_path) = convert_usvg_path(path.data()) else {
        return;
    };
    let draw_fill = |pm: &mut Pixmap| {
        if let Some(fill) = path.fill()
            && let Some(paint) = build_usvg_paint(fill.paint(), fill.opacity().get())
        {
            let rule = match fill.rule() {
                usvg::FillRule::NonZero => FillRule::Winding,
                usvg::FillRule::EvenOdd => FillRule::EvenOdd,
            };
            pm.fill_path(&sk_path, &paint, rule, ts, None);
        }
    };
    let draw_stroke = |pm: &mut Pixmap| {
        if let Some(st) = path.stroke()
            && let Some(paint) = build_usvg_paint(st.paint(), st.opacity().get())
        {
            let stroke = Stroke {
                width: st.width().get(),
                miter_limit: st.miterlimit().get(),
                line_cap: match st.linecap() {
                    usvg::LineCap::Butt => LineCap::Butt,
                    usvg::LineCap::Round => LineCap::Round,
                    usvg::LineCap::Square => LineCap::Square,
                },
                line_join: match st.linejoin() {
                    usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => LineJoin::Miter,
                    usvg::LineJoin::Round => LineJoin::Round,
                    usvg::LineJoin::Bevel => LineJoin::Bevel,
                },
                dash: st
                    .dasharray()
                    .and_then(|arr| StrokeDash::new(arr.to_vec(), st.dashoffset())),
            };
            pm.stroke_path(&sk_path, &paint, &stroke, ts, None);
        }
    };
    match path.paint_order() {
        usvg::PaintOrder::FillAndStroke => {
            draw_fill(pm);
            draw_stroke(pm);
        }
        usvg::PaintOrder::StrokeAndFill => {
            draw_stroke(pm);
            draw_fill(pm);
        }
    }
}

pub(crate) fn render_usvg_group(group: &usvg::Group, parent_ts: Transform, pm: &mut Pixmap) {
    let ts = parent_ts.pre_concat(to_ts(group.transform()));
    let needs_layer = group.opacity().get() < 1.0
        || group.blend_mode() != usvg::BlendMode::Normal
        || group.clip_path().is_some()
        || group.mask().is_some();

    if needs_layer {
        let Some(mut sub) = Pixmap::new(pm.width(), pm.height()) else {
            return;
        };
        render_usvg_children(group.children(), ts, &mut sub);
        if let Some(clip) = group.clip_path()
            && let Some(mask) = render_clip_mask(clip, ts, pm.width(), pm.height())
        {
            sub.apply_mask(&mask);
        }
        if let Some(m) = group.mask()
            && let Some(mut mask_pm) = Pixmap::new(pm.width(), pm.height())
        {
            render_usvg_group(m.root(), ts, &mut mask_pm);
            let mask_type = match m.kind() {
                usvg::MaskType::Luminance => MaskType::Luminance,
                usvg::MaskType::Alpha => MaskType::Alpha,
            };
            sub.apply_mask(&Mask::from_pixmap(mask_pm.as_ref(), mask_type));
        }
        let paint = PixmapPaint {
            opacity: group.opacity().get(),
            blend_mode: to_blend_mode(group.blend_mode()),
            quality: FilterQuality::Nearest,
        };
        pm.draw_pixmap(0, 0, sub.as_ref(), &paint, Transform::identity(), None);
    } else {
        render_usvg_children(group.children(), ts, pm);
    }
}

fn render_usvg_children(children: &[usvg::Node], ts: Transform, pm: &mut Pixmap) {
    for child in children {
        match child {
            usvg::Node::Group(g) => render_usvg_group(g, ts, pm),
            usvg::Node::Path(p) => render_usvg_path(p, ts, pm),
            usvg::Node::Text(t) => render_usvg_group(t.flattened(), ts, pm),
            usvg::Node::Image(img) if img.is_visible() => match img.kind() {
                usvg::ImageKind::PNG(data) => {
                    if let Ok(decoded) = decode_png(data)
                        && let Ok(src_pm) =
                            rgba_to_premul_pixmap(decoded.width(), decoded.height(), decoded.rgba())
                    {
                        let paint = PixmapPaint {
                            opacity: 1.0,
                            blend_mode: BlendMode::SourceOver,
                            quality: FilterQuality::Bicubic,
                        };
                        pm.draw_pixmap(0, 0, src_pm.as_ref(), &paint, ts, None);
                    }
                }
                usvg::ImageKind::SVG(sub_tree) => render_usvg_group(sub_tree.root(), ts, pm),
                _ => {}
            },
            usvg::Node::Image(_) => {}
        }
    }
}
