//! Pure-Rust bytecode-driven syntax highlighter powered by [`limn` (`limn-hl`)](https://crates.io/crates/limn-hl).
//!
//! Provides both an owned line-oriented API ([`highlight_code`]) for compiled AST [`CodeBlock`](crate::CodeBlock)
//! nodes and a zero-allocation streaming API ([`each_highlight_token`]) for live/streaming renderers.

use limn::{Grammar, TokenKind as LimnTokenKind};

/// Common syntax highlighting languages recognized by [`Language::from_tag`].
///
/// Note: [`highlight_code`] and [`each_highlight_token`] resolve any language or alias supported
/// by the enabled `limn-hl` grammar set (~85 languages), not only variants of this enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// Rust (`rs`, `rust`).
    Rust,
    /// C / C++ / Objective-C / Objective-C++ (`c`, `cpp`, `h`, `hpp`, `objc`, `mm`, ...).
    Cpp,
    /// Swift (`swift`).
    Swift,
    /// Kotlin (`kt`, `kts`, `kotlin`).
    Kotlin,
    /// Java (`java`).
    Java,
    /// Dart (`dart`).
    Dart,
    /// TypeScript / JavaScript (`ts`, `tsx`, `js`, `jsx`).
    TypeScript,
    /// POSIX shell (`sh`, `bash`, `zsh`, `shell`, `console`).
    Shell,
    /// TOML (`toml`).
    Toml,
    /// JSON / JSONC (`json`, `jsonc`).
    Json,
    /// YAML (`yaml`, `yml`).
    Yaml,
    /// CMake (`cmake`, `cmakelists`).
    Cmake,
    /// HTML / XML (`html`, `xml`, `svg`).
    Html,
    /// CSS / SCSS (`css`, `scss`, `sass`).
    Css,
    /// SQL (`sql`, `postgres`, `sqlite`, `mysql`).
    Sql,
    /// Markdown / MDX (`md`, `markdown`, `mdx`).
    Markdown,
    /// Python (`py`, `python`).
    Python,
    /// Go (`go`, `golang`).
    Go,
    /// Zig (`zig`).
    Zig,
    /// Unified diff / patch (`diff`, `patch`).
    Diff,
    /// Unhighlighted plain text fallback.
    Plain,
}

impl Language {
    /// Resolve a fenced code block language tag (case-insensitive) to a [`Language`].
    pub fn from_tag(tag: Option<&str>) -> Self {
        let Some(raw) = tag else {
            return Self::Plain;
        };
        let s = raw.trim();
        const TABLE: &[(&str, Language)] = &[
            ("rs", Language::Rust),
            ("rust", Language::Rust),
            ("c", Language::Cpp),
            ("h", Language::Cpp),
            ("cpp", Language::Cpp),
            ("c++", Language::Cpp),
            ("cxx", Language::Cpp),
            ("cc", Language::Cpp),
            ("hpp", Language::Cpp),
            ("hxx", Language::Cpp),
            ("objc", Language::Cpp),
            ("objcpp", Language::Cpp),
            ("objc++", Language::Cpp),
            ("objective-c", Language::Cpp),
            ("objective-c++", Language::Cpp),
            ("mm", Language::Cpp),
            ("m", Language::Cpp),
            ("swift", Language::Swift),
            ("kt", Language::Kotlin),
            ("kts", Language::Kotlin),
            ("kotlin", Language::Kotlin),
            ("java", Language::Java),
            ("dart", Language::Dart),
            ("ts", Language::TypeScript),
            ("tsx", Language::TypeScript),
            ("js", Language::TypeScript),
            ("jsx", Language::TypeScript),
            ("mjs", Language::TypeScript),
            ("cjs", Language::TypeScript),
            ("mts", Language::TypeScript),
            ("cts", Language::TypeScript),
            ("typescript", Language::TypeScript),
            ("javascript", Language::TypeScript),
            ("sh", Language::Shell),
            ("bash", Language::Shell),
            ("zsh", Language::Shell),
            ("shell", Language::Shell),
            ("console", Language::Shell),
            ("toml", Language::Toml),
            ("json", Language::Json),
            ("jsonc", Language::Json),
            ("json5", Language::Json),
            ("yaml", Language::Yaml),
            ("yml", Language::Yaml),
            ("cmake", Language::Cmake),
            ("cmakelists", Language::Cmake),
            ("html", Language::Html),
            ("htm", Language::Html),
            ("xml", Language::Html),
            ("svg", Language::Html),
            ("css", Language::Css),
            ("scss", Language::Css),
            ("sass", Language::Css),
            ("sql", Language::Sql),
            ("postgres", Language::Sql),
            ("postgresql", Language::Sql),
            ("sqlite", Language::Sql),
            ("mysql", Language::Sql),
            ("md", Language::Markdown),
            ("markdown", Language::Markdown),
            ("mdx", Language::Markdown),
            ("py", Language::Python),
            ("python", Language::Python),
            ("go", Language::Go),
            ("golang", Language::Go),
            ("zig", Language::Zig),
            ("diff", Language::Diff),
            ("patch", Language::Diff),
        ];
        TABLE
            .iter()
            .find_map(|&(name, lang)| s.eq_ignore_ascii_case(name).then_some(lang))
            .unwrap_or(Self::Plain)
    }

    /// Returns the canonical `limn-hl` grammar name for this [`Language`], or `None` for plain text.
    pub const fn as_limn_name(self) -> Option<&'static str> {
        match self {
            Self::Rust => Some("rs"),
            Self::Cpp => Some("cpp"),
            Self::Swift => Some("swift"),
            Self::Kotlin => Some("kt"),
            Self::Java => Some("java"),
            Self::Dart => Some("dart"),
            Self::TypeScript => Some("ts"),
            Self::Shell => Some("bash"),
            Self::Toml => Some("toml"),
            Self::Json => Some("json"),
            Self::Yaml => Some("yaml"),
            Self::Cmake => Some("cmake"),
            Self::Html => Some("html"),
            Self::Css => Some("css"),
            Self::Sql => Some("sql"),
            Self::Markdown => Some("md"),
            Self::Python => Some("py"),
            Self::Go => Some("go"),
            Self::Zig => Some("zig"),
            Self::Diff => Some("diff"),
            Self::Plain => None,
        }
    }
}

/// Semantic syntax token classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MdxTokenKind {
    /// Unstyled plain text or whitespace.
    Plain,
    /// Language keyword (`fn`, `let`, `struct`, `if`, ...).
    Keyword,
    /// Built-in or PascalCase type name.
    TypeName,
    /// String or character literal.
    StringLit,
    /// Line or block comment.
    Comment,
    /// Numeric literal.
    Number,
    /// Function or method identifier.
    Function,
    /// Macro invocation or shell variable.
    Macro,
    /// Attribute, annotation, preprocessor directive, or table key.
    Attribute,
    /// Punctuation and operators.
    Punctuation,
    /// Added line in a unified diff (`+...`).
    DiffAdd,
    /// Removed line in a unified diff (`-...`).
    DiffDel,
}

impl MdxTokenKind {
    /// Returns the CSS/theme token class name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Keyword => "keyword",
            Self::TypeName => "type",
            Self::StringLit => "string",
            Self::Comment => "comment",
            Self::Number => "number",
            Self::Function => "function",
            Self::Macro => "macro",
            Self::Attribute => "attribute",
            Self::Punctuation => "punctuation",
            Self::DiffAdd => "diff-add",
            Self::DiffDel => "diff-del",
        }
    }
}

/// Single highlighted token span within a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    /// Semantic syntax token category.
    pub kind: MdxTokenKind,
    /// Source slice belonging to this token.
    pub text: String,
}

/// Single highlighted source line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightLine {
    /// 1-based line number.
    pub line_no: usize,
    /// Whether this line was flagged via fence highlight metadata.
    pub highlighted: bool,
    /// Ordered token spans covering this line.
    pub tokens: Vec<HighlightSpan>,
}

/// Zero-copy borrowed syntax token yielded by [`each_highlight_token`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HighlightTokenRef<'a> {
    /// Semantic syntax token category.
    pub kind: MdxTokenKind,
    /// Borrowed slice into the original source string.
    pub text: &'a str,
    /// Start byte offset in the original source string.
    pub start: usize,
    /// End byte offset in the original source string.
    pub end: usize,
}

/// Eagerly initialize the global `limn-hl` grammar registry so subsequent calls to
/// [`each_highlight_token`] perform strictly zero heap allocations.
pub fn warm_highlighter() {
    let _ = limn::lang::all();
}

/// Normalize legacy language aliases not built into `limn-hl` without allocating.
#[inline]
fn normalize_lang_tag(raw: &str) -> &str {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("cmakelists") {
        "cmake"
    } else if s.eq_ignore_ascii_case("hxx") {
        "cpp"
    } else if s.eq_ignore_ascii_case("objc++") {
        "objcpp"
    } else if s.eq_ignore_ascii_case("m") {
        "objc"
    } else {
        s
    }
}

/// Resolve a fence language tag to a compiled `limn-hl` [`Grammar`] with zero allocations.
#[inline]
fn resolve_grammar(lang_tag: Option<&str>) -> Option<&'static Grammar> {
    let raw = lang_tag?;
    let norm = normalize_lang_tag(raw);
    if norm.is_empty() || norm.len() > 32 {
        return None;
    }
    if norm.eq_ignore_ascii_case("plain")
        || norm.eq_ignore_ascii_case("text")
        || norm.eq_ignore_ascii_case("txt")
        || norm.eq_ignore_ascii_case("plaintext")
    {
        return None;
    }
    limn::lang::all().lookup(norm)
}

/// Map a `limn-hl` [`LimnTokenKind`] + token text onto [`MdxTokenKind`].
#[inline]
fn map_token_kind(
    kind: LimnTokenKind,
    text: &str,
    is_rust: bool,
    is_swift: bool,
    is_objc: bool,
) -> MdxTokenKind {
    match kind {
        LimnTokenKind::Plain => MdxTokenKind::Plain,
        LimnTokenKind::Keyword => {
            if is_swift && text.starts_with('#') {
                MdxTokenKind::Macro
            } else if text.starts_with('#') || (!is_objc && text.starts_with('@')) {
                MdxTokenKind::Attribute
            } else {
                MdxTokenKind::Keyword
            }
        }
        LimnTokenKind::Type => {
            if !is_objc && text.starts_with('@') {
                MdxTokenKind::Attribute
            } else {
                MdxTokenKind::TypeName
            }
        }
        LimnTokenKind::Constant => {
            if text.starts_with('#') || (!is_objc && text.starts_with('@')) {
                MdxTokenKind::Attribute
            } else {
                MdxTokenKind::TypeName
            }
        }
        LimnTokenKind::Number => MdxTokenKind::Number,
        LimnTokenKind::String | LimnTokenKind::Escape => MdxTokenKind::StringLit,
        LimnTokenKind::Comment => MdxTokenKind::Comment,
        LimnTokenKind::Func => {
            if is_rust && text.ends_with('!') {
                MdxTokenKind::Macro
            } else if !is_objc && text.starts_with('@') {
                MdxTokenKind::Attribute
            } else {
                MdxTokenKind::Function
            }
        }
        LimnTokenKind::Variable => {
            if !is_objc && text.starts_with('@') {
                MdxTokenKind::Attribute
            } else {
                MdxTokenKind::Macro
            }
        }
        LimnTokenKind::Property | LimnTokenKind::Section => MdxTokenKind::Attribute,
        LimnTokenKind::Operator | LimnTokenKind::Punctuation => MdxTokenKind::Punctuation,
        LimnTokenKind::Inserted => MdxTokenKind::DiffAdd,
        LimnTokenKind::Deleted | LimnTokenKind::Error => MdxTokenKind::DiffDel,
    }
}

/// Stream syntax-highlighted tokens for `code` with **zero heap allocations** (after one-time
/// grammar initialization via [`warm_highlighter`] or first use).
///
/// Yielded tokens cover `code` contiguously without gaps (`start..end`), preserving original
/// newlines. Unrecognized or `None` language tags emit a single [`MdxTokenKind::Plain`] span.
pub fn each_highlight_token<'a>(
    lang_tag: Option<&str>,
    code: &'a str,
    mut f: impl FnMut(HighlightTokenRef<'a>),
) {
    if code.is_empty() {
        return;
    }
    let Some(grammar) = resolve_grammar(lang_tag) else {
        f(HighlightTokenRef {
            kind: MdxTokenKind::Plain,
            text: code,
            start: 0,
            end: code.len(),
        });
        return;
    };

    let name = grammar.name();
    let is_rust = name == "rs";
    let is_swift = name == "swift";
    let is_objc = name == "objc" || name == "objcpp";
    let reg = limn::lang::all();

    limn::each_token(code, Some(grammar), Some(reg), |tok| {
        let start = tok.start as usize;
        let end = tok.end as usize;
        if start >= end || end > code.len() {
            return;
        }
        let text = &code[start..end];
        let kind = map_token_kind(tok.kind, text, is_rust, is_swift, is_objc);
        f(HighlightTokenRef {
            kind,
            text,
            start,
            end,
        });
    });
}

/// Highlight `code` for `lang_tag`, flagging 1-based lines present in `highlight_lines`.
///
/// # Examples
///
/// ```rust
/// use nativeview_mdx::{MdxTokenKind, highlight_code};
///
/// let lines = highlight_code(Some("rust"), "let x = 42;", &[1]);
/// assert_eq!(lines.len(), 1);
/// assert!(lines[0].highlighted);
/// assert_eq!(lines[0].tokens[0].kind, MdxTokenKind::Keyword);
/// ```
pub fn highlight_code(
    lang_tag: Option<&str>,
    code: &str,
    highlight_lines: &[usize],
) -> Vec<HighlightLine> {
    if code.is_empty() {
        return Vec::new();
    }

    let line_count = code.as_bytes().iter().filter(|&&b| b == b'\n').count() + 1;
    let mut lines_out = Vec::with_capacity(line_count);
    let mut cur_line_no = 1usize;
    let mut cur_tokens: Vec<HighlightSpan> = Vec::new();

    each_highlight_token(lang_tag, code, |tok| {
        let mut rest = tok.text;
        while let Some(nl) = rest.find('\n') {
            let seg = rest[..nl].strip_suffix('\r').unwrap_or(&rest[..nl]);
            push_span(&mut cur_tokens, tok.kind, seg);
            lines_out.push(HighlightLine {
                line_no: cur_line_no,
                highlighted: highlight_lines.contains(&cur_line_no),
                tokens: std::mem::take(&mut cur_tokens),
            });
            cur_line_no += 1;
            rest = &rest[nl + 1..];
        }
        let seg = rest.strip_suffix('\r').unwrap_or(rest);
        push_span(&mut cur_tokens, tok.kind, seg);
    });

    lines_out.push(HighlightLine {
        line_no: cur_line_no,
        highlighted: highlight_lines.contains(&cur_line_no),
        tokens: cur_tokens,
    });

    lines_out
}

fn push_span(out: &mut Vec<HighlightSpan>, kind: MdxTokenKind, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.kind == kind
    {
        last.text.push_str(text);
        return;
    }
    out.push(HighlightSpan {
        kind,
        text: text.to_string(),
    });
}
