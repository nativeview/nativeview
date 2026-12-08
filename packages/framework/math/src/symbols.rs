//! Comprehensive Unicode symbol tables, big operators, Unicode math alphabets, and safe color validation.

use crate::ast::{LimitsMode, MathFontStyle};

/// Semantic category of a TeX command symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    /// Identifier / Greek variable (italicized by default unless uppercase Greek).
    Ident,
    /// Upright constant or uppercase Greek identifier.
    UprightIdent,
    /// Binary, relation, arrow, logic, set, or punctuation operator.
    Operator,
}

/// Static metadata entry for a TeX command symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SymbolInfo {
    /// TeX command name without leading backslash (e.g. `"alpha"`).
    pub tex: &'static str,
    /// Rendered Unicode glyph.
    pub glyph: &'static str,
    /// Natural spoken English phrase for screen readers.
    pub spoken: &'static str,
    /// Semantic kind for typography and spacing.
    pub kind: SymbolKind,
}

/// Static metadata entry for a large operator (`\sum`, `\int`, `\lim`, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BigOpInfo {
    /// TeX command name without leading backslash.
    pub tex: &'static str,
    /// Rendered Unicode glyph or upright operator name.
    pub symbol: &'static str,
    /// Natural spoken English phrase.
    pub spoken: &'static str,
    /// Default limits placement mode.
    pub default_limits: LimitsMode,
}

macro_rules! sym {
    ($tex:literal, $glyph:literal, $spoken:literal, $kind:ident) => {
        SymbolInfo {
            tex: $tex,
            glyph: $glyph,
            spoken: $spoken,
            kind: SymbolKind::$kind,
        }
    };
}

/// Sorted-free static table of TeX commands to Unicode glyphs and spoken names.
const SYMBOLS: &[SymbolInfo] = &[
    // Lowercase Greek
    sym!("alpha", "α", "alpha", Ident),
    sym!("beta", "β", "beta", Ident),
    sym!("gamma", "γ", "gamma", Ident),
    sym!("delta", "δ", "delta", Ident),
    sym!("epsilon", "ϵ", "epsilon", Ident),
    sym!("varepsilon", "ε", "epsilon", Ident),
    sym!("zeta", "ζ", "zeta", Ident),
    sym!("eta", "η", "eta", Ident),
    sym!("theta", "θ", "theta", Ident),
    sym!("vartheta", "ϑ", "theta", Ident),
    sym!("iota", "ι", "iota", Ident),
    sym!("kappa", "κ", "kappa", Ident),
    sym!("varkappa", "ϰ", "kappa", Ident),
    sym!("lambda", "λ", "lambda", Ident),
    sym!("mu", "μ", "mu", Ident),
    sym!("nu", "ν", "nu", Ident),
    sym!("xi", "ξ", "xi", Ident),
    sym!("omicron", "ο", "omicron", Ident),
    sym!("pi", "π", "pi", Ident),
    sym!("varpi", "ϖ", "pi", Ident),
    sym!("rho", "ρ", "rho", Ident),
    sym!("varrho", "ϱ", "rho", Ident),
    sym!("sigma", "σ", "sigma", Ident),
    sym!("varsigma", "ς", "sigma", Ident),
    sym!("tau", "τ", "tau", Ident),
    sym!("upsilon", "υ", "upsilon", Ident),
    sym!("phi", "ϕ", "phi", Ident),
    sym!("varphi", "φ", "phi", Ident),
    sym!("chi", "χ", "chi", Ident),
    sym!("psi", "ψ", "psi", Ident),
    sym!("omega", "ω", "omega", Ident),
    // Uppercase Greek
    sym!("Alpha", "Α", "capital alpha", UprightIdent),
    sym!("Beta", "Β", "capital beta", UprightIdent),
    sym!("Gamma", "Γ", "capital gamma", UprightIdent),
    sym!("Delta", "Δ", "capital delta", UprightIdent),
    sym!("Epsilon", "Ε", "capital epsilon", UprightIdent),
    sym!("Zeta", "Ζ", "capital zeta", UprightIdent),
    sym!("Eta", "Η", "capital eta", UprightIdent),
    sym!("Theta", "Θ", "capital theta", UprightIdent),
    sym!("Iota", "Ι", "capital iota", UprightIdent),
    sym!("Kappa", "Κ", "capital kappa", UprightIdent),
    sym!("Lambda", "Λ", "capital lambda", UprightIdent),
    sym!("Mu", "Μ", "capital mu", UprightIdent),
    sym!("Nu", "Ν", "capital nu", UprightIdent),
    sym!("Xi", "Ξ", "capital xi", UprightIdent),
    sym!("Omicron", "Ο", "capital omicron", UprightIdent),
    sym!("Pi", "Π", "capital pi", UprightIdent),
    sym!("Rho", "Ρ", "capital rho", UprightIdent),
    sym!("Sigma", "Σ", "capital sigma", UprightIdent),
    sym!("Tau", "Τ", "capital tau", UprightIdent),
    sym!("Upsilon", "Υ", "capital upsilon", UprightIdent),
    sym!("Phi", "Φ", "capital phi", UprightIdent),
    sym!("Chi", "Χ", "capital chi", UprightIdent),
    sym!("Psi", "Ψ", "capital psi", UprightIdent),
    sym!("Omega", "Ω", "capital omega", UprightIdent),
    // Calculus, constants & letter-like symbols
    sym!("infty", "∞", "infinity", UprightIdent),
    sym!("partial", "∂", "partial", Operator),
    sym!("nabla", "∇", "del", Operator),
    sym!("ell", "ℓ", "l", Ident),
    sym!("hbar", "ℏ", "h bar", Ident),
    sym!("Re", "ℜ", "real part", UprightIdent),
    sym!("Im", "ℑ", "imaginary part", UprightIdent),
    sym!("aleph", "ℵ", "aleph", UprightIdent),
    sym!("beth", "ℶ", "beth", UprightIdent),
    sym!("wp", "℘", "weierstrass p", UprightIdent),
    sym!("emptyset", "∅", "empty set", UprightIdent),
    sym!("varnothing", "∅", "empty set", UprightIdent),
    // Arithmetic & binary operators
    sym!("pm", "±", "plus or minus", Operator),
    sym!("mp", "∓", "minus or plus", Operator),
    sym!("times", "×", "times", Operator),
    sym!("div", "÷", "divided by", Operator),
    sym!("cdot", "·", "dot", Operator),
    sym!("ast", "∗", "star", Operator),
    sym!("star", "⋆", "star", Operator),
    sym!("circ", "∘", "composed with", Operator),
    sym!("bullet", "•", "bullet", Operator),
    sym!("oplus", "⊕", "direct sum", Operator),
    sym!("ominus", "⊖", "circled minus", Operator),
    sym!("otimes", "⊗", "tensor product", Operator),
    sym!("oslash", "⊘", "circled slash", Operator),
    sym!("odot", "⊙", "circled dot", Operator),
    sym!("dagger", "†", "dagger", Operator),
    sym!("ddagger", "‡", "double dagger", Operator),
    sym!("setminus", "∖", "set minus", Operator),
    sym!("wr", "≀", "wreath product", Operator),
    // Relations
    sym!("leq", "≤", "less than or equal to", Operator),
    sym!("le", "≤", "less than or equal to", Operator),
    sym!("geq", "≥", "greater than or equal to", Operator),
    sym!("ge", "≥", "greater than or equal to", Operator),
    sym!("neq", "≠", "not equal to", Operator),
    sym!("ne", "≠", "not equal to", Operator),
    sym!("approx", "≈", "approximately equal to", Operator),
    sym!("equiv", "≡", "equivalent to", Operator),
    sym!("sim", "∼", "similar to", Operator),
    sym!("simeq", "≃", "asymptotically equal to", Operator),
    sym!("cong", "≅", "congruent to", Operator),
    sym!("propto", "∝", "proportional to", Operator),
    sym!("ll", "≪", "much less than", Operator),
    sym!("gg", "≫", "much greater than", Operator),
    sym!("prec", "≺", "precedes", Operator),
    sym!("succ", "≻", "succeeds", Operator),
    sym!("preceq", "⪯", "precedes or equals", Operator),
    sym!("succeq", "⪰", "succeeds or equals", Operator),
    sym!("mid", "∣", "divides", Operator),
    sym!("nmid", "∤", "does not divide", Operator),
    sym!("colon", ":", "such that", Operator),
    // Set & logic
    sym!("in", "∈", "in", Operator),
    sym!("notin", "∉", "not in", Operator),
    sym!("ni", "∋", "contains", Operator),
    sym!("subset", "⊂", "subset of", Operator),
    sym!("supset", "⊃", "superset of", Operator),
    sym!("subseteq", "⊆", "subset of or equal to", Operator),
    sym!("supseteq", "⊇", "superset of or equal to", Operator),
    sym!("nsubseteq", "⊈", "not a subset of", Operator),
    sym!("cup", "∪", "union", Operator),
    sym!("cap", "∩", "intersection", Operator),
    sym!("forall", "∀", "for all", Operator),
    sym!("exists", "∃", "there exists", Operator),
    sym!("nexists", "∄", "there does not exist", Operator),
    sym!("neg", "¬", "not", Operator),
    sym!("lnot", "¬", "not", Operator),
    sym!("land", "∧", "and", Operator),
    sym!("wedge", "∧", "and", Operator),
    sym!("lor", "∨", "or", Operator),
    sym!("vee", "∨", "or", Operator),
    sym!("top", "⊤", "top", UprightIdent),
    sym!("bot", "⊥", "bottom", UprightIdent),
    sym!("vdash", "⊢", "proves", Operator),
    sym!("models", "⊨", "models", Operator),
    sym!("therefore", "∴", "therefore", Operator),
    sym!("because", "∵", "because", Operator),
    // Arrows
    sym!("to", "→", "to", Operator),
    sym!("rightarrow", "→", "right arrow", Operator),
    sym!("leftarrow", "←", "left arrow", Operator),
    sym!("gets", "←", "left arrow", Operator),
    sym!("Rightarrow", "⇒", "implies", Operator),
    sym!("Leftarrow", "⇐", "implied by", Operator),
    sym!("leftrightarrow", "↔", "if and only if", Operator),
    sym!("Leftrightarrow", "⇔", "if and only if", Operator),
    sym!("mapsto", "↦", "maps to", Operator),
    sym!("implies", "⟹", "implies", Operator),
    sym!("iff", "⟺", "if and only if", Operator),
    sym!("longrightarrow", "⟶", "right arrow", Operator),
    sym!("longleftarrow", "⟵", "left arrow", Operator),
    sym!("uparrow", "↑", "up arrow", Operator),
    sym!("downarrow", "↓", "down arrow", Operator),
    sym!("Uparrow", "⇑", "double up arrow", Operator),
    sym!("Downarrow", "⇓", "double down arrow", Operator),
    sym!("nearrow", "↗", "north east arrow", Operator),
    sym!("searrow", "↘", "south east arrow", Operator),
    // Ellipses, geometry & misc
    sym!("dots", "…", "dot dot dot", Operator),
    sym!("ldots", "…", "dot dot dot", Operator),
    sym!("cdots", "⋯", "dot dot dot", Operator),
    sym!("vdots", "⋮", "vertical ellipsis", Operator),
    sym!("ddots", "⋱", "diagonal ellipsis", Operator),
    sym!("angle", "∠", "angle", Operator),
    sym!("measuredangle", "∡", "measured angle", Operator),
    sym!("perp", "⊥", "perpendicular to", Operator),
    sym!("parallel", "∥", "parallel to", Operator),
    sym!("degree", "°", "degrees", Operator),
    sym!("prime", "′", "prime", Operator),
    sym!("triangle", "△", "triangle", UprightIdent),
    sym!("square", "□", "square", UprightIdent),
    sym!("diamond", "◇", "diamond", Operator),
    sym!("checkmark", "✓", "checkmark", UprightIdent),
    // Delimiter commands usable standalone
    sym!("langle", "⟨", "left angle", Operator),
    sym!("rangle", "⟩", "right angle", Operator),
    sym!("lfloor", "⌊", "left floor", Operator),
    sym!("rfloor", "⌋", "right floor", Operator),
    sym!("lceil", "⌈", "left ceiling", Operator),
    sym!("rceil", "⌉", "right ceiling", Operator),
    sym!("lbrace", "{", "left brace", Operator),
    sym!("rbrace", "}", "right brace", Operator),
    sym!("lvert", "|", "vertical bar", Operator),
    sym!("rvert", "|", "vertical bar", Operator),
    sym!("lVert", "‖", "double bar", Operator),
    sym!("rVert", "‖", "double bar", Operator),
    sym!("vert", "|", "vertical bar", Operator),
    sym!("Vert", "‖", "double bar", Operator),
    sym!("backslash", "\\", "backslash", Operator),
];

/// Large operator table (`\sum`, `\prod`, `\int`, `\lim`, etc.).
const BIG_OPS: &[BigOpInfo] = &[
    BigOpInfo { tex: "sum", symbol: "∑", spoken: "sum", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "prod", symbol: "∏", spoken: "product", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "coprod", symbol: "∐", spoken: "coproduct", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "int", symbol: "∫", spoken: "integral", default_limits: LimitsMode::NoLimits },
    BigOpInfo { tex: "iint", symbol: "∬", spoken: "double integral", default_limits: LimitsMode::NoLimits },
    BigOpInfo { tex: "iiint", symbol: "∭", spoken: "triple integral", default_limits: LimitsMode::NoLimits },
    BigOpInfo { tex: "oint", symbol: "∮", spoken: "contour integral", default_limits: LimitsMode::NoLimits },
    BigOpInfo { tex: "lim", symbol: "lim", spoken: "limit", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "limsup", symbol: "lim sup", spoken: "limit superior", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "liminf", symbol: "lim inf", spoken: "limit inferior", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "sup", symbol: "sup", spoken: "supremum", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "inf", symbol: "inf", spoken: "infimum", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "max", symbol: "max", spoken: "maximum", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "min", symbol: "min", spoken: "minimum", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "arg", symbol: "arg", spoken: "argument", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "det", symbol: "det", spoken: "determinant", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "gcd", symbol: "gcd", spoken: "greatest common divisor", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "Pr", symbol: "Pr", spoken: "probability", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "bigcup", symbol: "⋃", spoken: "union", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "bigcap", symbol: "⋂", spoken: "intersection", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "bigoplus", symbol: "⨁", spoken: "direct sum", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "bigotimes", symbol: "⨂", spoken: "tensor product", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "bigsqcup", symbol: "⨆", spoken: "disjoint union", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "bigvee", symbol: "⋁", spoken: "logical or", default_limits: LimitsMode::DisplayLimits },
    BigOpInfo { tex: "bigwedge", symbol: "⋀", spoken: "logical and", default_limits: LimitsMode::DisplayLimits },
];

/// Standard upright named functions (`\sin`, `\cos`, `\log`, etc.).
const NAMED_FUNCTIONS: &[(&str, &str)] = &[
    ("sin", "sine"),
    ("cos", "cosine"),
    ("tan", "tangent"),
    ("cot", "cotangent"),
    ("sec", "secant"),
    ("csc", "cosecant"),
    ("arcsin", "arcsine"),
    ("arccos", "arccosine"),
    ("arctan", "arctangent"),
    ("sinh", "hyperbolic sine"),
    ("cosh", "hyperbolic cosine"),
    ("tanh", "hyperbolic tangent"),
    ("coth", "hyperbolic cotangent"),
    ("log", "log"),
    ("ln", "natural log"),
    ("lg", "log"),
    ("exp", "exponential"),
    ("dim", "dimension"),
    ("ker", "kernel"),
    ("deg", "degree"),
    ("hom", "hom"),
    ("mod", "mod"),
    ("bmod", "mod"),
];

/// Safe CSS named color allowlist accepted by `\color` and `\textcolor`.
const NAMED_COLORS: &[&str] = &[
    "black", "white", "red", "green", "blue", "yellow", "cyan", "magenta", "orange", "purple",
    "pink", "brown", "gray", "grey", "silver", "gold", "navy", "teal", "olive", "maroon",
    "indigo", "violet", "crimson", "coral", "amber", "emerald", "lime", "aqua", "fuchsia",
    "currentcolor",
];

/// Looks up a TeX command symbol without allocating.
#[must_use]
pub fn lookup_symbol(tex: &str) -> Option<&'static SymbolInfo> {
    SYMBOLS.iter().find(|s| s.tex == tex)
}

/// Looks up a big operator command without allocating.
#[must_use]
pub fn lookup_big_op(tex: &str) -> Option<&'static BigOpInfo> {
    BIG_OPS.iter().find(|op| op.tex == tex)
}

/// Looks up a standard upright named function (`\sin`, `\ln`, etc.) without allocating.
#[must_use]
pub fn lookup_named_function(tex: &str) -> Option<&'static str> {
    NAMED_FUNCTIONS
        .iter()
        .find(|(name, _)| *name == tex)
        .map(|(_, spoken)| *spoken)
}

/// Looks up the spoken English phrase for a rendered Unicode glyph without allocating.
#[must_use]
pub fn spoken_for_glyph(glyph: &str) -> Option<&'static str> {
    match glyph {
        "+" => Some("plus"),
        "-" | "−" => Some("minus"),
        "=" => Some("equals"),
        "<" => Some("less than"),
        ">" => Some("greater than"),
        "!" => Some("factorial"),
        "," => Some("comma"),
        ";" => Some("semicolon"),
        ":" => Some("colon"),
        "/" => Some("slash"),
        "*" => Some("times"),
        _ => SYMBOLS
            .iter()
            .find(|s| s.glyph == glyph)
            .map(|s| s.spoken)
            .or_else(|| lookup_named_function(glyph)),
    }
}

/// Maps a delimiter command or literal character into a canonical Unicode delimiter glyph.
///
/// Returns `Some("")` for the invisible `.` delimiter.
#[must_use]
pub fn resolve_delimiter(token: &str) -> Option<&'static str> {
    match token {
        "." => Some(""),
        "(" => Some("("),
        ")" => Some(")"),
        "[" | "lbrack" => Some("["),
        "]" | "rbrack" => Some("]"),
        "{" | "lbrace" => Some("{"),
        "}" | "rbrace" => Some("}"),
        "|" | "vert" | "lvert" | "rvert" => Some("|"),
        "‖" | "Vert" | "lVert" | "rVert" => Some("‖"),
        "⟨" | "langle" => Some("⟨"),
        "⟩" | "rangle" => Some("⟩"),
        "⌊" | "lfloor" => Some("⌊"),
        "⌋" | "rfloor" => Some("⌋"),
        "⌈" | "lceil" => Some("⌈"),
        "⌉" | "rceil" => Some("⌉"),
        "/" => Some("/"),
        "\\" | "backslash" => Some("\\"),
        _ => None,
    }
}

/// Maps an ASCII character to its Unicode blackboard-bold equivalent (`\mathbb{R}` → `ℝ`).
#[must_use]
pub const fn blackboard_bold_char(ch: char) -> Option<char> {
    match ch {
        'C' => Some('ℂ'),
        'H' => Some('ℍ'),
        'N' => Some('ℕ'),
        'P' => Some('ℙ'),
        'Q' => Some('ℚ'),
        'R' => Some('ℝ'),
        'Z' => Some('ℤ'),
        'A'..='Z' => char::from_u32(0x1D538 + (ch as u32 - 'A' as u32)),
        'a'..='z' => char::from_u32(0x1D552 + (ch as u32 - 'a' as u32)),
        '0'..='9' => char::from_u32(0x1D7D8 + (ch as u32 - '0' as u32)),
        _ => None,
    }
}

/// Maps an ASCII letter to its Unicode Mathematical Script (`\mathcal`) equivalent.
#[must_use]
pub const fn calligraphic_char(ch: char) -> Option<char> {
    match ch {
        'B' => Some('ℬ'),
        'E' => Some('ℰ'),
        'F' => Some('ℱ'),
        'H' => Some('ℋ'),
        'I' => Some('ℐ'),
        'L' => Some('ℒ'),
        'M' => Some('ℳ'),
        'R' => Some('ℛ'),
        'A'..='Z' => char::from_u32(0x1D49C + (ch as u32 - 'A' as u32)),
        _ => None,
    }
}

/// Converts text using Unicode mathematical alphabet code points when `style` requires it
/// (`\mathbb` and `\mathcal`). Other styles are applied via typography attributes.
#[must_use]
pub fn apply_unicode_math_alphabet(text: &str, style: MathFontStyle) -> String {
    match style {
        MathFontStyle::BlackboardBold => text
            .chars()
            .map(|ch| blackboard_bold_char(ch).unwrap_or(ch))
            .collect(),
        MathFontStyle::Calligraphic => text
            .chars()
            .map(|ch| calligraphic_char(ch).unwrap_or(ch))
            .collect(),
        _ => text.to_owned(),
    }
}

/// Validates a color string from `\color{...}` / `\textcolor{...}` without allocating.
///
/// Accepts only safe CSS named colors and strict `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` hex
/// tokens so SVG attributes and CSS values can never be injected.
#[must_use]
pub fn validate_color(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return false;
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    NAMED_COLORS
        .iter()
        .any(|named| named.eq_ignore_ascii_case(trimmed))
}

/// Parses a validated CSS color token into `(r, g, b, a)` bytes when it is a hex color or known name.
#[must_use]
pub fn parse_color_rgba(raw: &str) -> Option<(u8, u8, u8, u8)> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        let bytes = hex.as_bytes();
        return match bytes.len() {
            3 => Some((
                hex_nibble(bytes[0])? * 17,
                hex_nibble(bytes[1])? * 17,
                hex_nibble(bytes[2])? * 17,
                255,
            )),
            4 => Some((
                hex_nibble(bytes[0])? * 17,
                hex_nibble(bytes[1])? * 17,
                hex_nibble(bytes[2])? * 17,
                hex_nibble(bytes[3])? * 17,
            )),
            6 => Some((
                hex_byte(bytes[0], bytes[1])?,
                hex_byte(bytes[2], bytes[3])?,
                hex_byte(bytes[4], bytes[5])?,
                255,
            )),
            8 => Some((
                hex_byte(bytes[0], bytes[1])?,
                hex_byte(bytes[2], bytes[3])?,
                hex_byte(bytes[4], bytes[5])?,
                hex_byte(bytes[6], bytes[7])?,
            )),
            _ => None,
        };
    }
    const NAMED_RGBA: &[(&str, [u8; 4])] = &[
        ("black", [0, 0, 0, 255]),
        ("white", [255, 255, 255, 255]),
        ("red", [220, 38, 38, 255]),
        ("green", [22, 163, 74, 255]),
        ("blue", [37, 99, 235, 255]),
        ("yellow", [202, 138, 4, 255]),
        ("cyan", [8, 145, 178, 255]),
        ("aqua", [8, 145, 178, 255]),
        ("magenta", [192, 38, 211, 255]),
        ("fuchsia", [192, 38, 211, 255]),
        ("orange", [234, 88, 12, 255]),
        ("purple", [147, 51, 234, 255]),
        ("pink", [219, 39, 119, 255]),
        ("brown", [146, 64, 14, 255]),
        ("gray", [107, 114, 128, 255]),
        ("grey", [107, 114, 128, 255]),
        ("silver", [156, 163, 175, 255]),
        ("gold", [217, 119, 6, 255]),
        ("navy", [30, 58, 138, 255]),
        ("teal", [13, 148, 136, 255]),
        ("olive", [101, 163, 13, 255]),
        ("maroon", [153, 27, 27, 255]),
        ("indigo", [79, 70, 229, 255]),
        ("violet", [124, 58, 237, 255]),
        ("crimson", [220, 20, 60, 255]),
        ("coral", [255, 127, 80, 255]),
        ("amber", [245, 158, 11, 255]),
        ("emerald", [16, 185, 129, 255]),
        ("lime", [132, 204, 22, 255]),
    ];
    NAMED_RGBA
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(trimmed))
        .map(|(_, [r, g, b, a])| (*r, *g, *b, *a))
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

const fn hex_byte(hi: u8, lo: u8) -> Option<u8> {
    let (Some(h), Some(l)) = (hex_nibble(hi), hex_nibble(lo)) else {
        return None;
    };
    Some((h << 4) | l)
}
