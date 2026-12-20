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
        "fraction with numerator negative b plus or minus square root of b squared minus 4 a c end root, over denominator 2 a, end fraction"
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
        "limit from x to 0 of fraction with numerator sine x, over denominator x, end fraction equals 1"
    );
}

#[test]
fn speaks_matrices_cases_symbols_and_accents() {
    assert_eq!(
        tex_to_spoken_text(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}"),
        "2 by 2 matrix: row 1: a, b; row 2: c, d"
    );
    assert_eq!(
        tex_to_spoken_text(
            r"\begin{cases} x & \text{if } x \geq 0 \\ -x & \text{if } x < 0 \end{cases}"
        ),
        "piecewise: x, if x greater than or equal to 0; negative x, if x less than 0"
    );
    assert_eq!(
        tex_to_spoken_text(r"\alpha \pm \beta \leq \infty"),
        "alpha plus or minus beta less than or equal to infinity"
    );
    assert_eq!(
        tex_to_spoken_text(r"\vec{v} + \hat{u}"),
        "vector v plus u hat"
    );
    assert_eq!(
        tex_to_spoken_text(r"\left| x \right|"),
        "absolute value of x end absolute value"
    );
    assert_eq!(
        tex_to_spoken_text(r"\left\| v \right\|"),
        "norm of v end norm"
    );
    assert_eq!(
        tex_to_spoken_text(r"f'(x) + f''(x)"),
        "f prime of x plus f double prime of x"
    );
    assert_eq!(
        tex_to_spoken_text(r"\sin^2(x) + \cos^2(x) = 1"),
        "sine squared of x plus cosine squared of x equals 1"
    );
    assert_eq!(
        tex_to_spoken_text(r"\left\lfloor x \right\rfloor + \left\lceil y \right\rceil"),
        "floor of x end floor plus ceiling of y end ceiling"
    );
}

#[test]
fn disambiguates_compound_fractions_roots_delimiters_and_scripts() {
    assert_ne!(
        tex_to_spoken_text(r"\frac{a+b}{c+d} + 1"),
        tex_to_spoken_text(r"\frac{a+b}{c+d+1}")
    );
    assert_ne!(
        tex_to_spoken_text(r"\sqrt{x+1} + 2"),
        tex_to_spoken_text(r"\sqrt{x+1+2}")
    );
    assert_ne!(
        tex_to_spoken_text(r"\sqrt{x} + 2"),
        tex_to_spoken_text(r"\sqrt{x+2}")
    );
    assert_ne!(
        tex_to_spoken_text(r"\left| x \right| + 1"),
        tex_to_spoken_text(r"\left| x + 1 \right|")
    );
    assert_ne!(
        tex_to_spoken_text(r"e^{x+1} + 2"),
        tex_to_spoken_text(r"e^{x+1+2}")
    );
    assert_ne!(
        tex_to_spoken_text(r"x_{i+1} + y"),
        tex_to_spoken_text(r"x_{i+1+y}")
    );
}

#[test]
fn speaks_asymmetric_delimiters_primes_func_powers_unary_minus_cases_and_disambiguated_symbols() {
    assert_eq!(
        tex_to_spoken_text(r"\left[0, 1\right)"),
        "open bracket 0 comma 1 close paren"
    );
    assert_eq!(
        tex_to_spoken_text(r"\left.\frac{dy}{dx}\right|_{x=0}"),
        "fraction with numerator d y, over denominator d x, end fraction evaluated at x equals 0"
    );
    assert_eq!(
        tex_to_spoken_text(r"\left. F(x) \right|_a^b"),
        "F of x evaluated from a to b"
    );
    assert_eq!(tex_to_spoken_text(r"f'''(x)"), "f triple prime of x");
    assert_eq!(tex_to_spoken_text(r"f''''(x)"), "f 4 prime of x");
    assert_eq!(tex_to_spoken_text(r"f(x)^2"), "f of x squared");
    assert_eq!(tex_to_spoken_text(r"f\left(x\right)^2"), "f of x squared");
    assert_eq!(
        tex_to_spoken_text("(a + b)"),
        "open paren a plus b close paren"
    );
    assert_eq!(
        tex_to_spoken_text("[0, 1]"),
        "open bracket 0 comma 1 close bracket"
    );

    assert_eq!(tex_to_spoken_text("-b"), "negative b");
    assert_eq!(
        tex_to_spoken_text("x^{-1}"),
        "x to the power of negative 1 end power"
    );
    assert_eq!(tex_to_spoken_text("a + -b"), "a plus negative b");
    assert_eq!(tex_to_spoken_text("a - b"), "a minus b");
    assert_eq!(
        tex_to_spoken_text("(x - 1) - 2"),
        "open paren x minus 1 close paren minus 2"
    );

    assert_eq!(
        tex_to_spoken_text(r"\begin{cases} a & b & c \\ d & e & f \end{cases}"),
        "piecewise: a, b, c; d, e, f"
    );
    assert_eq!(
        tex_to_spoken_text(r"\operatorname*{argmax}_x"),
        "argmax from x"
    );
    assert_eq!(tex_to_spoken_text(r"a \perp b"), "a perpendicular to b");
    assert_eq!(tex_to_spoken_text(r"\bot"), "bottom");
    assert_eq!(tex_to_spoken_text(r"a : b"), "a colon b");
    assert_eq!(
        tex_to_spoken_text(r"\left\{ x \colon x > 0 \right\}"),
        "set x such that x greater than 0 end set"
    );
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
        assert_eq!(
            spoken,
            spoken.trim(),
            "leading/trailing space in `{spoken}`"
        );
        assert!(
            !spoken.contains(" ,"),
            "stray space before comma in `{spoken}`"
        );
        assert!(
            !spoken.contains(" ;"),
            "stray space before semicolon in `{spoken}`"
        );
    }
}
