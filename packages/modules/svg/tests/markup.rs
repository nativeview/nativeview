//! `SvgPicture::from_markup`: real icon files, inheritance, geometry elements, transforms, and
//! the strict rejection of everything that would render differently than written.

use nve_svg::{
    ColorRgba, FillRule, SvgMarkupError, SvgPicture, VectorPathCmd, VectorShape, MAX_SVG_MARKUP_BYTES,
};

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
    assert_eq!(pic.shapes.len(), 1, "{body}");
    pic.shapes[0].clone()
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
    assert_eq!(pic.view_box, (0.0, 0.0, 24.0, 24.0));
    assert_eq!(pic.shapes.len(), 2);
    for s in pic.shapes.iter() {
        assert_eq!((s.fill, s.stroke, s.stroke_width), (None, Some(ColorRgba::BLACK), 2.0));
    }
    // Door: `a1 1 0 0 0-1-1` is a single quarter cubic ending exactly at (14, 12).
    let door = &pic.shapes[0].path;
    assert_eq!(door[0], VectorPathCmd::MoveTo(15.0, 21.0));
    assert!(matches!(door[2], VectorPathCmd::CubicTo(..)) && end(door[2]) == (14.0, 12.0));
    assert_eq!(*pic.shapes[1].path.last().expect("closed"), VectorPathCmd::Close);
    // The web output keeps the native renderers' round caps / joins.
    let html = pic.to_inline_svg_html(24.0, 24.0, Some(ColorRgba::rgb(1, 2, 3)));
    assert!(html.contains(r##"stroke="#010203""##) && html.contains(r#"stroke-linecap="round""#));
    // Parsing is deterministic: same markup, same content hash.
    assert_eq!(SvgPicture::from_markup(LUCIDE_HOUSE).expect("again").content_hash, pic.content_hash);
}

#[test]
fn inheritance_style_attribute_color_and_opacity() {
    let pic = parse(
        r##"<g fill="#f00" stroke="rgb(0, 0, 255)" stroke-width="3" color="#00ff00">
              <path d="M0 0H4V4Z"/>
              <path d="M0 0H4V4Z" fill="currentColor" fill-opacity="50%"/>
              <path d="M0 0H4V4Z" style="fill: none; stroke: #0f08; stroke-width: 1.5px"/>
              <g fill-rule="evenodd" stroke="none"><path d="M0 0H4V4Z" fill="rgba(10,20,30,0.25)"/></g>
            </g>"##,
    )
    .expect("valid");
    let s = &pic.shapes;
    assert_eq!((s[0].fill, s[0].stroke, s[0].stroke_width), (Some(ColorRgba::rgb(255, 0, 0)), Some(ColorRgba::rgb(0, 0, 255)), 3.0));
    assert_eq!(s[1].fill, Some(ColorRgba::rgba(0, 255, 0, 128)));
    assert_eq!((s[2].fill, s[2].stroke, s[2].stroke_width), (None, Some(ColorRgba::rgba(0, 255, 0, 136)), 1.5));
    assert_eq!((s[3].fill, s[3].stroke, s[3].fill_rule), (Some(ColorRgba::rgba(10, 20, 30, 64)), None, FillRule::EvenOdd));
    // SVG defaults: black fill, no stroke, nonzero.
    let d = one(r#"<path d="M0 0H4V4Z"/>"#);
    assert_eq!((d.fill, d.stroke, d.fill_rule), (Some(ColorRgba::BLACK), None, FillRule::NonZero));
    // Named, short-hex-with-alpha, transparent.
    assert_eq!(one(r#"<path d="M0 0H1V1Z" fill="Orange"/>"#).fill, Some(ColorRgba::rgb(255, 165, 0)));
    assert_eq!(one(r##"<path d="M0 0H1V1Z" fill="#1238"/>"##).fill, Some(ColorRgba::rgba(0x11, 0x22, 0x33, 0x88)));
    assert_eq!(one(r#"<path d="M0 0H1V1Z" fill="transparent"/>"#).fill, Some(ColorRgba::TRANSPARENT));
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
    let line = one(r#"<line x1="1" y1="2" x2="3" y2="4" stroke="red"/>"#);
    assert_eq!((line.fill, line.path.len()), (None, 2));
    let poly = one(r#"<polyline points="1,1 5 5,9 1 7" fill="none" stroke="red"/>"#);
    assert_eq!(poly.path.len(), 3);
    assert_eq!(*one(r#"<polygon points="1 1 5 5 9 1"/>"#).path.last().expect("closed"), VectorPathCmd::Close);
    // Zero-size and missing geometry render nothing; so do unpainted shapes.
    let empty = parse(
        r#"<rect width="0" height="5"/><circle r="0"/><ellipse rx="3"/><path/><polygon points=""/>
           <path d="M0 0H4V4Z" fill="none"/><path d="M0 0H4" stroke="red" stroke-width="0" fill="none"/>"#,
    )
    .expect("valid");
    assert!(empty.shapes.is_empty());
}

#[test]
fn transforms_compose_left_to_right_and_scale_strokes() {
    let s = one(r#"<g transform="translate(10 20)"><path d="M1 1L2 2" stroke="red" stroke-width="2" transform="scale(3)"/></g>"#);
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
    assert_eq!(editor.shapes.len(), 1);
}

#[test]
fn everything_that_would_render_differently_is_rejected() {
    use SvgMarkupError as E;
    let unsupported_attr = |body: &str, attr: &str| {
        let err = parse(body).expect_err(body);
        assert!(matches!(&err, E::UnsupportedAttribute { attribute, .. } if attribute == attr), "{body}: {err}");
    };
    unsupported_attr(r#"<path d="M0 0H1V1Z" opacity="0.5"/>"#, "opacity");
    unsupported_attr(r#"<path d="M0 0H1" stroke="red" stroke-dasharray="2"/>"#, "stroke-dasharray");
    unsupported_attr(r#"<path d="M0 0H1" stroke="red" stroke-linecap="butt"/>"#, "stroke-linecap");
    unsupported_attr(r#"<g stroke-linejoin="miter"/>"#, "stroke-linejoin");
    unsupported_attr(r#"<path d="M0 0H1V1Z" clip-path="url(#c)"/>"#, "clip-path");
    unsupported_attr(r#"<path d="M0 0H1V1Z" style="opacity: .5"/>"#, "opacity");
    unsupported_attr(r#"<path d="M0 0H1V1Z" style="transform: scale(2)"/>"#, "transform");
    for el in ["text", "use", "image", "linearGradient", "svg", "mask", "foreignObject"] {
        let err = parse(&format!("<{el}/>")).expect_err(el);
        assert_eq!(err, E::UnsupportedElement(el.to_owned()));
    }
    let invalid = |body: &str, attr: &str| {
        let err = parse(body).expect_err(body);
        assert!(matches!(&err, E::InvalidValue { attribute, .. } if attribute == attr), "{body}: {err}");
    };
    invalid(r#"<path d="M0 0H1V1Z" fill="url(#g)"/>"#, "fill");
    invalid(r##"<path d="M0 0H1V1Z" fill="#12345"/>"##, "fill");
    invalid(r#"<path d="M0 0H1V1Z" fill="rgb(1,2)"/>"#, "fill");
    invalid(r#"<path d="M0 0H1V1Z" fill="hotpink"/>"#, "fill");
    invalid(r#"<path d="M0 0H1V1Z" fill-rule="odd"/>"#, "fill-rule");
    invalid(r#"<circle r="1em"/>"#, "r");
    invalid(r#"<polygon points="1 1 x 2"/>"#, "points");
    invalid(r#"<g color="currentColor"/>"#, "color");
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
        if let Ok(s) = std::str::from_utf8(&bytes) {
            let _ = SvgPicture::from_markup(s);
        }
    }
}
