//! Box layout metrics, display vs inline big operators, SVG emission, and XML XSS escaping tests.

use nativeview_math::{
    layout_math, math_svg_string, parse_math, render_math_svg, tex_to_svg, MathDisplayMode,
    MathDrawItem, MathLayoutConfig, MathSvgConfig,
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
    assert!(laid.items.iter().any(|it| matches!(it, MathDrawItem::Rule { .. })));
    assert!(laid.items.iter().any(|it| matches!(it, MathDrawItem::Path { .. })));
    assert!(laid.items.iter().any(|it| matches!(it, MathDrawItem::Glyph { .. })));

    let rendered = render_math_svg(&parsed.ast, &MathSvgConfig::default());
    assert!(rendered.svg.starts_with("<svg "));
    assert!(rendered.svg.ends_with("</svg>"));
    assert!(rendered.svg.contains("<rect "));
    assert!(rendered.svg.contains("<path "));
    assert!(rendered.svg.contains("<text "));
    assert!(rendered.svg.contains("<title>"));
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
        assert!(rendered.svg.starts_with("<svg "), "failed svg start for `{eq}`");
        assert!(rendered.svg.ends_with("</svg>"), "failed svg end for `{eq}`");
        assert!(rendered.width > 0.0 && rendered.width.is_finite());
        assert!(rendered.height > 0.0 && rendered.height.is_finite());
        assert!(!rendered.svg.contains("NaN"));
    }
}
