//! Box layout metrics, display vs inline big operators, SVG emission, and XML XSS escaping tests.

use nativeview_math::{
    GlyphStyle, MathBox, MathDisplayMode, MathDrawItem, MathLayoutConfig, MathSvgConfig,
    layout_math, math_svg_string, parse_math, render_math_box_svg_into, render_math_svg,
    tex_to_svg,
};

#[test]
fn display_vs_inline_big_op_layout_differs_in_height() {
    let parsed = parse_math(r"\sum_{i=1}^{n} x_i");
    let display_box = layout_math(
        &parsed.ast,
        &MathLayoutConfig {
            font_size: 20.0,
            display: MathDisplayMode::Display,
        },
    );
    let inline_box = layout_math(
        &parsed.ast,
        &MathLayoutConfig {
            font_size: 20.0,
            display: MathDisplayMode::Inline,
        },
    );
    assert!(
        display_box.height() > inline_box.height(),
        "display sum ({}) should be taller than inline sum ({})",
        display_box.height(),
        inline_box.height()
    );
    assert!(display_box.width > 0.0 && inline_box.width > 0.0);
}

#[test]
fn fraction_radical_delimited_and_accents_emit_vector_primitives() {
    let parsed = parse_math(r"\left(\frac{\sqrt[3]{x + 1}}{\hat{y} + \overline{z}}\right)");
    let laid = layout_math(&parsed.ast, &MathLayoutConfig::default());
    assert!(
        laid.items
            .iter()
            .any(|it| matches!(it, MathDrawItem::Rule { .. }))
    );
    assert!(
        laid.items
            .iter()
            .any(|it| matches!(it, MathDrawItem::Path { .. }))
    );
    assert!(
        laid.items
            .iter()
            .any(|it| matches!(it, MathDrawItem::Glyph { .. }))
    );

    let rendered = render_math_svg(&parsed.ast, &MathSvgConfig::default());
    assert!(rendered.svg.starts_with("<svg "));
    assert!(rendered.svg.ends_with("</svg>"));
    assert!(rendered.svg.contains("<rect "));
    assert!(rendered.svg.contains("<path "));
    assert!(rendered.svg.contains("<text "));
    assert!(rendered.svg.contains("<title>"));
    assert!(rendered.svg.contains(r#"</title><g aria-hidden="true">"#));
    assert!(rendered.svg.ends_with("</g></svg>"));
    assert!(rendered.width > 0.0 && rendered.height > 0.0 && rendered.baseline > 0.0);
}

#[test]
fn matrix_and_cases_render_clean_svg() {
    let svg = math_svg_string(
        r"f(x) = \begin{cases} x^2 & x \geq 0 \\ -x & x < 0 \end{cases}",
        MathDisplayMode::Display,
        18.0,
    );
    assert!(svg.starts_with("<svg "));
    assert!(svg.contains("<path "));
    assert!(svg.contains("piecewise:"));
}

#[test]
fn svg_strictly_escapes_xml_and_blocks_xss_payloads() {
    let payload = r#"\text{<script>alert("xss")</script> & 'quote'}"#;
    let rendered = tex_to_svg(
        payload,
        &MathSvgConfig {
            color: r#"red" onload="alert(1)"#.to_owned(),
            aria_label: Some(r#"<img src=x onerror="alert(1)"> & '"#.to_owned()),
            ..MathSvgConfig::default()
        },
    );
    assert!(!rendered.svg.contains("<script>"));
    assert!(!rendered.svg.contains("<img "));
    assert!(!rendered.svg.contains("onload=\"alert(1)\""));
    assert!(rendered.svg.contains("&lt;script&gt;"));
    assert!(rendered.svg.contains("&amp;"));
    assert!(rendered.svg.contains("&quot;"));
    assert!(rendered.svg.contains("&#x27;"));
    assert!(rendered.svg.contains(r#"fill="currentColor""#));
}

#[test]
fn non_finite_config_values_never_produce_nan_in_svg() {
    let rendered = tex_to_svg(
        r"\frac{a}{b}",
        &MathSvgConfig {
            font_size: f32::NAN,
            padding: f32::INFINITY,
            ..MathSvgConfig::default()
        },
    );
    assert!(!rendered.svg.contains("NaN"));
    assert!(!rendered.svg.contains("inf"));
    assert!(rendered.width.is_finite() && rendered.height.is_finite());
}

#[test]
fn all_accents_delimiters_and_matrix_envs_render_valid_svg() {
    let equations = [
        r"\hat{x} + \widehat{xyz} + \bar{a} + \overline{ab} + \underline{cd} + \vec{v} + \tilde{p} + \widetilde{pq} + \dot{r} + \ddot{r}",
        r"\left(\frac{a}{b}\right) + \left[\frac{c}{d}\right] + \left\{\frac{e}{f}\right\} + \left|\frac{g}{h}\right| + \left\|\frac{i}{j}\right\| + \left\lfloor x \right\rfloor + \left\lceil y \right\rceil + \left\langle u, v \right\rangle",
        r"\begin{matrix} 1 & 2 \\ 3 & 4 \end{matrix} + \begin{bmatrix} a & b \\ c & d \end{bmatrix} + \begin{Bmatrix} e & f \\ g & h \end{Bmatrix} + \begin{vmatrix} 1 & 0 \\ 0 & 1 \end{vmatrix} + \begin{Vmatrix} x \\ y \end{Vmatrix}",
        r"\begin{aligned} E &= mc^2 \\ p &= \gamma mv \end{aligned}",
        r"{\color{indigo} \mathbb{R}^n \to \mathcal{F}(\mathbb{C})}",
    ];
    for eq in equations {
        let rendered = tex_to_svg(eq, &MathSvgConfig::default());
        assert!(
            rendered.svg.starts_with("<svg "),
            "failed svg start for `{eq}`"
        );
        assert!(
            rendered.svg.ends_with("</svg>"),
            "failed svg end for `{eq}`"
        );
        assert!(rendered.width > 0.0 && rendered.width.is_finite());
        assert!(rendered.height > 0.0 && rendered.height.is_finite());
        assert!(!rendered.svg.contains("NaN"));
    }
}

#[test]
fn svg_strips_xml10_illegal_control_chars_and_sanitizes_non_finite_math_box() {
    let ctrl_tex = "\\text{a\0b\x07c\x0Bd\x0Ce\x1Ff\u{FFFE}g\u{FFFF}h\t\n}";
    let rendered = tex_to_svg(ctrl_tex, &MathSvgConfig::default());
    for forbidden in ['\0', '\x07', '\x0B', '\x0C', '\x1F', '\u{FFFE}', '\u{FFFF}'] {
        assert!(
            !rendered.svg.contains(forbidden),
            "SVG must strip XML 1.0 illegal char U+{:04X}",
            forbidden as u32
        );
    }
    assert!(rendered.svg.contains("abcdefgh"));

    let bad_box = MathBox {
        width: f32::NAN,
        ascent: f32::INFINITY,
        descent: f32::NEG_INFINITY,
        items: vec![
            MathDrawItem::Glyph {
                x: f32::NAN,
                y: f32::INFINITY,
                text: "x".to_owned(),
                font_size: f32::NAN,
                style: GlyphStyle::default(),
                color: None,
            },
            MathDrawItem::Rule {
                x: f32::NEG_INFINITY,
                y: f32::NAN,
                width: f32::INFINITY,
                height: f32::NAN,
                color: None,
            },
            MathDrawItem::Path {
                d: "M NaN inf L -inf 12.5".to_owned(),
                stroke_width: f32::NAN,
                fill: false,
                color: None,
            },
        ],
    };
    let mut svg = String::new();
    render_math_box_svg_into(&bad_box, "bad", &MathSvgConfig::default(), &mut svg);
    assert!(!svg.contains("NaN"), "SVG contained NaN: {svg}");
    assert!(!svg.contains("inf"), "SVG contained inf: {svg}");
    assert!(svg.starts_with("<svg ") && svg.ends_with("</g></svg>"));
}

fn assert_box_geometry_valid(laid: &MathBox, label: &str) {
    let eps = 0.05;
    assert!(
        laid.width.is_finite() && laid.width >= 0.0,
        "{label}: invalid width {}",
        laid.width
    );
    assert!(
        laid.ascent.is_finite() && laid.ascent >= 0.0,
        "{label}: invalid ascent {}",
        laid.ascent
    );
    assert!(
        laid.descent.is_finite() && laid.descent >= 0.0,
        "{label}: invalid descent {}",
        laid.descent
    );
    let h = laid.height();
    for item in &laid.items {
        match item {
            MathDrawItem::Glyph {
                x, y, font_size, ..
            } => {
                assert!(
                    x.is_finite() && y.is_finite() && font_size.is_finite(),
                    "{label}: non-finite glyph"
                );
                assert!(
                    *x >= -eps && *x <= laid.width + eps,
                    "{label}: glyph x={x} out of [0, {}]",
                    laid.width
                );
                assert!(
                    *y >= -eps && *y <= h + eps,
                    "{label}: glyph y={y} out of [0, {h}]"
                );
            }
            MathDrawItem::Rule {
                x,
                y,
                width,
                height,
                ..
            } => {
                assert!(
                    x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite(),
                    "{label}: non-finite rule"
                );
                assert!(
                    *x >= -eps && *x + *width <= laid.width + eps,
                    "{label}: rule x=[{x}, {}] out of [0, {}]",
                    x + width,
                    laid.width
                );
                assert!(
                    *y >= -eps && *y + *height <= h + eps,
                    "{label}: rule y=[{y}, {}] out of [0, {h}]",
                    y + height
                );
            }
            MathDrawItem::Path { d, .. } => {
                let mut expect_y = false;
                for tok in d.split_whitespace() {
                    if matches!(tok, "M" | "L" | "Q" | "C" | "Z") {
                        expect_y = false;
                    } else if let Ok(v) = tok.parse::<f32>() {
                        assert!(v.is_finite(), "{label}: non-finite path coord in `{d}`");
                        if expect_y {
                            assert!(
                                v >= -eps && v <= h + eps,
                                "{label}: path y={v} out of [0, {h}] in `{d}`"
                            );
                        } else {
                            assert!(
                                v >= -eps && v <= laid.width + eps,
                                "{label}: path x={v} out of [0, {}] in `{d}`",
                                laid.width
                            );
                        }
                        expect_y = !expect_y;
                    }
                }
            }
        }
    }
}

#[test]
fn layout_geometry_invariants_prevent_overlaps_and_clipping() {
    let cases = [
        (r"\sqrt[n+1]{x}", 18.0, MathDisplayMode::Display),
        (r"\sqrt[\frac{a}{b}]{x}", 18.0, MathDisplayMode::Display),
        (
            r"x_{\frac{1}{2}}^{\frac{3}{4}}",
            18.0,
            MathDisplayMode::Display,
        ),
        (r"x_{\sum_{i=1}^n}", 18.0, MathDisplayMode::Display),
        (r"x^{\frac{1}{\frac{2}{3}}}", 18.0, MathDisplayMode::Display),
        (
            r"\int_{\frac{1}{2}}^{\frac{3}{4}} f(x)\,dx",
            18.0,
            MathDisplayMode::Inline,
        ),
        (r"\left(\right)", 18.0, MathDisplayMode::Display),
        (
            r"\begin{pmatrix} x \end{pmatrix}",
            18.0,
            MathDisplayMode::Display,
        ),
        (r"\dot{i} + \ddot{i}", 7.0, MathDisplayMode::Inline),
        (
            r"\dot{i} + \ddot{i} + \left\|x\right\|",
            4.0,
            MathDisplayMode::Inline,
        ),
        (r"x\!", 18.0, MathDisplayMode::Display),
    ];
    for (tex, font_size, display) in cases {
        let parsed = parse_math(tex);
        let laid = layout_math(&parsed.ast, &MathLayoutConfig { font_size, display });
        assert_box_geometry_valid(&laid, tex);
    }

    // Verify sup and sub do not vertically overlap in `x_{\frac{1}{2}}^{\frac{3}{4}}`.
    let stacked_scripts = layout_math(
        &parse_math(r"x_{\frac{1}{2}}^{\frac{3}{4}}").ast,
        &MathLayoutConfig::default(),
    );
    let mut rules: Vec<f32> = stacked_scripts
        .items
        .iter()
        .filter_map(|it| match it {
            MathDrawItem::Rule { y, .. } => Some(*y),
            _ => None,
        })
        .collect();
    rules.sort_by(f32::total_cmp);
    assert_eq!(rules.len(), 2, "expected 2 fraction rules (sup and sub)");
    assert!(
        rules[1] - rules[0] > 18.0,
        "sup and sub fraction rules too close/overlapping: {:?}",
        rules
    );

    // Verify wide radical index sits strictly left of the radicand.
    let wide_sqrt = layout_math(
        &parse_math(r"\sqrt[n+1]{x}").ast,
        &MathLayoutConfig::default(),
    );
    let x_glyph = wide_sqrt.items.iter().find_map(|it| match it {
        MathDrawItem::Glyph { x, text, .. } if text == "x" => Some(*x),
        _ => None,
    });
    let idx_max_x = wide_sqrt
        .items
        .iter()
        .filter_map(|it| match it {
            MathDrawItem::Glyph { x, text, .. } if text != "x" => Some(*x),
            _ => None,
        })
        .fold(0.0f32, f32::max);
    assert!(
        x_glyph.is_some_and(|rx| idx_max_x < rx),
        "wide radical index ({idx_max_x}) must sit left of radicand ({x_glyph:?})"
    );

    // Verify trailing negative thin space does not clip `x`.
    let plain_x = layout_math(&parse_math("x").ast, &MathLayoutConfig::default());
    let tight_x = layout_math(&parse_math(r"x\!").ast, &MathLayoutConfig::default());
    assert!(
        tight_x.width >= plain_x.width - 0.01,
        "trailing \\! must not clip x ({} < {})",
        tight_x.width,
        plain_x.width
    );

    // Verify Aligned pairs `(2k, 2k+1)` have tight spacing between `E` and `=`.
    let aligned = layout_math(
        &parse_math(r"\begin{aligned} E &= mc^2 \\ p &= \gamma mv \end{aligned}").ast,
        &MathLayoutConfig::default(),
    );
    let e_x = aligned.items.iter().find_map(|it| match it {
        MathDrawItem::Glyph { x, text, .. } if text == "E" => Some(*x),
        _ => None,
    });
    let eq_x = aligned.items.iter().find_map(|it| match it {
        MathDrawItem::Glyph { x, text, .. } if text == "=" => Some(*x),
        _ => None,
    });
    assert!(
        e_x.is_some() && eq_x.is_some() && eq_x.unwrap() - e_x.unwrap() < 22.0,
        "aligned `E &=` gap should stay tight (E={e_x:?}, =={eq_x:?})"
    );

    // Verify `\textcolor{currentcolor}{...}` resets color inside outer `\textcolor{red}{...}`.
    let colored = layout_math(
        &parse_math(r"\textcolor{red}{a + \textcolor{currentcolor}{b}}").ast,
        &MathLayoutConfig::default(),
    );
    let a_color = colored.items.iter().find_map(|it| match it {
        MathDrawItem::Glyph { text, color, .. } if text == "a" => Some(color.clone()),
        _ => None,
    });
    let b_color = colored.items.iter().find_map(|it| match it {
        MathDrawItem::Glyph { text, color, .. } if text == "b" => Some(color.clone()),
        _ => None,
    });
    assert_eq!(a_color, Some(Some("red".to_owned())));
    assert_eq!(b_color, Some(None));
}
