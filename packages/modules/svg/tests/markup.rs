//! `SvgPicture::from_markup`: real icon files, inheritance, geometry elements, transforms, and
//! the strict rejection of everything that would render differently than written.

use nativeview_store::FlatResource;
use nativeview_svg::{
    ColorRgba, FillRule, Paint, StrokeCap, StrokeJoin, SvgMarkupError, SvgPicture, VectorPathCmd,
    VectorShape, MAX_SVG_MARKUP_BYTES, MAX_SVG_PATH_COMMANDS, MAX_SVG_PATH_INPUT_BYTES,
};

/// A fixed (never tinted) paint.
fn fixed(c: ColorRgba) -> Option<Paint> {
    Some(Paint::Color(c))
}

/// Lucide `house` (ISC), verbatim.
const LUCIDE_HOUSE: &str = r#"<svg
  xmlns="http://www.w3.org/2000/svg"
  width="24"
  height="24"
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="2"
  stroke-linecap="round"
  stroke-linejoin="round"
>
  <path d="M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8" />
  <path d="M3 10a2 2 0 0 1 .709-1.528l7-6a2 2 0 0 1 2.582 0l7 6A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
</svg>"#;

const NS: &str = r#"xmlns="http://www.w3.org/2000/svg""#;

fn parse(body: &str) -> Result<SvgPicture, SvgMarkupError> {
    SvgPicture::from_markup(&format!(r#"<svg {NS} viewBox="0 0 24 24">{body}</svg>"#))
}

fn one(body: &str) -> VectorShape {
    let pic = parse(body).expect("valid markup");
    let shapes = pic.shapes();
    assert_eq!(shapes.len(), 1, "{body}");
    shapes[0].clone()
}

fn end(cmd: VectorPathCmd) -> (f32, f32) {
    match cmd {
        VectorPathCmd::MoveTo(x, y)
        | VectorPathCmd::LineTo(x, y)
        | VectorPathCmd::QuadTo(_, _, x, y)
        | VectorPathCmd::CubicTo(_, _, _, _, x, y) => (x, y),
        VectorPathCmd::Close => (f32::NAN, f32::NAN),
    }
}

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4
}

#[test]
fn lucide_icon_parses_with_root_inherited_stroke_and_current_color() {
    let pic = SvgPicture::from_markup(LUCIDE_HOUSE).expect("lucide house");
    let shapes = pic.shapes();
    assert_eq!(pic.view_box, (0.0, 0.0, 24.0, 24.0));
    assert_eq!(shapes.len(), 2);
    for s in shapes.iter() {
        assert_eq!((s.fill, s.stroke, s.stroke_width), (None, Some(Paint::CURRENT_COLOR), 2.0));
    }
    // Door: `a1 1 0 0 0-1-1` is a single quarter cubic ending exactly at (14, 12).
    let door = &shapes[0].path;
    assert_eq!(door[0], VectorPathCmd::MoveTo(15.0, 21.0));
    assert!(matches!(door[2], VectorPathCmd::CubicTo(..)) && end(door[2]) == (14.0, 12.0));
    assert_eq!(*shapes[1].path.last().expect("closed"), VectorPathCmd::Close);
    // The web output keeps the native renderers' round caps / joins.
    let html = pic.to_inline_svg_html(24.0, 24.0, Some(ColorRgba::rgb(1, 2, 3)));
    assert!(html.contains(r##"stroke="#010203""##) && html.contains(r#"stroke-linecap="round""#));
    // Parsing is deterministic: same markup, same content hash.
    assert_eq!(SvgPicture::from_markup(LUCIDE_HOUSE).expect("again").content_hash, pic.content_hash);
}

#[test]
fn inheritance_style_attribute_color_and_opacity() {
    let pic = parse(
        r##"<g fill="#f00" stroke="rgb(0, 0, 255)" stroke-width="3" color="#00ff00" stroke-linejoin="round">
              <path d="M0 0H4V4Z"/>
              <path d="M0 0H4V4Z" fill="currentColor" fill-opacity="50%"/>
              <path d="M0 0H4V4Z" style="fill: none; stroke: #0f08; stroke-width: 1.5px"/>
              <g fill-rule="evenodd" stroke="none"><path d="M0 0H4V4Z" fill="rgba(10,20,30,0.25)"/></g>
            </g>"##,
    )
    .expect("valid");
    let s = pic.shapes();
    assert_eq!((s[0].fill, s[0].stroke, s[0].stroke_width), (fixed(ColorRgba::rgb(255, 0, 0)), fixed(ColorRgba::rgb(0, 0, 255)), 3.0));
    // `currentColor` under an authored `color` is that fixed color (CSS: the nearer `color` wins).
    assert_eq!(s[1].fill, fixed(ColorRgba::rgba(0, 255, 0, 128)));
    assert_eq!((s[2].fill, s[2].stroke, s[2].stroke_width), (None, fixed(ColorRgba::rgba(0, 255, 0, 136)), 1.5));
    assert_eq!((s[3].fill, s[3].stroke, s[3].fill_rule), (fixed(ColorRgba::rgba(10, 20, 30, 64)), None, FillRule::EvenOdd));
    // SVG defaults: black fill (a fixed color: CSS never recolors it), no stroke, nonzero.
    let d = one(r#"<path d="M0 0H4V4Z"/>"#);
    assert_eq!((d.fill, d.stroke, d.fill_rule), (fixed(ColorRgba::BLACK), None, FillRule::NonZero));
    // Named, short-hex-with-alpha, transparent.
    assert_eq!(one(r#"<path d="M0 0H1V1Z" fill="Orange"/>"#).fill, fixed(ColorRgba::rgb(255, 165, 0)));
    assert_eq!(one(r##"<path d="M0 0H1V1Z" fill="#1238"/>"##).fill, fixed(ColorRgba::rgba(0x11, 0x22, 0x33, 0x88)));
    assert_eq!(one(r#"<path d="M0 0H1V1Z" fill="transparent"/>"#).fill, fixed(ColorRgba::TRANSPARENT));
    // The full CSS named-color table, case-insensitive.
    for (name, rgb) in [("DarkGray", (169, 169, 169)), ("rebeccapurple", (102, 51, 153)), ("purple", (128, 0, 128)), ("olive", (128, 128, 0))] {
        assert_eq!(one(&format!(r#"<path d="M0 0H1V1Z" fill="{name}"/>"#)).fill, fixed(ColorRgba::rgb(rgb.0, rgb.1, rgb.2)), "{name}");
    }
}

#[test]
fn current_color_takes_the_tint_only_where_no_color_is_authored() {
    let pic = parse(
        r##"<g stroke-linejoin="round" stroke-linecap="round">
              <path d="M0 0H4V4Z" fill="currentColor" fill-opacity=".6" stroke="#f80" stroke-width="2"/>
              <path d="M0 0H4V4Z" fill="#00f" fill-opacity=".5" stroke="currentColor" stroke-opacity="25%"/>
              <path d="M0 0H4V4Z" style="fill: currentColor"/>
              <path d="M0 0H4V4Z" fill="currentColor" color="#0f0"/>
              <path d="M0 0H4V4Z" fill="currentColor"/>
              <g color="#00f"><path d="M0 0H4V4Z" fill="currentColor" color="inherit" fill-opacity="inherit"/></g>
              <g fill="currentColor"><path d="M0 0H4V4Z" fill="inherit" style="color: currentColor"/></g>
            </g>"##,
    )
    .expect("valid");
    let s = pic.shapes();
    assert_eq!((s[0].fill, s[0].stroke), (Some(Paint::CurrentColor { alpha: 153 }), fixed(ColorRgba::rgb(255, 136, 0))));
    assert_eq!((s[1].fill, s[1].stroke), (fixed(ColorRgba::rgba(0, 0, 255, 128)), Some(Paint::CurrentColor { alpha: 64 })));
    assert_eq!(s[2].fill, Some(Paint::CURRENT_COLOR));
    assert_eq!(s[3].fill, fixed(ColorRgba::rgb(0, 255, 0)), "an element's own `color` wins over the tint");
    assert_eq!(s[4].fill, Some(Paint::CURRENT_COLOR), "a sibling's `color` never reaches it");
    assert_eq!(s[5].fill, fixed(ColorRgba::rgb(0, 0, 255)), "`inherit` keeps the ancestor's `color`");
    assert_eq!(s[6].fill, Some(Paint::CURRENT_COLOR), "`inherit` fill, `color: currentColor` keep the tint");
    // A `color` on the root `<svg>` is authored too: nothing is left for the tint.
    let rooted = SvgPicture::from_markup(&format!(r#"<svg {NS} viewBox="0 0 4 4" color="red"><path d="M0 0H4V4Z" fill="currentColor"/></svg>"#))
        .expect("valid");
    assert_eq!(rooted.shapes()[0].fill, fixed(ColorRgba::rgb(255, 0, 0)));

    // Untinted `currentColor` is CSS's initial `color` (opaque black) at its opacity; a tint
    // replaces it and keeps the opacity, fixed colors stay.
    let tint = ColorRgba::rgb(1, 2, 3);
    assert_eq!(s[0].effective_colors(None), (Some(ColorRgba::rgba(0, 0, 0, 153)), Some(ColorRgba::rgb(255, 136, 0))));
    assert_eq!(s[0].effective_colors(Some(tint)), (Some(ColorRgba::rgba(1, 2, 3, 153)), Some(ColorRgba::rgb(255, 136, 0))));
    assert_eq!(s[1].effective_colors(Some(tint)), (Some(ColorRgba::rgba(0, 0, 255, 128)), Some(ColorRgba::rgba(1, 2, 3, 64))));
    let html = pic.to_inline_svg_html(4.0, 4.0, Some(tint));
    assert!(html.contains(r#"fill="rgba(1,2,3,0.6)""#) && html.contains(r##"stroke="#ff8800""##), "{html}");
}

#[test]
fn stroke_caps_joins_and_transforms_must_be_drawable_as_written() {
    let cap_err = |body: &str, attr: &str| {
        let err = parse(body).expect_err(body);
        assert!(matches!(&err, SvgMarkupError::UnsupportedAttribute { attribute, .. } if attribute == attr), "{body}: {err}");
    };
    // SVG's defaults are butt caps and miter joins; all three caps and joins round-trip faithfully.
    let def_open = one(r#"<path d="M0 0H4" stroke="red" fill="none"/>"#);
    assert_eq!((def_open.stroke_cap, def_open.stroke_join), (StrokeCap::Butt, StrokeJoin::Miter));
    let sq_bevel = one(r#"<path d="M0 0H4V4" stroke="red" fill="none" stroke-linecap="square" stroke-linejoin="bevel"/>"#);
    assert_eq!((sq_bevel.stroke_cap, sq_bevel.stroke_join), (StrokeCap::Square, StrokeJoin::Bevel));
    let html = parse(r#"<path d="M0 0H4V4" stroke="red" fill="none" stroke-linecap="square" stroke-linejoin="bevel"/>"#)
        .expect("valid")
        .to_inline_svg_html(24.0, 24.0, None);
    assert!(html.contains(r#"stroke-linecap="square""#) && html.contains(r#"stroke-linejoin="bevel""#), "{html}");
    // Unsupported SVG2 join variants (`miter-clip`, `arcs`) still fail when a corner exists.
    cap_err(r#"<path d="M0 0H4V4" stroke="red" fill="none" stroke-linejoin="miter-clip"/>"#, "stroke-linejoin");
    // Element `opacity` on single-paint shapes folds cleanly into paint alpha (duotone icon sets);
    // `<g opacity>` and simultaneous fill+stroke with `opacity < 1` emit an isolated `Layer`.
    let duotone_shape =
        parse(r#"<path d="M0 0H4V4Z" fill="currentColor" opacity="0.2"/>"#).expect("duotone shape");
    assert_eq!(duotone_shape.shapes()[0].fill, Some(Paint::CurrentColor { alpha: 51 }));
    let duotone_group =
        parse(r#"<g opacity="0.2"><path d="M0 0H4V4Z" fill="currentColor"/></g>"#).expect("duotone group");
    assert!(matches!(
        duotone_group.items().as_ref(),
        [nativeview_svg::SvgItem::Layer { effect, .. }] if (effect.opacity - 0.2).abs() < 1e-5
    ));
    let both_opacity =
        parse(r#"<path d="M0 0H4V4Z" fill="red" stroke="blue" opacity="0.5"/>"#).expect("fill+stroke opacity");
    assert!(matches!(
        both_opacity.items().as_ref(),
        [nativeview_svg::SvgItem::Layer { effect, .. }] if (effect.opacity - 0.5).abs() < 1e-5
    ));
    // Local `<defs>` + `<use href="#id"/>` inlining with `x`/`y` translation.
    let used = parse(
        r##"<defs><path id="p" d="M1 2L3 4" fill="currentColor"/></defs><use href="#p" x="5" y="6"/>"##,
    )
    .expect("use");
    assert_eq!(used.shapes()[0].path[0], VectorPathCmd::MoveTo(6.0, 8.0));
    // Strokes only under similarity transforms (one width); fills under any affine map.
    let round = r#"stroke="red" stroke-linecap="round" stroke-linejoin="round""#;
    for t in ["scale(4 1)", "skewX(20)", "matrix(1 0 1 1 0 0)"] {
        cap_err(&format!(r#"<path d="M0 0H4" {round} transform="{t}"/>"#), "transform");
        one(&format!(r#"<path d="M0 0H4V4Z" transform="{t}"/>"#));
    }
    let rotated = one(&format!(r#"<path d="M0 0H4" {round} stroke-width="2" transform="rotate(30) scale(-3 3)"/>"#));
    assert!((rotated.stroke_width - 6.0).abs() < 1e-4, "{}", rotated.stroke_width);
}

#[test]
fn every_ok_picture_is_internable_and_out_of_range_geometry_is_an_error() {
    use SvgMarkupError as E;
    assert!(matches!(parse(r#"<circle cx="3e38" r="3e38"/>"#), Err(E::InvalidValue { .. })));
    assert_eq!(parse(r#"<circle cx="9e6" r="9e6"/>"#), Err(E::CoordinateOutOfRange));
    assert_eq!(parse(r#"<path d="M1e5 0H2e5Z" transform="scale(1000)"/>"#), Err(E::CoordinateOutOfRange));
    assert!(matches!(parse(r#"<circle r="-1"/>"#), Err(E::InvalidValue { .. })));
    assert!(matches!(parse(r#"<rect width="4" height="4" rx="-1"/>"#), Err(E::InvalidValue { .. })));
    assert!(matches!(parse(r#"<path d="M0 0H1" stroke="red" stroke-width="-1"/>"#), Err(E::InvalidValue { .. })));
    // `rx="auto"` is "not given": `ry` alone rounds both.
    let auto = one(r#"<rect width="10" height="10" rx="auto" ry="2"/>"#);
    assert_eq!(auto.path[0], VectorPathCmd::MoveTo(2.0, 0.0));
    // Path data over its byte or command cap is rejected, never drawn truncated.
    let long = format!(r#"<path d="M0 0{}"/>"#, " L1 1".repeat(MAX_SVG_PATH_COMMANDS));
    assert_eq!(parse(&long), Err(E::TooLarge));
    let huge = format!(r#"<path d="M0 0{}"/>"#, " ".repeat(MAX_SVG_PATH_INPUT_BYTES));
    assert_eq!(parse(&huge), Err(E::TooLarge));
    let at_cap = format!(r#"<path d="M0 0{}"/>"#, " L1 1".repeat(MAX_SVG_PATH_COMMANDS - 1));
    assert_eq!(one(&at_cap).path.len(), MAX_SVG_PATH_COMMANDS);
    // A hidden root draws nothing.
    let hidden = SvgPicture::from_markup(&format!(r#"<svg {NS} viewBox="0 0 1 1" display="none"><path d="M0 0H1V1Z"/></svg>"#));
    assert!(hidden.expect("hidden root").shapes().is_empty());
}

#[test]
fn geometry_elements_build_exact_outlines() {
    let rect = one(r#"<rect x="2" y="3" width="10" height="6"/>"#);
    let pts: Vec<_> = rect.path.iter().map(|c| end(*c)).collect();
    assert_eq!(&pts[..4], &[(2.0, 3.0), (12.0, 3.0), (12.0, 9.0), (2.0, 9.0)]);
    // Rounded: `rx` alone sets `ry`, both clamp to half the side; four corner arcs.
    let rounded = one(r#"<rect width="10" height="6" rx="5"/>"#);
    assert_eq!(rounded.path[0], VectorPathCmd::MoveTo(5.0, 0.0));
    let cubics = rounded.path.iter().filter(|c| matches!(c, VectorPathCmd::CubicTo(..))).count();
    assert_eq!(cubics, 4);
    assert!(near(end(rounded.path[2]), (10.0, 3.0)), "clamped ry = 3");
    // Circle / ellipse: closed, starting at the rightmost point.
    let c = one(r#"<circle cx="11" cy="11" r="8"/>"#);
    assert_eq!((c.path[0], c.path.len()), (VectorPathCmd::MoveTo(19.0, 11.0), 6));
    let e = one(r#"<ellipse cx="12" cy="12" rx="10" ry="4"/>"#);
    // Clockwise on screen: right → bottom → left → top, one quarter cubic each.
    let quarters: Vec<_> = e.path[1..5].iter().map(|c| end(*c)).collect();
    for (got, want) in quarters.iter().zip([(12.0, 16.0), (2.0, 12.0), (12.0, 8.0), (22.0, 12.0)]) {
        assert!(near(*got, want), "{got:?} != {want:?}");
    }
    // Line: never filled; polyline open; polygon closed; a trailing odd coordinate is dropped.
    let line = one(r#"<line x1="1" y1="2" x2="3" y2="4" stroke="red" stroke-linecap="round"/>"#);
    assert_eq!((line.fill, line.path.len()), (None, 2));
    let poly = one(r#"<polyline points="1,1 5 5,9 1 7" fill="none" stroke="red" style="stroke-linecap: round; stroke-linejoin: round"/>"#);
    assert_eq!(poly.path.len(), 3);
    assert_eq!(*one(r#"<polygon points="1 1 5 5 9 1"/>"#).path.last().expect("closed"), VectorPathCmd::Close);
    // Zero-size and missing geometry render nothing; so do unpainted shapes.
    let empty = parse(
        r#"<rect width="0" height="5"/><circle r="0"/><ellipse rx="3"/><path/><polygon points=""/>
           <path d="M0 0H4V4Z" fill="none"/><path d="M0 0H4" stroke="red" stroke-width="0" fill="none"/>"#,
    )
    .expect("valid");
    assert!(empty.shapes().is_empty());
}

#[test]
fn transforms_compose_left_to_right_and_scale_strokes() {
    let s = one(r#"<g transform="translate(10 20)"><path d="M1 1L2 2" stroke="red" stroke-linecap="round" stroke-width="2" transform="scale(3)"/></g>"#);
    assert_eq!(s.path[0], VectorPathCmd::MoveTo(13.0, 23.0));
    assert_eq!(s.path[1], VectorPathCmd::LineTo(16.0, 26.0));
    assert!((s.stroke_width - 6.0).abs() < 1e-5);
    let r = one(r#"<path d="M12 2L13 2" transform="rotate(90 12 12)"/>"#);
    assert!(near(end(r.path[0]), (22.0, 12.0)), "{:?}", r.path[0]);
    let m = one(r#"<path d="M1 1" transform="matrix(1,0,0,1,5,6) skewX(0), skewY(0)"/>"#);
    assert!(near(end(m.path[0]), (6.0, 7.0)));
    for bad in ["rotate(", "spin(3)", "scale(1 2 3)", "translate 3", "scale(1e38) scale(1e38)"] {
        let err = parse(&format!(r#"<path d="M0 0H1V1Z" transform="{bad}"/>"#)).expect_err(bad);
        assert!(matches!(err, SvgMarkupError::InvalidValue { ref attribute, .. } if attribute == "transform"), "{bad}: {err}");
    }
}

#[test]
fn view_box_fallbacks_metadata_and_foreign_namespaces() {
    let sized = SvgPicture::from_markup(&format!(r#"<svg {NS} width="48px" height="32"><path d="M0 0H1V1Z"/></svg>"#))
        .expect("width/height fallback");
    assert_eq!(sized.view_box, (0.0, 0.0, 48.0, 32.0));
    let editor = SvgPicture::from_markup(&format!(
        r#"<?xml version="1.0"?><!-- exported -->
        <svg {NS} xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" viewBox="0,0,10,10"
             inkscape:version="1.3" data-name="x" aria-hidden="true" preserveAspectRatio="xMidYMid meet">
          <title>Icon</title><desc>d</desc><metadata/><defs><linearGradient id="g"/></defs>
          <inkscape:namedview/>
          <g display="none"><text>hidden is skipped</text></g>
          <path id="p" class="c" d="M0 0H1V1Z"/>
        </svg>"#
    ))
    .expect("editor export");
    assert_eq!(editor.shapes().len(), 1);
}

#[test]
fn everything_that_would_render_differently_is_rejected() {
    use SvgMarkupError as E;
    let unsupported_attr = |body: &str, attr: &str| {
        let err = parse(body).expect_err(body);
        assert!(matches!(&err, E::UnsupportedAttribute { attribute, .. } if attribute == attr), "{body}: {err}");
    };
    unsupported_attr(r#"<path d="M0 0H1V1Z" style="transform: scale(2)"/>"#, "transform");
    for el in ["text", "image", "svg", "mask", "pattern", "foreignObject"] {
        let err = parse(&format!("<{el}/>")).expect_err(el);
        assert_eq!(err, E::UnsupportedElement(el.to_owned()));
    }
    let invalid = |body: &str, attr: &str| {
        let err = parse(body).expect_err(body);
        assert!(matches!(&err, E::InvalidValue { attribute, .. } if attribute == attr), "{body}: {err}");
    };
    invalid(r#"<path d="M0 0H1V1Z" fill="url(#missing)"/>"#, "fill");
    invalid(r#"<path d="M0 0H1V1Z" clip-path="url(#missing)"/>"#, "clip-path");
    invalid(r#"<path d="M0 0H1V1Z" filter="url(#missing)"/>"#, "filter");
    invalid(r##"<path d="M0 0H1V1Z" fill="#12345"/>"##, "fill");
    invalid(r#"<path d="M0 0H1V1Z" fill="rgb(1,2)"/>"#, "fill");
    invalid(r#"<path d="M0 0H1V1Z" fill="notacolor"/>"#, "fill");
    invalid(r#"<path d="M0 0H1" stroke-linecap="pointy"/>"#, "stroke-linecap");
    invalid(r#"<path d="M0 0H1V1Z" fill-rule="odd"/>"#, "fill-rule");
    invalid(r#"<circle r="1em"/>"#, "r");
    invalid(r#"<polygon points="1 1 x 2"/>"#, "points");
    invalid(r#"<g color="none"/>"#, "color");
    invalid(r#"<path d="M0 0H1V1Z" style="fill"/>"#, "style");
    let root = |svg: &str| SvgPicture::from_markup(svg).expect_err(svg);
    assert_eq!(root(&format!(r#"<svg {NS}/>"#)), E::MissingViewBox);
    assert!(matches!(root(&format!(r#"<svg {NS} viewBox="0 0 -1 5"/>"#)), E::InvalidValue { .. }));
    assert!(matches!(root(&format!(r#"<svg {NS} viewBox="0 0 24"/>"#)), E::InvalidValue { .. }));
    assert!(matches!(root(&format!(r#"<svg {NS} viewBox="0 0 1 1" preserveAspectRatio="none"/>"#)), E::UnsupportedAttribute { .. }));
    assert_eq!(root(r#"<html xmlns="http://www.w3.org/1999/xhtml"/>"#), E::NotSvg);
    assert_eq!(root(r#"<svg xmlns="urn:not-svg" viewBox="0 0 1 1"/>"#), E::NotSvg);
    assert!(matches!(root("<svg viewBox='0 0 1 1'><path></svg>"), E::Xml(_)));
    assert!(matches!(root("not xml"), E::Xml(_)));
    assert!(matches!(
        root(r#"<!DOCTYPE svg [<!ENTITY a "aaaa">]><svg viewBox="0 0 1 1">&a;</svg>"#),
        E::Xml(_)
    ));
}

#[test]
fn adversarial_sizes_and_mutations_never_panic() {
    assert_eq!(SvgPicture::from_markup(&" ".repeat(MAX_SVG_MARKUP_BYTES + 1)), Err(SvgMarkupError::TooLarge));
    let deep = format!("{}{}", "<g>".repeat(200), "</g>".repeat(200));
    assert_eq!(parse(&deep), Err(SvgMarkupError::TooLarge));
    let many = r#"<path d="M0 0H1V1Z"/>"#.repeat(5000);
    assert_eq!(parse(&many), Err(SvgMarkupError::TooLarge));
    // Deterministic byte mutations of a real icon: every outcome is Ok or a typed error.
    let base = LUCIDE_HOUSE.as_bytes();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..4000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let mut bytes = base.to_vec();
        let at = (seed >> 33) as usize % bytes.len();
        bytes[at] = b"<>/=\"' -.0aAzZ#e"[(seed >> 13) as usize % 16];
        if let Ok(s) = std::str::from_utf8(&bytes)
            && let Ok(pic) = SvgPicture::from_markup(s)
        {
            let mut words = Vec::new();
            assert!(pic.write_words(&mut words), "an Ok picture the store cannot intern: {s}");
        }
    }
}

#[test]
fn filter_drop_shadow_offset_respects_rotation_and_primitive_order() {
    // 1. 90° rotation transforms feDropShadow (dx=4, dy=0) via linear matrix -> (0, 4).
    let rotated = parse(
        r##"<defs>
            <filter id="ds"><feDropShadow dx="4" dy="0" stdDeviation="2" flood-color="#000"/></filter>
        </defs>
        <g transform="rotate(90)" filter="url(#ds)"><rect x="0" y="0" width="8" height="8" fill="#f00"/></g>"##,
    )
    .expect("rotated drop shadow");
    let items = rotated.items();
    let [nativeview_svg::SvgItem::Layer { effect, .. }] = items.as_ref() else {
        panic!("expected single Layer, got {:?}", items);
    };
    let sh = effect.drop_shadow.expect("drop shadow");
    assert!(sh.dx.abs() < 1e-4 && (sh.dy - 4.0).abs() < 1e-4, "got ({}, {})", sh.dx, sh.dy);
    assert!((sh.sigma - 2.0).abs() < 1e-4);

    // 2. Repeated <feGaussianBlur> combines in quadrature (hypot(3, 4) == 5, not max == 4).
    let quad = parse(
        r##"<defs>
            <filter id="b"><feGaussianBlur stdDeviation="3"/><feGaussianBlur stdDeviation="4"/></filter>
        </defs>
        <rect x="2" y="2" width="10" height="10" fill="#f00" filter="url(#b)"/>"##,
    )
    .expect("quadrature blur");
    let q_items = quad.items();
    let [nativeview_svg::SvgItem::Layer { effect: q_eff, .. }] = q_items.as_ref() else {
        panic!("expected single blur Layer, got {:?}", q_items);
    };
    assert!((q_eff.blur_sigma - 5.0).abs() < 1e-4, "got {}", q_eff.blur_sigma);

    // 3. <feDropShadow> followed by <feGaussianBlur> nests outer blur around inner drop shadow.
    let nested = parse(
        r##"<defs>
            <filter id="sb">
                <feDropShadow dx="2" dy="3" stdDeviation="1" flood-color="#000"/>
                <feGaussianBlur stdDeviation="2.5"/>
            </filter>
        </defs>
        <g filter="url(#sb)"><rect x="2" y="2" width="10" height="10" fill="#0f0"/></g>"##,
    )
    .expect("drop_shadow -> blur");
    let n_items = nested.items();
    let [nativeview_svg::SvgItem::Layer { effect: outer, children }] = n_items.as_ref() else {
        panic!("expected outer Layer, got {:?}", n_items);
    };
    assert!((outer.blur_sigma - 2.5).abs() < 1e-4 && outer.drop_shadow.is_none());
    let [nativeview_svg::SvgItem::Layer { effect: inner, .. }] = children.as_ref() else {
        panic!("expected inner Layer, got {:?}", children);
    };
    assert_eq!(inner.blur_sigma, 0.0);
    let inner_sh = inner.drop_shadow.expect("inner drop shadow");
    assert!((inner_sh.dx - 2.0).abs() < 1e-4 && (inner_sh.dy - 3.0).abs() < 1e-4);
}

#[test]
fn empty_clip_path_clips_out_entire_target() {
    for body in [
        r##"<defs><clipPath id="e"/></defs><rect x="0" y="0" width="10" height="10" clip-path="url(#e)"/>"##,
        r##"<defs><clipPath id="e"/></defs><g clip-path="url(#e)"><rect x="0" y="0" width="10" height="10"/></g>"##,
        r##"<defs><clipPath id="e"/><rect id="r" x="0" y="0" width="10" height="10"/></defs><use href="#r" clip-path="url(#e)"/>"##,
    ] {
        let pic = parse(body).expect("empty clipPath must parse");
        assert_eq!(pic.shape_count(), 0, "empty clipPath must emit zero shapes: {body}");
        assert!(pic.items().is_empty(), "empty clipPath must emit zero items: {body}");
    }
    let root_clipped = SvgPicture::from_markup(&format!(
        r#"<svg {NS} viewBox="0 0 24 24" clip-path="url(#e)"><defs><clipPath id="e"/></defs><rect width="10" height="10"/></svg>"#
    ))
    .expect("root empty clipPath");
    assert_eq!(root_clipped.shape_count(), 0);
}

#[test]
fn inline_style_opacity_overrides_opacity_attribute() {
    // Shape: style="opacity: 0.8" overrides opacity="0.5" -> alpha = round(255 * 0.8) = 204 (not 102).
    let shape = one(r##"<rect x="0" y="0" width="10" height="10" fill="#ff0000" opacity="0.5" style="opacity: 0.8"/>"##);
    assert_eq!(shape.fill, fixed(ColorRgba::rgba(255, 0, 0, 204)));

    // Group: style="opacity: 0.8" overrides opacity="0.5" on the isolated Layer.
    let grp = parse(r##"<g opacity="0.5" style="opacity: 0.8"><rect x="0" y="0" width="10" height="10" fill="#ff0000"/></g>"##)
        .expect("group style opacity override");
    let items = grp.items();
    let [nativeview_svg::SvgItem::Layer { effect, .. }] = items.as_ref() else {
        panic!("expected Layer, got {:?}", items);
    };
    assert!((effect.opacity - 0.8).abs() < 1e-4, "got {}", effect.opacity);
}

#[test]
fn emit_svg_preserves_foreground_morphology_and_blur_with_spread_drop_shadow() {
    use nativeview_svg::{
        DropShadow, LayerEffect, MorphologyEffect, MorphologyOperator, SvgItem,
        VectorPathCmd, VectorShape,
    };
    let rect = vec![
        VectorPathCmd::MoveTo(5.0, 5.0),
        VectorPathCmd::LineTo(25.0, 5.0),
        VectorPathCmd::LineTo(25.0, 25.0),
        VectorPathCmd::LineTo(5.0, 25.0),
        VectorPathCmd::Close,
    ];
    let pic = SvgPicture::from_items(
        (0.0, 0.0, 40.0, 40.0),
        vec![SvgItem::Layer {
            effect: LayerEffect {
                opacity: 1.0,
                blur_sigma: 1.5,
                morphology: Some(MorphologyEffect {
                    operator: MorphologyOperator::Dilate,
                    rx: 2.0,
                    ry: 2.0,
                }),
                drop_shadow: Some(DropShadow {
                    dx: 2.0,
                    dy: 3.0,
                    sigma: 1.0,
                    color: ColorRgba::rgba(0, 0, 0, 128),
                }),
                shadow_spread: 2.0,
            },
            children: vec![SvgItem::Shape(VectorShape::filled(
                rect,
                ColorRgba::rgba(255, 0, 0, 255),
            ))]
            .into(),
        }],
    );
    let svg = pic.to_inline_svg_html(40.0, 40.0, None);
    assert!(svg.contains("result=\"_nv_fg\""), "foreground filter must tag _nv_fg:\n{svg}");
    assert!(svg.contains("<feMorphology in=\"_nv_fg\" operator=\"dilate\""), "spread must read _nv_fg:\n{svg}");
    assert!(svg.contains("<feMergeNode in=\"_nv_fg\"/>"), "merge must keep _nv_fg on top:\n{svg}");
}
