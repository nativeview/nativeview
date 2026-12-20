//! Parser AST, symbol coverage, error recovery, and adversarial DoS boundary tests.

use nativeview_math::{
    AccentKind, DiagnosticSeverity, LimitsMode, MAX_INPUT_BYTES, MAX_MATH_DEPTH, MathDisplayMode,
    MathFontStyle, MathNode, MathSpace, MatrixEnv, apply_unicode_math_alphabet, parse_color_rgba,
    parse_math, validate_color,
};

#[test]
fn parses_quadratic_formula_cleanly() {
    let res = parse_math(r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}");
    assert!(
        res.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        res.diagnostics
    );
    let MathNode::Row(items) = &res.ast else {
        unreachable!("expected Row, got {:?}", res.ast);
    };
    assert_eq!(items.len(), 3);
    assert_eq!(items[0], MathNode::Ident("x".to_owned()));
    assert_eq!(items[1], MathNode::Operator("=".to_owned()));
    assert!(matches!(items[2], MathNode::Frac { has_rule: true, .. }));
}

#[test]
fn parses_euler_identity_and_delimiters() {
    let res = parse_math(r"$$ e^{i\pi} + 1 = 0 $$");
    assert!(res.diagnostics.is_empty());
    let MathNode::Row(items) = &res.ast else {
        unreachable!("expected Row");
    };
    assert!(matches!(items[0], MathNode::Script { .. }));
}

#[test]
fn parses_maxwell_equations_symbols_and_vectors() {
    let eqs = [
        r"\nabla \cdot \mathbf{E} = \frac{\rho}{\varepsilon_0}",
        r"\nabla \cdot \mathbf{B} = 0",
        r"\nabla \times \mathbf{E} = -\frac{\partial \mathbf{B}}{\partial t}",
        r"\nabla \times \mathbf{B} = \mu_0 \mathbf{J} + \mu_0 \varepsilon_0 \frac{\partial \mathbf{E}}{\partial t}",
    ];
    for eq in eqs {
        let res = parse_math(eq);
        assert!(
            res.diagnostics.is_empty(),
            "eq `{eq}` diagnostics: {:?}",
            res.diagnostics
        );
    }
}

#[test]
fn parses_nested_fractions_and_binom_and_display_overrides() {
    let res = parse_math(r"\dfrac{1}{\tfrac{2}{3} + \binom{n}{k}}");
    assert!(res.diagnostics.is_empty());
    match res.ast {
        MathNode::Frac {
            display_override,
            has_rule,
            den,
            ..
        } => {
            assert_eq!(display_override, Some(MathDisplayMode::Display));
            assert!(has_rule);
            let MathNode::Row(den_items) = *den else {
                unreachable!("expected Row denominator");
            };
            assert!(matches!(
                den_items[0],
                MathNode::Frac {
                    display_override: Some(MathDisplayMode::Inline),
                    has_rule: true,
                    ..
                }
            ));
            assert!(matches!(
                &den_items[2],
                MathNode::Delimited { left, right, body }
                    if left == "(" && right == ")" && matches!(body.as_ref(), MathNode::Frac { has_rule: false, .. })
            ));
        }
        other => unreachable!("expected Frac, got {other:?}"),
    }
}

#[test]
fn parses_nested_radicals_with_index() {
    let res = parse_math(r"\sqrt[3]{\sqrt[n]{x + 1}}");
    assert!(res.diagnostics.is_empty());
    let MathNode::Sqrt { index, radicand } = res.ast else {
        unreachable!("expected outer Sqrt");
    };
    assert_eq!(index.as_deref(), Some(&MathNode::Number("3".to_owned())));
    let MathNode::Sqrt {
        index: inner_idx, ..
    } = *radicand
    else {
        unreachable!("expected inner Sqrt");
    };
    assert_eq!(inner_idx.as_deref(), Some(&MathNode::Ident("n".to_owned())));
}

#[test]
fn parses_big_ops_and_limits_modifiers() {
    let res =
        parse_math(r"\sum_{i=1}^{n} \int\limits_0^\infty \oint \lim_{x \to 0} \bigcup_{k=1}^m A_k");
    assert!(res.diagnostics.is_empty());
    let MathNode::Row(items) = res.ast else {
        unreachable!("expected Row");
    };
    assert!(matches!(
        &items[0],
        MathNode::BigOp {
            symbol,
            name: "sum",
            lower: Some(_),
            upper: Some(_),
            limits: LimitsMode::DisplayLimits
        } if symbol == "∑"
    ));
    assert!(matches!(
        &items[1],
        MathNode::BigOp {
            symbol,
            name: "integral",
            lower: Some(_),
            upper: Some(_),
            limits: LimitsMode::Limits
        } if symbol == "∫"
    ));
    assert!(matches!(
        &items[2],
        MathNode::BigOp {
            symbol,
            name: "contour integral",
            limits: LimitsMode::NoLimits,
            ..
        } if symbol == "∮"
    ));
}

#[test]
fn parses_all_delimited_pairs_and_invisible_dot() {
    let cases = [
        (r"\left( x \right)", "(", ")"),
        (r"\left[ x \right]", "[", "]"),
        (r"\left\{ x \right\}", "{", "}"),
        (r"\left| x \right|", "|", "|"),
        (r"\left\| x \right\|", "‖", "‖"),
        (r"\left\lfloor x \right\rfloor", "⌊", "⌋"),
        (r"\left\lceil x \right\rceil", "⌈", "⌉"),
        (r"\left\langle x \right\rangle", "⟨", "⟩"),
        (r"\left. \frac{dy}{dx} \right|_{x=0}", "", "|"),
    ];
    for (src, exp_l, exp_r) in cases {
        let res = parse_math(src);
        assert!(
            res.diagnostics.is_empty(),
            "`{src}` had diagnostics: {:?}",
            res.diagnostics
        );
        match res.ast {
            MathNode::Delimited { left, right, .. } => {
                assert_eq!(left, exp_l);
                assert_eq!(right, exp_r);
            }
            MathNode::Script { base, .. } => match *base {
                MathNode::Delimited { left, right, .. } => {
                    assert_eq!(left, exp_l);
                    assert_eq!(right, exp_r);
                }
                other => unreachable!("`{src}` unexpected base: {other:?}"),
            },
            other => unreachable!("`{src}` unexpected ast: {other:?}"),
        }
    }
}

#[test]
fn parses_accents_spaces_text_styles_and_colors() {
    let res = parse_math(
        r"\hat{x} + \widehat{AB} + \bar{y} + \overline{z} + \underline{w} + \vec{v} + \tilde{a} + \widetilde{bc} + \dot{q} + \ddot{q} \, \: \; \! \ \quad \qquad \text{hello world} \operatorname{argmax} \mathbb{R} \mathbf{M} \color{#1d4ed8}{x} \textcolor{crimson}{y}",
    );
    assert!(
        res.diagnostics.is_empty(),
        "diagnostics: {:?}",
        res.diagnostics
    );
    let MathNode::Row(items) = res.ast else {
        unreachable!("expected Row");
    };
    assert!(items.iter().any(|n| matches!(
        n,
        MathNode::Accent {
            kind: AccentKind::WideHat,
            ..
        }
    )));
    assert!(items.iter().any(|n| matches!(
        n,
        MathNode::Accent {
            kind: AccentKind::Ddot,
            ..
        }
    )));
    assert!(
        items
            .iter()
            .any(|n| matches!(n, MathNode::Space(MathSpace::QQuad)))
    );
    assert!(
        items
            .iter()
            .any(|n| matches!(n, MathNode::Text(t) if t == "hello world"))
    );
    assert!(
        items
            .iter()
            .any(|n| matches!(n, MathNode::Text(t) if t == "argmax"))
    );
    assert!(items.iter().any(|n| matches!(
        n,
        MathNode::Styled {
            style: MathFontStyle::BlackboardBold,
            ..
        }
    )));
    assert!(
        items
            .iter()
            .any(|n| matches!(n, MathNode::Colored { color, .. } if color == "#1d4ed8"))
    );
    assert!(
        items
            .iter()
            .any(|n| matches!(n, MathNode::Colored { color, .. } if color == "crimson"))
    );
    assert_eq!(
        apply_unicode_math_alphabet("RNZQCPEHF", MathFontStyle::BlackboardBold),
        "ℝℕℤℚℂℙ𝔼ℍ𝔽"
    );
}

#[test]
fn parses_matrices_cases_and_aligned() {
    let envs = [
        (
            r"\begin{matrix} a & b \\ c & d \end{matrix}",
            MatrixEnv::Matrix,
        ),
        (
            r"\begin{pmatrix} 1 & 0 \\ 0 & 1 \end{pmatrix}",
            MatrixEnv::PMatrix,
        ),
        (
            r"\begin{bmatrix} a & b \\ c & d \end{bmatrix}",
            MatrixEnv::BMatrix,
        ),
        (
            r"\begin{Bmatrix} a & b \\ c & d \end{Bmatrix}",
            MatrixEnv::BracesMatrix,
        ),
        (
            r"\begin{vmatrix} a & b \\ c & d \end{vmatrix}",
            MatrixEnv::VMatrix,
        ),
        (
            r"\begin{Vmatrix} a & b \\ c & d \end{Vmatrix}",
            MatrixEnv::DoubleVMatrix,
        ),
        (
            r"\begin{cases} x & \text{if } x \geq 0 \\ -x & \text{otherwise} \end{cases}",
            MatrixEnv::Cases,
        ),
        (
            r"\begin{aligned} a &= b + c \\ d &= e + f \end{aligned}",
            MatrixEnv::Aligned,
        ),
    ];
    for (src, expected_env) in envs {
        let res = parse_math(src);
        assert!(
            res.diagnostics.is_empty(),
            "`{src}` diagnostics: {:?}",
            res.diagnostics
        );
        match res.ast {
            MathNode::Matrix { env, rows } => {
                assert_eq!(env, expected_env);
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0].len(), 2);
                assert_eq!(rows[1].len(), 2);
            }
            other => unreachable!("expected Matrix for `{src}`, got {other:?}"),
        }
    }
}

#[test]
fn rejects_unsafe_color_injection_tokens() {
    assert!(validate_color("#fff"));
    assert!(validate_color("#1a2b3c"));
    assert!(validate_color("#1a2b3cff"));
    assert!(validate_color("crimson"));
    assert!(!validate_color(r#"red" onload="alert(1)"#));
    assert!(!validate_color("url(javascript:alert(1))"));
    assert!(!validate_color("rgb(1,2,3)"));
    assert!(!validate_color("<script>"));

    let res = parse_math(r#"\textcolor{red" onclick="alert(1)}{x}"#);
    assert!(!res.diagnostics.is_empty());
    assert!(!matches!(res.ast, MathNode::Colored { .. }));
}

#[test]
fn gracefully_recovers_from_malformed_and_adversarial_inputs() {
    let tricky = [
        "",
        "   ",
        "\\",
        "{",
        "}",
        "{{{{",
        "}}}}",
        r"\frac",
        r"\frac{1}",
        r"\sqrt",
        r"\sqrt[3",
        r"\left(",
        r"\right)",
        r"\begin{pmatrix} a & b",
        r"\begin{pmatrix} a \end{bmatrix}",
        r"\end{matrix}",
        r"\unknowncmd{a}{b}",
        r"^2",
        r"_i",
        r"x^2^3_i_j",
        r"\color{bad!color} x + 1",
    ];
    for src in tricky {
        let _ = parse_math(src);
    }

    // Deep nesting beyond MAX_MATH_DEPTH must emit an error diagnostic and never overflow stack.
    let deep = format!(
        "{}{}{}",
        "{".repeat(MAX_MATH_DEPTH + 40),
        "x",
        "}".repeat(MAX_MATH_DEPTH + 40)
    );
    let deep_res = parse_math(&deep);
    assert!(
        deep_res
            .diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error),
        "expected depth limit error diagnostic"
    );

    // Oversized input beyond MAX_INPUT_BYTES must truncate safely with an error diagnostic.
    let huge = "x+".repeat(MAX_INPUT_BYTES);
    let huge_res = parse_math(&huge);
    assert!(
        huge_res
            .diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error),
        "expected size/token limit error diagnostic"
    );
}

#[test]
fn depth_limit_guards_text_textcolor_color_frac_sqrt_and_braces() {
    let cases = [
        r"\text".repeat(MAX_MATH_DEPTH + 100),
        r"\textrm".repeat(MAX_MATH_DEPTH + 100),
        r"\mbox".repeat(MAX_MATH_DEPTH + 100),
        r"\operatorname".repeat(MAX_MATH_DEPTH + 100),
        r"\textcolor{red}".repeat(MAX_MATH_DEPTH + 100),
        r"\color{red}".repeat(MAX_MATH_DEPTH + 100),
        r"\frac".repeat(MAX_MATH_DEPTH + 100),
        r"\sqrt".repeat(MAX_MATH_DEPTH + 100),
        format!(
            "{}x{}",
            "{".repeat(MAX_MATH_DEPTH + 100),
            "}".repeat(MAX_MATH_DEPTH + 100)
        ),
    ];
    for (idx, src) in cases.iter().enumerate() {
        let res = parse_math(src);
        assert!(
            res.diagnostics
                .iter()
                .any(|d| d.severity == DiagnosticSeverity::Error && d.message.contains("depth")),
            "case {idx} must emit depth error diagnostic, got: {:?}",
            res.diagnostics
        );
    }
}

#[test]
fn raw_brace_arg_cannot_bypass_max_input_bytes() {
    let payload = format!(r"\text{{{}", "a".repeat(MAX_INPUT_BYTES * 4));
    let res = parse_math(&payload);
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error),
        "expected truncation error diagnostic"
    );
    match res.ast {
        MathNode::Text(s) => {
            assert!(
                s.len() <= MAX_INPUT_BYTES,
                "parsed text length {} exceeded MAX_INPUT_BYTES ({MAX_INPUT_BYTES})",
                s.len()
            );
        }
        other => unreachable!("expected MathNode::Text, got {other:?}"),
    }
}

#[test]
fn parses_unbraced_single_digit_tex_arguments() {
    let frac = parse_math(r"\frac12 + x");
    assert!(frac.diagnostics.is_empty());
    assert_eq!(
        frac.ast,
        MathNode::Row(vec![
            MathNode::Frac {
                num: Box::new(MathNode::Number("1".to_owned())),
                den: Box::new(MathNode::Number("2".to_owned())),
                display_override: None,
                has_rule: true,
            },
            MathNode::Operator("+".to_owned()),
            MathNode::Ident("x".to_owned()),
        ])
    );

    let binom = parse_math(r"\binom52");
    assert!(binom.diagnostics.is_empty());
    assert_eq!(
        binom.ast,
        MathNode::Delimited {
            left: "(".to_owned(),
            right: ")".to_owned(),
            body: Box::new(MathNode::Frac {
                num: Box::new(MathNode::Number("5".to_owned())),
                den: Box::new(MathNode::Number("2".to_owned())),
                display_override: None,
                has_rule: false,
            }),
        }
    );

    let sup = parse_math("x^10");
    assert!(sup.diagnostics.is_empty());
    assert_eq!(
        sup.ast,
        MathNode::Row(vec![
            MathNode::Script {
                base: Box::new(MathNode::Ident("x".to_owned())),
                sup: Some(Box::new(MathNode::Number("1".to_owned()))),
                sub: None,
            },
            MathNode::Number("0".to_owned()),
        ])
    );

    let sub = parse_math("x_12");
    assert!(sub.diagnostics.is_empty());
    assert_eq!(
        sub.ast,
        MathNode::Row(vec![
            MathNode::Script {
                base: Box::new(MathNode::Ident("x".to_owned())),
                sup: None,
                sub: Some(Box::new(MathNode::Number("1".to_owned()))),
            },
            MathNode::Number("2".to_owned()),
        ])
    );

    let braced_sup = parse_math("a^{10}");
    assert!(braced_sup.diagnostics.is_empty());
    assert_eq!(
        braced_sup.ast,
        MathNode::Script {
            base: Box::new(MathNode::Ident("a".to_owned())),
            sup: Some(Box::new(MathNode::Number("10".to_owned()))),
            sub: None,
        }
    );

    let braced_frac = parse_math(r"\frac{12}{34}");
    assert!(braced_frac.diagnostics.is_empty());
    assert_eq!(
        braced_frac.ast,
        MathNode::Frac {
            num: Box::new(MathNode::Number("12".to_owned())),
            den: Box::new(MathNode::Number("34".to_owned())),
            display_override: None,
            has_rule: true,
        }
    );
}

#[test]
fn parses_operatorname_star_limits_color_in_sqrt_tie_and_escaped_dollar() {
    let op_star = parse_math(r"\operatorname*{argmax}_{x}");
    assert!(op_star.diagnostics.is_empty(), "{:?}", op_star.diagnostics);
    assert!(matches!(
        op_star.ast,
        MathNode::BigOp {
            ref symbol,
            lower: Some(_),
            upper: None,
            limits: LimitsMode::DisplayLimits,
            ..
        } if symbol == "argmax"
    ));

    let op_limits = parse_math(r"\operatorname{argmax}\limits_x + \sin\limits_y + \limits");
    assert!(
        op_limits.diagnostics.is_empty(),
        "{:?}",
        op_limits.diagnostics
    );

    let colored_sqrt = parse_math(r"\sqrt[\color{red} 3]{x}");
    assert!(
        colored_sqrt.diagnostics.is_empty(),
        "{:?}",
        colored_sqrt.diagnostics
    );
    assert_eq!(
        colored_sqrt.ast,
        MathNode::Sqrt {
            index: Some(Box::new(MathNode::Colored {
                color: "red".to_owned(),
                body: Box::new(MathNode::Number("3".to_owned())),
            })),
            radicand: Box::new(MathNode::Ident("x".to_owned())),
        }
    );

    let tie = parse_math("a~b");
    assert!(tie.diagnostics.is_empty());
    assert_eq!(
        tie.ast,
        MathNode::Row(vec![
            MathNode::Ident("a".to_owned()),
            MathNode::Space(MathSpace::Normal),
            MathNode::Ident("b".to_owned()),
        ])
    );

    let dollar = parse_math(r"$x + \$5$");
    assert!(dollar.diagnostics.is_empty(), "{:?}", dollar.diagnostics);
    assert_eq!(
        dollar.ast,
        MathNode::Row(vec![
            MathNode::Ident("x".to_owned()),
            MathNode::Operator("+".to_owned()),
            MathNode::Text("$".to_owned()),
            MathNode::Number("5".to_owned()),
        ])
    );
}

#[test]
fn css4_named_colors_match_svg_and_reject_non_css_names() {
    assert!(!validate_color("amber"));
    assert!(!validate_color("emerald"));
    assert!(validate_color("currentcolor"));
    assert!(validate_color("currentColor"));
    assert_eq!(parse_color_rgba("red"), Some((255, 0, 0, 255)));
    assert_eq!(parse_color_rgba("green"), Some((0, 128, 0, 255)));
    assert_eq!(parse_color_rgba("blue"), Some((0, 0, 255, 255)));
    assert_eq!(parse_color_rgba("indigo"), Some((75, 0, 130, 255)));
    assert_eq!(parse_color_rgba("crimson"), Some((220, 20, 60, 255)));
}
