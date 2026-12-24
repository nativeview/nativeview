//! Pure-Rust bytecode-driven syntax highlighter powered by [`limn` (`limn-hl`)](https://crates.io/crates/limn-hl).
//!
//! Provides both an owned line-oriented API ([`highlight_code`]) for compiled AST [`CodeBlock`](crate::CodeBlock)
//! nodes and a zero-allocation streaming API ([`each_highlight_token`]) for live/streaming renderers.
//!
//! Feature flags control which `limn-hl` grammars are compiled in:
//! - `highlight-core` (default): 13 core languages (Rust, C/C++, Bash, Diff, TOML, JSON, YAML, SQL, HTML, XML, CSS, Markdown).
//! - `highlight-full`: full `limn::lang::all()` grammar registry including mobile/JVM/Dart (`lang-app`), JS/TS/JSX/TSX (`lang-js`), and scripting (`lang-scripting`).
//! - `--no-default-features`: falls back to zero-alloc plain text spans with zero grammar tables.

mod builder;
#[cfg(feature = "highlight-core")]
mod grammar;
mod incremental;

pub use builder::{highlight_lines_from_tokens, highlight_lines_from_tokens_into};
pub use incremental::IncrementalHighlighter;

/// Common syntax highlighting languages recognized by [`Language::from_tag`].
///
/// Note: [`highlight_code`] and [`each_highlight_token`] resolve any language or alias supported
/// by the enabled `limn-hl` grammar set, not only variants of this enum.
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
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum MdxTokenKind {
    /// Unstyled plain text or whitespace.
    Plain = 0,
    /// Language keyword (`fn`, `let`, `struct`, `if`, ...).
    Keyword = 1,
    /// Built-in or PascalCase type name.
    TypeName = 2,
    /// String or character literal.
    StringLit = 3,
    /// Line or block comment.
    Comment = 4,
    /// Numeric literal.
    Number = 5,
    /// Function or method identifier.
    Function = 6,
    /// Macro invocation or shell variable.
    Macro = 7,
    /// Attribute, annotation, preprocessor directive, or table key.
    Attribute = 8,
    /// Punctuation and operators.
    Punctuation = 9,
    /// Added line in a unified diff (`+...`).
    DiffAdd = 10,
    /// Removed line in a unified diff (`-...`).
    DiffDel = 11,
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

/// Single syntax-highlighted token span referencing a UTF-8 byte range inside the source string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HighlightSpan {
    /// Semantic syntax token category.
    pub kind: MdxTokenKind,
    /// Inclusive start byte offset in the source string.
    pub start: u32,
    /// Exclusive end byte offset in the source string.
    pub end: u32,
}

impl HighlightSpan {
    /// Returns the borrowed source slice for this token, or `""` if out of bounds.
    #[inline]
    #[must_use]
    pub fn text<'a>(&self, code: &'a str) -> &'a str {
        code.get(self.start as usize..self.end as usize)
            .unwrap_or("")
    }

    /// Byte length of this token span.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.end.saturating_sub(self.start) as usize
    }

    /// Returns `true` if this span covers zero bytes.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.start >= self.end
    }
}

/// Single highlighted source line referencing a contiguous slice of spans in [`HighlightedCode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HighlightLine {
    /// 1-based line number.
    pub line_no: u32,
    /// Whether this line was flagged via fence highlight metadata.
    pub highlighted: bool,
    /// Inclusive start index into [`HighlightedCode::spans`].
    pub span_start: u32,
    /// Exclusive end index into [`HighlightedCode::spans`].
    pub span_end: u32,
}

/// Flat, zero-per-token-`String` syntax highlight table referencing byte ranges in a source string.
///
/// Stores all line metadata in [`Self::lines`] and all token spans contiguously in [`Self::spans`]
/// (2 heap buffers total instead of one `Vec` per line and one `String` per token).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HighlightedCode {
    /// Ordered 1-based line descriptors.
    pub lines: Vec<HighlightLine>,
    /// Flat array of token spans referenced by each [`HighlightLine`].
    pub spans: Vec<HighlightSpan>,
}

impl HighlightedCode {
    /// Creates an empty highlight table.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            lines: Vec::new(),
            spans: Vec::new(),
        }
    }

    /// Clears lines and spans while retaining allocated capacity for zero-alloc reuse.
    #[inline]
    pub fn clear(&mut self) {
        self.lines.clear();
        self.spans.clear();
    }

    /// Returns `true` when no lines are present.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Number of highlighted lines.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Returns the slice of [`HighlightSpan`]s belonging to `line`.
    #[inline]
    #[must_use]
    pub fn line_spans(&self, line: &HighlightLine) -> &[HighlightSpan] {
        let start = line.span_start as usize;
        let end = line.span_end as usize;
        self.spans.get(start..end).unwrap_or(&[])
    }

    /// Iterates `(line, spans)` pairs across all lines without allocating.
    #[inline]
    pub fn iter_lines(&self) -> impl ExactSizeIterator<Item = (&HighlightLine, &[HighlightSpan])> {
        self.lines.iter().map(|line| (line, self.line_spans(line)))
    }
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

/// Eagerly initialize all enabled `limn-hl` grammars so every subsequent call to
/// [`each_highlight_token`] performs strictly zero heap allocations on its very first invocation.
pub fn warm_highlighter() {
    #[cfg(feature = "highlight-core")]
    {
        grammar::warm_grammars();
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

    #[cfg(feature = "highlight-core")]
    {
        let Some(grammar) = grammar::resolve_grammar(lang_tag) else {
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
        let reg = grammar::embedded_registry(grammar);

        limn::each_token(code, Some(grammar), reg, |tok| {
            let start = tok.start as usize;
            let end = tok.end as usize;
            if start >= end {
                return;
            }
            let Some(text) = code.get(start..end) else {
                return;
            };
            let kind = grammar::classify_limn_token(tok.kind, text, is_rust, is_swift, is_objc);
            f(HighlightTokenRef {
                kind,
                text,
                start,
                end,
            });
        });
    }

    #[cfg(not(feature = "highlight-core"))]
    {
        let _ = lang_tag;
        f(HighlightTokenRef {
            kind: MdxTokenKind::Plain,
            text: code,
            start: 0,
            end: code.len(),
        });
    }
}

/// Pluggable syntax highlighter for fenced code blocks (e.g. `tree-sitter` AST highlighters, LSP
/// semantic token providers, or domain-specific languages).
///
/// Return `Some(lines)` to override the default `limn-hl` lexical highlighter for `lang_tag`, or
/// `None` to fall back to [`highlight_code`].
pub trait CodeHighlighter: Send + Sync {
    /// Highlights `code` for `lang_tag`, flagging 1-based lines present in `highlight_lines`.
    fn highlight(
        &self,
        lang_tag: Option<&str>,
        code: &str,
        highlight_lines: &[usize],
    ) -> Option<HighlightedCode>;
}

/// Default [`CodeHighlighter`] backed by [`highlight_code`] (`limn-hl`).
#[derive(Debug, Clone, Copy, Default)]
pub struct LimnHighlighter;

impl CodeHighlighter for LimnHighlighter {
    #[inline]
    fn highlight(
        &self,
        lang_tag: Option<&str>,
        code: &str,
        highlight_lines: &[usize],
    ) -> Option<HighlightedCode> {
        Some(highlight_code(lang_tag, code, highlight_lines))
    }
}

/// Highlights `code` using `highlighter` when supplied and matching `lang_tag`, falling back to
/// [`highlight_code`] (`limn-hl`) otherwise.
pub fn highlight_code_with(
    highlighter: Option<&dyn CodeHighlighter>,
    lang_tag: Option<&str>,
    code: &str,
    highlight_lines: &[usize],
) -> HighlightedCode {
    if code.is_empty() {
        return HighlightedCode::new();
    }
    if let Some(highlighted) = highlighter.and_then(|h| h.highlight(lang_tag, code, highlight_lines))
    {
        return highlighted;
    }
    highlight_code(lang_tag, code, highlight_lines)
}

/// Highlight `code` for `lang_tag` into a flat [`HighlightedCode`] table, flagging 1-based lines
/// present in `highlight_lines`.
///
/// # Examples
///
/// ```rust
/// use nativeview_mdx::{MdxTokenKind, highlight_code};
///
/// let code = "let x = 42;";
/// let highlighted = highlight_code(Some("rust"), code, &[1]);
/// assert_eq!(highlighted.len(), 1);
/// assert!(highlighted.lines[0].highlighted);
/// #[cfg(feature = "highlight-core")]
/// assert_eq!(highlighted.line_spans(&highlighted.lines[0])[0].kind, MdxTokenKind::Keyword);
/// ```
pub fn highlight_code(
    lang_tag: Option<&str>,
    code: &str,
    highlight_lines: &[usize],
) -> HighlightedCode {
    highlight_lines_from_tokens(code, highlight_lines, |emit| {
        each_highlight_token(lang_tag, code, emit);
    })
}

/// Reuses `out`'s buffers to highlight `code` for `lang_tag` with zero steady-state heap
/// allocations once `out` has capacity and [`warm_highlighter`] has been called.
pub fn highlight_code_into(
    lang_tag: Option<&str>,
    code: &str,
    highlight_lines: &[usize],
    out: &mut HighlightedCode,
) {
    highlight_lines_from_tokens_into(code, highlight_lines, out, |emit| {
        each_highlight_token(lang_tag, code, emit);
    });
}
