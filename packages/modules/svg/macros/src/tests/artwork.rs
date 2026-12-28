//! Exercise file intake and host lowering with generated artwork, without storing large assets.

use super::{AppFonts, SvgMarkupError, SvgPicture, bake_source};
use nativeview_store::FlatResource;
use nativeview_svg::macro_support::{MAX_SVG_FILE_BYTES, MAX_XML_DEPTH, MAX_XML_NODES};
use nativeview_svg::{
    ColorRgba, MAX_SVG_CMDS, MAX_SVG_MARKUP_BYTES, MAX_SVG_OPS, MAX_SVG_PATH_COMMANDS,
    MAX_SVG_SHAPES, Paint, SvgItem, VectorPathCmd,
};

const SVG11: &str = r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN"
    "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">"#;

fn padded(markup: &str, bytes: usize) -> String {
    format!("{markup}{}", " ".repeat(bytes - markup.len()))
}

fn picture(name: &str, markup: &str) -> SvgPicture {
    let baked = bake_source(name, markup).expect("local artwork must bake");
    assert!(SvgPicture::validate(&baked.words));
    SvgPicture::from_words(&baked.words).expect("canonical picture")
}

#[test]
fn large_svg11_artwork_preserves_every_path_transform_and_tint() {
    let segments = "L1.125000000 2.250000000 L4.500000000 3.750000000 ".repeat(100);
    let paths = format!(r#"<path d="M1 2 {segments}Z"/>"#).repeat(256);
    let markup = format!(
        r#"<?xml version="1.0"?>
        <!-- export -->{SVG11}
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="-30 12 360 180" enable-background="new">
            <g transform="translate(-12 40)" fill="none" stroke="currentColor"
               stroke-width="1.5" stroke-opacity="0.5">
              <g transform="scale(2 -2)">{paths}</g>
            </g>
        </svg>"#
    );
    assert!((MAX_SVG_MARKUP_BYTES + 1..MAX_SVG_FILE_BYTES).contains(&markup.len()));
    assert_eq!(
        SvgPicture::from_markup(&markup),
        Err(SvgMarkupError::TooLarge)
    );
    let pic = picture("large.svg", &markup);
    assert_eq!(pic.view_box, (-30.0, 12.0, 360.0, 180.0));
    assert!(pic.has_current_color());
    assert_eq!(pic.shape_count(), 256);
    for shape in pic.shapes().iter() {
        assert_eq!(shape.stroke, Some(Paint::CurrentColor { alpha: 128 }));
        assert_eq!(shape.stroke_width, 3.0);
        assert_eq!(shape.fill, None);
        assert_eq!(shape.path.len(), 202);
        assert_eq!(shape.path[0], VectorPathCmd::MoveTo(-10.0, 36.0));
        for &pair in shape.path[1..201].as_chunks::<2>().0 {
            assert_eq!(
                pair,
                [
                    VectorPathCmd::LineTo(-9.75, 35.5),
                    VectorPathCmd::LineTo(-3.0, 32.5),
                ]
            );
        }
        assert_eq!(shape.path[201], VectorPathCmd::Close);
    }
}

#[test]
fn css_viewport_fit_is_removed_from_paths_clips_and_strokes() {
    let markup = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-12,20,60,40" width="300" height="160">
        <style>.edge {stroke:currentColor; stroke-width:1.5; fill:#01fe02}</style>
        <defs><clipPath id="crop"><path d="M0 0 H10 V10 Z"/></clipPath></defs>
        <g transform="translate(-11 21) scale(2)" clip-path="url(#crop)">
            <path class="edge" d="M1 4 L4 3 V7 Z"/>
        </g>
    </svg>"##;
    let small = picture("viewport.svg", markup);
    let large = picture(
        "viewport-large.svg",
        &padded(markup, MAX_SVG_MARKUP_BYTES + 1),
    );
    assert_eq!(small, large);
    assert_eq!(large.view_box, (-12.0, 20.0, 60.0, 40.0));
    let items = large.items();
    let SvgItem::Clip { path, children, .. } = &items[0] else {
        unreachable!("expected a clip");
    };
    assert_eq!(path[0], VectorPathCmd::MoveTo(-11.0, 21.0));
    let SvgItem::Shape(shape) = &children[0] else {
        unreachable!("expected a clipped shape");
    };
    assert_eq!(shape.path[0], VectorPathCmd::MoveTo(-9.0, 29.0));
    assert_eq!(shape.path[1], VectorPathCmd::LineTo(-3.0, 27.0));
    assert_eq!(shape.stroke_width, 3.0);
    assert_eq!(shape.stroke, Some(Paint::CurrentColor { alpha: 255 }));
    assert_eq!(shape.fill, Some(Paint::Color(ColorRgba::rgb(1, 254, 2))));
}

#[test]
fn build_file_limit_is_inclusive_and_counted_before_xml_processing() {
    let graphic = r#"<svg viewBox="1 2 3 4"><path d="M1 2L2 3H1Z" fill="currentColor"/></svg>"#;
    let runtime = padded(graphic, MAX_SVG_MARKUP_BYTES);
    let reference = SvgPicture::from_markup(&runtime).expect("runtime boundary");
    assert_eq!(picture("boundary.svg", &runtime), reference);
    let with_header = format!("{SVG11}{graphic}");
    assert!(matches!(
        SvgPicture::from_markup(&with_header),
        Err(SvgMarkupError::Xml(_))
    ));
    let mut at_limit = padded(&with_header, MAX_SVG_FILE_BYTES);
    assert_eq!(picture("maximum.svg", &at_limit), reference);
    at_limit.push(' ');
    let e = bake_source("over-limit.svg", &at_limit).expect_err("one extra source byte");
    assert!(
        e.contains("over-limit.svg") && e.contains(&MAX_SVG_FILE_BYTES.to_string()),
        "{e}"
    );
}

#[test]
fn only_the_public_svg11_prolog_is_ignored_offline() {
    let graphic = r#"<svg viewBox="1 2 3 4"><path d="M1 2L2 3H1Z"/></svg>"#;
    let prolog = format!(
        "\u{feff}<?xml version='1.0'?>\r\n<!-- note --><?export version='1'?>\n{}",
        SVG11.replace('"', "'")
    );
    let pic = picture("prolog.svg", &format!("{prolog}{graphic}"));
    assert_eq!(pic, SvgPicture::from_markup(graphic).expect("plain markup"));
    for dtd in [
        r#"<!DOCTYPE svg SYSTEM "file:///unavailable.dtd">"#.to_owned(),
        SVG11.replace("http://www.w3.org", "https://example.invalid"),
        SVG11.replace('>', r#" [<!ENTITY x "red">]>"#),
        format!("{SVG11}{SVG11}"),
        r#"<!DOCTYPE svg [<!ENTITY e SYSTEM "file:///unavailable">]>"#.to_owned(),
    ] {
        for size in [1024, MAX_SVG_MARKUP_BYTES + 1] {
            let markup = padded(&format!("{dtd}{graphic}"), size);
            let e = bake_source("doctype.svg", &markup).expect_err("DTD must remain disabled");
            assert!(e.contains("doctype.svg") && e.contains("DTD"), "{e}");
        }
    }
}

#[test]
fn invalid_large_documents_report_the_file_and_the_reason() {
    let groups = MAX_XML_DEPTH + 1;
    let xml = |body: &str| format!(r#"<svg viewBox="0 0 10 10">{body}</svg>"#);
    for (markup, reason) in [
        ("<svg><path></svg>".to_owned(), "malformed SVG markup"),
        ("<html/>".to_owned(), "root element"),
        (r#"<svg viewBox="0 0 -2 5"/>"#.to_owned(), "viewBox"),
        (xml(r#"<image href="file:///absent.png"/>"#), "<image>"),
        (
            xml(r#"<use href="https://example.invalid/icon.svg#p"/>"#),
            "external SVG reference",
        ),
        (
            xml(&format!(
                "{}{}",
                "<g>".repeat(groups),
                "</g>".repeat(groups)
            )),
            "nesting",
        ),
        (xml(&"<g/>".repeat(MAX_XML_NODES as usize)), "nodes"),
        (
            xml(&r#"<path d="M0 0 H1 V1 Z"/>"#.repeat(MAX_SVG_SHAPES + 1)),
            "shape",
        ),
        (
            xml(&format!(
                r#"<path d="M0 0 {}"/>"#,
                "L1 0 L0 1 ".repeat(MAX_SVG_CMDS / 2)
            )),
            "command",
        ),
    ] {
        let large = padded(&markup, MAX_SVG_MARKUP_BYTES + 1);
        let e = bake_source("invalid-large.svg", &large).expect_err(reason);
        assert!(e.contains("invalid-large.svg"), "{e}");
        if matches!(reason, "nodes" | "nesting" | "shape" | "command") {
            assert!(e.contains("limit"), "{e}");
            let fallback = crate::lower::lower_via_usvg(&large, &AppFonts::of("".as_ref())).expect_err(reason);
            assert!(fallback.contains(reason), "{reason}: {fallback}");
        } else {
            assert!(e.contains(reason), "{e}");
        }
    }
    let e = bake_source("invalid-encoding.svg", [0xff]).expect_err("not UTF-8");
    assert!(
        e.contains("invalid-encoding.svg") && e.contains("utf-8"),
        "{e}"
    );
}

#[test]
fn runtime_byte_boundary_never_changes_color_or_geometry() {
    let xml = r##"<svg viewBox="-8 2 4 4" color="inherit">
        <path d="M-8 2L-6 2L-7 6Z" fill="current&#67;olor" stroke="cuRRENTcolor"/>
        <path d="M-7 2L-6 2L-7 4Z" color="#ff0000" fill="currentColor"/>
    </svg>"##;
    let expected = SvgPicture::from_markup(xml).expect("native SVG grammar");
    for len in [MAX_SVG_MARKUP_BYTES, MAX_SVG_MARKUP_BYTES + 1] {
        let p = picture("colors.svg", &padded(xml, len));
        assert_eq!(p, expected);
        assert_eq!(p.shapes()[0].fill, Some(Paint::CurrentColor { alpha: 255 }));
        assert_eq!(
            p.shapes()[0].stroke,
            Some(Paint::CurrentColor { alpha: 255 })
        );
        assert_eq!(
            p.shapes()[1].fill,
            Some(Paint::Color(ColorRgba::rgb(255, 0, 0)))
        );
    }
}

#[test]
fn fallback_respects_inherited_and_fixed_colors_without_rewriting_references() {
    for color in [
        r#"color="inherit""#,
        r#"color="currentColor""#,
        r#"style="color: currentColor""#,
    ] {
        let markup = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="1 2 4 4" {color}>
              <style>.edge {{ stroke: currentColor }}</style>
              <defs><path id="cuRRENTcolor" d="M1 2L5 2L3 6Z" fill="current&#67;olor"/></defs>
              <use href="#cuRRENTcolor" class="edge"/>
              <path d="M1 2L5 2L3 6Z" style="fill: cuRRENTcolor;stroke: currentColor"/>
              <g color="#12ab34"><path d="M1 2L5 2L3 6Z" color="currentColor" fill="currentColor"/></g>
            </svg>"##
        );
        let p = picture("inherited.svg", &markup);
        let shapes = p.shapes();
        assert_eq!(shapes.len(), 3);
        for shape in &shapes[..2] {
            assert_eq!(
                shape.fill,
                Some(Paint::CurrentColor { alpha: 255 }),
                "{color}"
            );
            assert_eq!(
                shape.stroke,
                Some(Paint::CurrentColor { alpha: 255 }),
                "{color}"
            );
        }
        assert_eq!(
            shapes[2].fill,
            Some(Paint::Color(ColorRgba::rgb(18, 171, 52)))
        );
    }
}

#[test]
fn local_paths_use_the_picture_limits_without_relaxing_the_runtime_parser() {
    for commands in [MAX_SVG_PATH_COMMANDS + 1, MAX_SVG_CMDS, MAX_SVG_CMDS + 1] {
        let data = "L1 0L0 1".repeat((commands - 1) / 2);
        let end = if commands.is_multiple_of(2) { "Z" } else { "" };
        let path = format!(r#"<svg viewBox="0 0 10 10"><path d="M0 0{data}{end}"/></svg>"#);
        assert!(path.len() < MAX_SVG_MARKUP_BYTES);
        assert_eq!(
            SvgPicture::from_markup(&path),
            Err(SvgMarkupError::TooLarge)
        );
        if commands <= MAX_SVG_CMDS {
            let p = picture("path.svg", &path);
            assert_eq!(p.shapes()[0].path.len(), commands);
        } else {
            let e = bake_source("path.svg", path).expect_err("one over the wire limit");
            assert!(e.contains("limit"), "{e}");
        }
    }
}

#[test]
fn repeated_clip_geometry_is_charged_to_the_picture_budget_in_both_parsers() {
    let path = "L1 0L0 1".repeat(MAX_SVG_CMDS / 2 - 1);
    let copies = r##"<g clip-path="url(#c)"><path d="M0 0 H1 V1 Z"/></g>"##
        .repeat(MAX_SVG_OPS / MAX_SVG_CMDS + 1);
    for css in ["", "<style>path { fill: blue }</style>"] {
        let xml = format!(
            r#"<svg viewBox="0 0 2 2">{css}<defs><clipPath id="c"><path d="M0 0{path}Z"/></clipPath></defs>{copies}</svg>"#
        );
        let e = bake_source("many-clips.svg", xml).expect_err("expanded picture is too large");
        assert!(e.contains("many-clips.svg") && e.contains("limit"), "{e}");
    }
}

#[test]
fn fallback_keeps_non_default_viewport_alignment() {
    for (mode, first_x, last_x) in [
        ("xMinYMin meet", 0.0, 100.0),
        ("xMaxYMid meet", 100.0, 200.0),
        ("none", 0.0, 200.0),
    ] {
        let xml = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"
            viewBox="0 0 100 100" preserveAspectRatio="{mode}">
            <path d="M0 0 H100 V100 Z"/></svg>"#
        );
        let art = picture("alignment.svg", &xml);
        assert_eq!(art.view_box, (0.0, 0.0, 200.0, 100.0), "{mode}");
        let path = &art.shapes()[0].path;
        assert_eq!(path[0], VectorPathCmd::MoveTo(first_x, 0.0), "{mode}");
        assert_eq!(path[1], VectorPathCmd::LineTo(last_x, 0.0), "{mode}");
    }
}

#[test]
fn fallback_preserves_tint_in_decoded_css_and_presentation_attributes() {
    for (root, style, inline) in [
        ("", "", r#"style="stroke:current&#67;olor""#),
        ("", "", r#"style="STROKE: currentcolor !important""#),
        (r#"color="INHERIT""#, "", r#"stroke="currentColor""#),
        ("", ".edge { stroke: currentcolor }", ""),
        ("", ".edge { stroke: current&#67;olor }", ""),
        ("", ".edge { STROKE: CuRrEnTcOlOr !important; }", ""),
        ("", "<![CDATA[.edge { stroke: currentcolor }]]>", ""),
    ] {
        let xml = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" {root}>
            <style>.edge {{fill:none}} {style}</style>
            <path class="edge" {inline} d="M1 1L4 5L8 9Z" />
            <path class="red" d="M0 0H1V1Z" fill="red"/>
        </svg>"#
        );
        let art = picture("css-tint.svg", &xml);
        assert_eq!(art.shapes().len(), 2, "{xml}");
        assert_eq!(
            art.shapes()[0].stroke,
            Some(Paint::CurrentColor { alpha: 255 }),
            "{xml}"
        );
        assert_eq!(
            art.shapes()[1].fill,
            Some(Paint::Color(ColorRgba::rgb(255, 0, 0))),
            "{xml}"
        );
    }
}

#[test]
fn fallback_fits_default_spelling_and_clips_slices_to_their_viewport() {
    let source = |mode: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg"
        width="200" height="100" viewBox="0 0 100 100" preserveAspectRatio="{mode}">
        <style>.box {{ fill: red }}</style>
        <path class="box" d="M0 0H100V100H0Z"/></svg>"#
        )
    };
    for mode in [
        "xMidYMid  meet",
        "defer xMidYMid",
        "xMidYMid\tmeet",
        "defer  xMidYMid  meet",
    ] {
        let p = picture("centered.svg", &source(mode));
        assert_eq!(p.view_box, (0.0, 0.0, 100.0, 100.0), "{mode}");
        assert_eq!(p.shapes()[0].path[0], VectorPathCmd::MoveTo(0.0, 0.0));
    }
    for (mode, top) in [
        ("xMinYMin slice", 0.0),
        ("xMidYMid slice", -50.0),
        ("defer xMaxYMax slice", -100.0),
    ] {
        let p = picture("slice.svg", &source(mode));
        assert_eq!(p.view_box, (0.0, 0.0, 200.0, 100.0), "{mode}");
        let items = p.items();
        let [SvgItem::Clip { path, children, .. }] = items.as_ref() else {
            panic!("slice must clip at the fitted viewport for {mode}");
        };
        use VectorPathCmd::{Close, LineTo, MoveTo};
        assert_eq!(
            path.as_ref(),
            &[
                MoveTo(0.0, 0.0),
                LineTo(200.0, 0.0),
                LineTo(200.0, 100.0),
                LineTo(0.0, 100.0),
                Close
            ]
        );
        let [SvgItem::Shape(shape)] = children.as_ref() else {
            panic!("missing sliced art")
        };
        assert_eq!(shape.path[0], MoveTo(0.0, top), "{mode}");
        assert_eq!(shape.path[2], LineTo(200.0, top + 200.0), "{mode}");
    }
}

#[test]
fn canonical_decoded_css_does_not_rewrite_the_xml() {
    for paint in [
        "<![CDATA[.edge { fill: currentColor }]]>",
        ".edge { fill: current&#67;olor }",
    ] {
        let xml = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
            <style>{paint}</style><path d="M0 0H1V1Z" class="edge"/></svg>"#
        );
        let doc = usvg::roxmltree::Document::parse(&xml).unwrap();
        assert!(crate::css_paint::normalize(&doc).rewritten.is_none());
        assert!(picture("unchanged.svg", &xml).has_current_color());
    }
}

#[test]
fn fe_morphology_edge_cases_erode_spread_and_bounds_rejection() {
    use nativeview_svg::{MAX_SVG_MORPHOLOGY_RADIUS, MorphologyOperator};
    let lower = |defs: &str| {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs>{defs}</defs><g filter="url(#f)"><rect x="10" y="10" width="40" height="40" fill="#ff0000"/></g></svg>"##
        );
        crate::lower::lower_via_usvg(&svg, &AppFonts::of("".as_ref()))
    };
    // Negative spread via erode on SourceAlpha lowers cleanly.
    let pic = lower(
        r##"<filter id="f"><feMorphology in="SourceAlpha" operator="erode" radius="2" result="sh"/><feOffset in="sh" dx="0" dy="3" result="o"/><feGaussianBlur in="o" stdDeviation="2" result="b"/><feFlood flood-color="#000000" flood-opacity="0.6" result="fl"/><feComposite in="fl" in2="b" operator="in" result="c"/><feMerge><feMergeNode in="c"/><feMergeNode in="SourceGraphic"/></feMerge></filter>"##,
    )
    .expect("erode shadow spread must lower");
    let pic_items = pic.items();
    let [SvgItem::Layer { effect, .. }] = pic_items.as_ref() else {
        panic!("expected single layer");
    };
    assert!(effect.drop_shadow.is_some());
    assert!((effect.shadow_spread - (-2.0)).abs() < 1e-3);

    // Zero-radius morphology is a no-op (produces no morphology effect).
    let noop = lower(r##"<filter id="f"><feMorphology operator="dilate" radius="0"/></filter>"##)
        .expect("zero-radius morphology lowers as no-op");
    assert!(!matches!(noop.items().as_ref(), [SvgItem::Layer { effect, .. }] if effect.morphology.is_some()));

    // Anisotropic foreground morphology preserves distinct rx / ry.
    let aniso = lower(r##"<filter id="f"><feMorphology operator="erode" radius="1 3"/></filter>"##)
        .expect("anisotropic foreground morphology must lower");
    let aniso_items = aniso.items();
    let [SvgItem::Layer { effect: ae, .. }] = aniso_items.as_ref() else {
        panic!("expected morphology layer");
    };
    let m = ae.morphology.expect("morphology effect");
    assert_eq!(m.operator, MorphologyOperator::Erode);
    assert!((m.rx - 1.0).abs() < 1e-3 && (m.ry - 3.0).abs() < 1e-3);

    // Oversized radius and anisotropic shadow spread must be rejected cleanly.
    let too_big = MAX_SVG_MORPHOLOGY_RADIUS + 4.0;
    assert!(lower(&format!(r##"<filter id="f"><feMorphology operator="dilate" radius="{too_big}"/></filter>"##)).is_err());
    assert!(
        lower(
            r##"<filter id="f"><feMorphology in="SourceAlpha" operator="dilate" radius="1 4" result="s"/><feMerge><feMergeNode in="s"/><feMergeNode in="SourceGraphic"/></feMerge></filter>"##
        )
        .is_err()
    );
}
