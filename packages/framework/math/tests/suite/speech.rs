//! Spoken-text screen-reader label tests.

use nativeview_math::tex_to_spoken_text;

#[test]
fn speaks_fractions_simple_and_compound() {
    assert_eq!(tex_to_spoken_text(r"\frac{a}{b}"), "a over b");
    assert_eq!(tex_to_spoken_text(r"\frac{1}{2}"), "1 over 2");
    assert_eq!(tex_to_spoken_text(r"\binom{n}{k}"), "n choose k");

    let quad = tex_to_spoken_text(r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}");
    assert_eq!(
        quad,
        "fraction with numerator minus b plus or minus square root of b squared minus 4 a c, over denominator 2 a"
    );
}

#[test]
fn speaks_scripts_and_radicals() {
    assert_eq!(tex_to_spoken_text("x^2"), "x squared");
    assert_eq!(tex_to_spoken_text("x^3"), "x cubed");
    assert_eq!(tex_to_spoken_text("x^n"), "x to the power of n");
    assert_eq!(tex_to_spoken_text("x_i"), "x sub i");
    assert_eq!(tex_to_spoken_text("x_i^2"), "x sub i squared");
    assert_eq!(tex_to_spoken_text(r"\sqrt{x}"), "square root of x");
    assert_eq!(tex_to_spoken_text(r"\sqrt[3]{x}"), "cube root of x");
    assert_eq!(tex_to_spoken_text(r"\sqrt[n]{x}"), "n-th root of x");
}

#[test]
fn speaks_big_operators_and_calculus() {
    assert_eq!(
        tex_to_spoken_text(r"\sum_{i=1}^{n} x_i"),
        "sum from i equals 1 to n of x sub i"
    );
    assert_eq!(
        tex_to_spoken_text(r"\int_0^\infty f(x)\,dx"),
        "integral from 0 to infinity of f of x d x"
    );
    assert_eq!(
        tex_to_spoken_text(r"\lim_{x \to 0} \frac{\sin x}{x} = 1"),
        "limit from x to 0 of fraction with numerator sine x, over denominator x equals 1"
    );
}

#[test]
fn speaks_matrices_cases_symbols_and_accents() {
    assert_eq!(
        tex_to_spoken_text(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}"),
        "2 by 2 matrix: row 1: a, b; row 2: c, d"
    );
    assert_eq!(
        tex_to_spoken_text(r"\begin{cases} x & \text{if } x \geq 0 \\ -x & \text{if } x < 0 \end{cases}"),
        "piecewise: x, if x greater than or equal to 0; minus x, if x less than 0"
    );
    assert_eq!(
        tex_to_spoken_text(r"\alpha \pm \beta \leq \infty"),
        "alpha plus or minus beta less than or equal to infinity"
    );
    assert_eq!(tex_to_spoken_text(r"\vec{v} + \hat{u}"), "vector v plus u hat");
    assert_eq!(tex_to_spoken_text(r"\left| x \right|"), "absolute value of x");
    assert_eq!(tex_to_spoken_text(r"\left\| v \right\|"), "norm of v");
    assert_eq!(tex_to_spoken_text(r"f'(x) + f''(x)"), "f prime of x plus f double prime of x");
    assert_eq!(tex_to_spoken_text(r"\sin^2(x) + \cos^2(x) = 1"), "sine squared of x plus cosine squared of x equals 1");
    assert_eq!(tex_to_spoken_text(r"\left\lfloor x \right\rfloor + \left\lceil y \right\rceil"), "floor of x plus ceiling of y");
}

#[test]
fn normalizes_whitespace_strictly() {
    let inputs = [
        r"\quad a \qquad + \quad b \, ",
        r"\frac{ a + b }{ c + d }",
        r"\begin{bmatrix} 1 & 2 \\ 3 & 4 \end{bmatrix}",
        "",
    ];
    for src in inputs {
        let spoken = tex_to_spoken_text(src);
        assert!(!spoken.contains("  "), "doubled space in `{spoken}`");
        assert_eq!(spoken, spoken.trim(), "leading/trailing space in `{spoken}`");
        assert!(!spoken.contains(" ,"), "stray space before comma in `{spoken}`");
        assert!(!spoken.contains(" ;"), "stray space before semicolon in `{spoken}`");
    }
}
