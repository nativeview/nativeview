//! Structured LaTeX math AST, parse diagnostics, and safety bounds.

/// Maximum AST nesting depth accepted by [`crate::parse_math`].
///
/// Prevents stack exhaustion on adversarial or deeply nested inputs such as `{{{{...}}}}`.
pub const MAX_MATH_DEPTH: usize = 64;

/// Maximum input byte length accepted by [`crate::parse_math`] (64 KiB).
pub const MAX_INPUT_BYTES: usize = 64 * 1024;

/// Maximum lexer token count accepted by [`crate::parse_math`].
pub const MAX_TOKENS: usize = 16_384;

/// Maximum rows allowed inside a single `\begin{...}...\end{...}` matrix environment.
pub const MAX_MATRIX_ROWS: usize = 128;

/// Maximum columns allowed per row inside a matrix environment.
pub const MAX_MATRIX_COLS: usize = 64;

/// Math presentation mode shared by fractions, box layout, SVG rendering, and `MathView`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MathDisplayMode {
    /// Standalone display equation (larger operators, stacked limits, full-size fractions).
    #[default]
    Display,
    /// Inline equation embedded inside running prose (compact limits and tighter height).
    Inline,
}

/// Placement policy for limits on big operators (`\sum`, `\prod`, `\int`, `\lim`, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LimitsMode {
    /// Stack limits above/below in display mode and beside in inline mode (default for `\sum`).
    #[default]
    DisplayLimits,
    /// Always stack limits above and below (`\limits`).
    Limits,
    /// Always place limits to the right as superscript/subscript (`\nolimits`, default for `\int`).
    NoLimits,
}

/// Diacritic or over/under decoration attached to a sub-expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccentKind {
    /// Narrow circumflex (`\hat`).
    Hat,
    /// Wide circumflex spanning the full base width (`\widehat`).
    WideHat,
    /// Short horizontal overbar (`\bar`).
    Bar,
    /// Full-width horizontal overbar (`\overline`).
    Overline,
    /// Full-width horizontal underline (`\underline`).
    Underline,
    /// Right-pointing vector arrow (`\vec`).
    Vec,
    /// Narrow tilde (`\tilde`).
    Tilde,
    /// Wide tilde spanning the full base width (`\widetilde`).
    WideTilde,
    /// Single overdot (`\dot`).
    Dot,
    /// Double overdot (`\ddot`).
    Ddot,
}

/// Supported `\begin{...}...\end{...}` alignment and matrix environments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatrixEnv {
    /// Plain undelimited matrix (`\begin{matrix}`).
    Matrix,
    /// Parenthesized matrix (`\begin{pmatrix}`).
    PMatrix,
    /// Square-bracketed matrix (`\begin{bmatrix}`).
    BMatrix,
    /// Curly-braced matrix (`\begin{Bmatrix}`).
    BracesMatrix,
    /// Single vertical-bar determinant (`\begin{vmatrix}`).
    VMatrix,
    /// Double vertical-bar norm matrix (`\begin{Vmatrix}`).
    DoubleVMatrix,
    /// Left-braced piecewise definition (`\begin{cases}`).
    Cases,
    /// Multi-line aligned equations (`\begin{aligned}` / `\begin{align}`).
    Aligned,
}

impl MatrixEnv {
    /// Returns the left and right enclosing delimiters for this matrix environment, if any.
    #[must_use]
    pub const fn delimiters(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Matrix | Self::Aligned => None,
            Self::PMatrix => Some(("(", ")")),
            Self::BMatrix => Some(("[", "]")),
            Self::BracesMatrix => Some(("{", "}")),
            Self::VMatrix => Some(("|", "|")),
            Self::DoubleVMatrix => Some(("\u{2016}", "\u{2016}")),
            Self::Cases => Some(("{", "")),
        }
    }
}

/// Explicit mathematical typeface override (`\mathbf`, `\mathrm`, `\mathbb`, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MathFontStyle {
    /// Upright bold (`\mathbf`).
    Bold,
    /// Upright roman (`\mathrm`).
    Roman,
    /// Slanted italic (`\mathit`).
    Italic,
    /// Calligraphic script (`\mathcal`).
    Calligraphic,
    /// Blackboard bold (`\mathbb`).
    BlackboardBold,
    /// Fraktur (`\mathfrak`).
    Fraktur,
    /// Sans-serif (`\mathsf`).
    SansSerif,
    /// Monospace typewriter (`\mathtt`).
    Monospace,
    /// Bold italic (`\boldsymbol`).
    BoldItalic,
}

/// Explicit TeX horizontal spacing command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MathSpace {
    /// Negative thin space (`\!`, `-3/18 em`).
    NegativeThin,
    /// Thin space (`\,`, `3/18 em`).
    Thin,
    /// Medium space (`\:`, `4/18 em`).
    Medium,
    /// Thick space (`\;`, `5/18 em`).
    Thick,
    /// Standard word space (`\ `, `6/18 em`).
    Normal,
    /// One em space (`\quad`, `1.0 em`).
    Quad,
    /// Two em space (`\qquad`, `2.0 em`).
    QQuad,
}

impl MathSpace {
    /// Returns the advance width in `em` units.
    #[must_use]
    pub const fn em_width(self) -> f32 {
        match self {
            Self::NegativeThin => -3.0 / 18.0,
            Self::Thin => 3.0 / 18.0,
            Self::Medium => 4.0 / 18.0,
            Self::Thick => 5.0 / 18.0,
            Self::Normal => 6.0 / 18.0,
            Self::Quad => 1.0,
            Self::QQuad => 2.0,
        }
    }
}

/// Severity of a non-fatal parse diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MathDiagnosticSeverity {
    /// Recoverable issue where parsing continued with a fallback node.
    Warning,
    /// Structural syntax or safety-limit error recovered gracefully.
    Error,
}

/// Diagnostic emitted by [`crate::parse_math`] during recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MathDiagnostic {
    /// Byte offset in the input TeX string.
    pub offset: usize,
    /// Severity level.
    pub severity: MathDiagnosticSeverity,
    /// Human-readable description of the syntax or limit issue.
    pub message: String,
}

/// Output of [`crate::parse_math`], always returning a valid AST alongside any diagnostics.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseResult {
    /// Root parsed expression node.
    pub ast: MathNode,
    /// Recoverable warnings and syntax errors encountered while parsing.
    pub diagnostics: Vec<MathDiagnostic>,
}

/// Structured LaTeX mathematical expression tree.
#[derive(Debug, Clone, PartialEq)]
pub enum MathNode {
    /// Horizontal sequence of child expressions.
    Row(Vec<MathNode>),
    /// Numeric literal (digits and optional decimal point).
    Number(String),
    /// Variable or Greek identifier rendered in math italic by default.
    Ident(String),
    /// Binary, relation, punctuation, or unary operator symbol.
    Operator(String),
    /// Upright text or named function operator (`\text{...}`, `\operatorname{...}`, `\sin`).
    Text(String),
    /// Fraction (`\frac`, `\dfrac`, `\tfrac`) or ruleless binomial stack (`\binom`).
    Frac {
        /// Numerator expression.
        num: Box<MathNode>,
        /// Denominator expression.
        den: Box<MathNode>,
        /// Optional explicit display-mode override (`\dfrac` / `\tfrac`).
        display_override: Option<MathDisplayMode>,
        /// Whether to draw the horizontal fraction bar (`false` for `\binom`).
        has_rule: bool,
    },
    /// Square or `n`-th root radical (`\sqrt{...}`, `\sqrt[n]{...}`).
    Sqrt {
        /// Optional root degree (`n` in `\sqrt[n]{x}`).
        index: Option<Box<MathNode>>,
        /// Expression under the radical sign.
        radicand: Box<MathNode>,
    },
    /// Base expression with superscript and/or subscript (`x^2`, `x_i`, `x_i^2`).
    Script {
        /// Base expression.
        base: Box<MathNode>,
        /// Optional superscript (exponent).
        sup: Option<Box<MathNode>>,
        /// Optional subscript.
        sub: Option<Box<MathNode>>,
    },
    /// Large operator (`\sum`, `\prod`, `\int`, `\lim`, etc.) with optional bounds.
    BigOp {
        /// Rendered Unicode glyph or upright operator text (`∑`, `∫`, `lim`).
        symbol: String,
        /// Spoken English name (`"sum"`, `"integral"`, `"limit"`).
        name: &'static str,
        /// Optional lower bound (`_{...}`).
        lower: Option<Box<MathNode>>,
        /// Optional upper bound (`^{...}`).
        upper: Option<Box<MathNode>>,
        /// Limit stacking policy.
        limits: LimitsMode,
    },
    /// Auto-sizing delimited group (`\left(...\right)`). Empty delimiter string means invisible `.`.
    Delimited {
        /// Left delimiter glyph (or empty for `\left.`).
        left: String,
        /// Right delimiter glyph (or empty for `\right.`).
        right: String,
        /// Enclosed expression.
        body: Box<MathNode>,
    },
    /// Accented or over/under-lined expression (`\hat{x}`, `\overline{z}`, `\vec{v}`).
    Accent {
        /// Accent or decoration kind.
        kind: AccentKind,
        /// Decorated expression.
        body: Box<MathNode>,
    },
    /// Matrix, determinant, piecewise `cases`, or `aligned` grid.
    Matrix {
        /// Matrix/alignment environment kind.
        env: MatrixEnv,
        /// Two-dimensional row-major cells.
        rows: Vec<Vec<MathNode>>,
    },
    /// Explicit mathematical font style wrapper (`\mathbf`, `\mathbb`, etc.).
    Styled {
        /// Requested typeface style.
        style: MathFontStyle,
        /// Styled expression.
        body: Box<MathNode>,
    },
    /// Validated foreground color wrapper (`\color`, `\textcolor`).
    Colored {
        /// Validated safe CSS color token (named color or `#RGB`/`#RRGGBB`/`#RRGGBBAA`).
        color: String,
        /// Colored expression.
        body: Box<MathNode>,
    },
    /// Explicit horizontal spacing atom.
    Space(MathSpace),
}

impl MathNode {
    /// Returns `true` when this node represents an empty sequence with no visible content.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Row(items) => items.is_empty(),
            Self::Number(s) | Self::Ident(s) | Self::Operator(s) | Self::Text(s) => s.is_empty(),
            _ => false,
        }
    }
}
