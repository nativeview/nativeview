//! Pure-Rust bytecode-driven syntax highlighter powered by [`limn` (`limn-hl`)](https://crates.io/crates/limn-hl).
//!
//! Provides both an owned line-oriented API ([`highlight_code`]) for compiled AST [`CodeBlock`](crate::CodeBlock)
//! nodes and a zero-allocation streaming API ([`each_highlight_token`]) for live/streaming renderers.
//!
//! Feature flags control which `limn-hl` language packs are compiled in:
//! - `highlight-core` (default): systems, web, data, docs, and shell packs (lean `wasm32` footprint).
//! - `highlight-full`: adds mobile/JVM/Dart (`lang-app`), JS/TS/JSX/TSX (`lang-js`), and scripting (`lang-scripting`).
//! - `--no-default-features`: falls back to zero-alloc plain text spans with zero grammar tables.

#[cfg(feature = "highlight-core")]
use limn::{Grammar, TokenKind as LimnTokenKind};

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

/// Eagerly initialize all enabled `limn-hl` grammars so every subsequent call to
/// [`each_highlight_token`] performs strictly zero heap allocations on its very first invocation.
pub fn warm_highlighter() {
    #[cfg(feature = "highlight-core")]
    {
        let _ = limn::lang::all();
    }
}

/// Normalize legacy language aliases not built into `limn-hl` without allocating.
#[cfg(feature = "highlight-core")]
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

/// Resolve a common language tag directly to its individual lazy `limn::lang::<fn>()` grammar
/// without eagerly compiling the full `limn::lang::all()` registry.
#[cfg(feature = "highlight-core")]
fn resolve_direct_grammar(norm: &str) -> Option<&'static Grammar> {
    let mut buf = [0u8; 32];
    let bytes = norm.as_bytes();
    if bytes.is_empty() || bytes.len() > buf.len() {
        return None;
    }
    for (dst, &src) in buf.iter_mut().zip(bytes.iter()) {
        *dst = src.to_ascii_lowercase();
    }
    let lower = core::str::from_utf8(&buf[..bytes.len()]).ok()?;
    let g = match lower {
        // lang-systems
        "rs" | "rust" => limn::lang::rs(),
        "c" | "h" => limn::lang::c(),
        "cpp" | "c++" | "cxx" | "cc" | "hpp" => limn::lang::cpp(),
        "objc" | "objective-c" | "obj-c" => limn::lang::objc(),
        "objcpp" | "objective-c++" | "obj-c++" | "mm" => limn::lang::objcpp(),
        "go" | "golang" => limn::lang::go(),
        "zig" => limn::lang::zig(),
        "glsl" => limn::lang::glsl(),
        "wgsl" => limn::lang::wgsl(),
        "asm" => limn::lang::asm(),
        // lang-shell
        "sh" | "bash" | "zsh" | "shell" | "console" => limn::lang::bash(),
        "diff" | "patch" => limn::lang::diff(),
        "docker" | "dockerfile" => limn::lang::docker(),
        "make" | "makefile" => limn::lang::make(),
        "powershell" | "ps1" | "pwsh" => limn::lang::powershell(),
        "http" => limn::lang::http(),
        "log" => limn::lang::log(),
        // lang-data
        "toml" => limn::lang::toml(),
        "json" | "jsonc" | "json5" | "jsonl" | "ndjson" => limn::lang::json(),
        "yaml" | "yml" => limn::lang::yaml(),
        "cmake" => limn::lang::cmake(),
        "sql" | "postgres" | "postgresql" | "psql" | "plsql" | "tsql" | "sqlite" | "mysql" => {
            limn::lang::sql()
        }
        "ini" => limn::lang::ini(),
        "proto" | "protobuf" => limn::lang::proto(),
        "graphql" | "gql" => limn::lang::graphql(),
        // lang-web
        "html" | "htm" | "xhtml" => limn::lang::html(),
        "xml" | "plist" => limn::lang::xml(),
        "svg" => limn::lang::svg(),
        "css" => limn::lang::css(),
        "scss" => limn::lang::scss(),
        "sass" => limn::lang::sass(),
        // lang-docs
        "md" | "markdown" | "mdx" => limn::lang::md(),
        "mermaid" => limn::lang::mermaid(),
        "tex" | "latex" => limn::lang::tex(),
        "typst" | "typ" => limn::lang::typst(),
        // lang-app / lang-js / lang-scripting (gated behind `highlight-full`)
        #[cfg(feature = "highlight-full")]
        "swift" => limn::lang::swift(),
        #[cfg(feature = "highlight-full")]
        "kt" | "kts" | "kotlin" => limn::lang::kt(),
        #[cfg(feature = "highlight-full")]
        "java" => limn::lang::java(),
        #[cfg(feature = "highlight-full")]
        "dart" => limn::lang::dart(),
        #[cfg(feature = "highlight-full")]
        "cs" | "csharp" | "c#" => limn::lang::cs(),
        #[cfg(feature = "highlight-full")]
        "ts" | "typescript" | "mts" | "cts" => limn::lang::ts(),
        #[cfg(feature = "highlight-full")]
        "tsx" => limn::lang::tsx(),
        #[cfg(feature = "highlight-full")]
        "js" | "javascript" | "mjs" | "cjs" => limn::lang::js(),
        #[cfg(feature = "highlight-full")]
        "jsx" => limn::lang::jsx(),
        #[cfg(feature = "highlight-full")]
        "py" | "python" | "py3" => limn::lang::py(),
        #[cfg(feature = "highlight-full")]
        s if s.strip_suffix('3') == Some("python") => limn::lang::py(),
        #[cfg(feature = "highlight-full")]
        "rb" | "ruby" => limn::lang::rb(),
        #[cfg(feature = "highlight-full")]
        "lua" => limn::lang::lua(),
        #[cfg(feature = "highlight-full")]
        "nix" => limn::lang::nix(),
        #[cfg(feature = "highlight-full")]
        "perl" | "pl" => limn::lang::perl(),
        _ => return None,
    };
    Some(g)
}

/// Resolve a fence language tag to a compiled `limn-hl` [`Grammar`] with zero allocations.
#[cfg(feature = "highlight-core")]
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
    if let Some(g) = resolve_direct_grammar(norm) {
        return Some(g);
    }
    // Fallback for uncommon enabled grammars (e.g. `hcl`, `nginx`, `svelte`, `fortran`).
    limn::lang::all().lookup(norm)
}

/// Branchless lookup table from `limn::TokenKind::index()` (`0..limn::KIND_COUNT`) to
/// [`MdxTokenKind`].
#[cfg(feature = "highlight-core")]
const LIMN_TOKEN_TABLE: [MdxTokenKind; limn::KIND_COUNT] = [
    MdxTokenKind::Plain,       // 0: Plain
    MdxTokenKind::Keyword,     // 1: Keyword
    MdxTokenKind::TypeName,    // 2: Type
    MdxTokenKind::TypeName,    // 3: Constant
    MdxTokenKind::Number,      // 4: Number
    MdxTokenKind::StringLit,   // 5: String
    MdxTokenKind::StringLit,   // 6: Escape
    MdxTokenKind::Comment,     // 7: Comment
    MdxTokenKind::Function,    // 8: Func
    MdxTokenKind::Macro,       // 9: Variable
    MdxTokenKind::Attribute,   // 10: Property
    MdxTokenKind::Punctuation, // 11: Operator
    MdxTokenKind::Punctuation, // 12: Punctuation
    MdxTokenKind::Attribute,   // 13: Section
    MdxTokenKind::DiffAdd,     // 14: Inserted
    MdxTokenKind::DiffDel,     // 15: Deleted
    MdxTokenKind::Plain,       // 16: Error
];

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

        // Pass `None` for the embedded sub-language registry so highlighting never triggers
        // eager all-grammar registry compilation or `>32`-byte lowercase heap allocations inside
        // embedded Markdown/HTML fences.
        limn::each_token(code, Some(grammar), None, |tok| {
            let start = tok.start as usize;
            let end = tok.end as usize;
            if start >= end {
                return;
            }
            let Some(text) = code.get(start..end) else {
                return;
            };
            let base = LIMN_TOKEN_TABLE[tok.kind.index()];
            let is_macro = (is_rust && tok.kind == LimnTokenKind::Func && text.ends_with('!'))
                || (is_swift && tok.kind == LimnTokenKind::Keyword && text.starts_with('#'));
            let is_attr = (text.starts_with('#')
                && matches!(tok.kind, LimnTokenKind::Keyword | LimnTokenKind::Constant))
                || (!is_objc
                    && text.starts_with('@')
                    && matches!(
                        tok.kind,
                        LimnTokenKind::Keyword
                            | LimnTokenKind::Type
                            | LimnTokenKind::Constant
                            | LimnTokenKind::Func
                            | LimnTokenKind::Variable
                    ));
            let kind = if is_macro {
                MdxTokenKind::Macro
            } else if is_attr {
                MdxTokenKind::Attribute
            } else {
                base
            };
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
    ) -> Option<Vec<HighlightLine>>;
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
    ) -> Option<Vec<HighlightLine>> {
        Some(highlight_code(lang_tag, code, highlight_lines))
    }
}

/// Builds line-oriented [`HighlightLine`] output from any contiguous token stream, handling
/// `\n` / `\r\n` splitting, adjacent-span coalescing, and 1-based `highlight_lines` flagging.
pub fn highlight_lines_from_tokens<'a>(
    code: &'a str,
    highlight_lines: &[usize],
    stream: impl FnOnce(&mut dyn FnMut(HighlightTokenRef<'a>)),
) -> Vec<HighlightLine> {
    if code.is_empty() {
        return Vec::new();
    }

    let line_count = code.as_bytes().iter().filter(|&&b| b == b'\n').count() + 1;
    let mut lines_out = Vec::with_capacity(line_count);
    let mut cur_line_no = 1usize;
    let mut cur_tokens: Vec<HighlightSpan> = Vec::new();

    let mut emit = |tok: HighlightTokenRef<'a>| {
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
    };
    stream(&mut emit);

    lines_out.push(HighlightLine {
        line_no: cur_line_no,
        highlighted: highlight_lines.contains(&cur_line_no),
        tokens: cur_tokens,
    });

    lines_out
}

/// Highlights `code` using `highlighter` when supplied and matching `lang_tag`, falling back to
/// [`highlight_code`] (`limn-hl`) otherwise.
pub fn highlight_code_with(
    highlighter: Option<&dyn CodeHighlighter>,
    lang_tag: Option<&str>,
    code: &str,
    highlight_lines: &[usize],
) -> Vec<HighlightLine> {
    if let Some(lines) = highlighter.and_then(|h| h.highlight(lang_tag, code, highlight_lines)) {
        return lines;
    }
    highlight_code(lang_tag, code, highlight_lines)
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
/// #[cfg(feature = "highlight-core")]
/// assert_eq!(lines[0].tokens[0].kind, MdxTokenKind::Keyword);
/// ```
pub fn highlight_code(
    lang_tag: Option<&str>,
    code: &str,
    highlight_lines: &[usize],
) -> Vec<HighlightLine> {
    highlight_lines_from_tokens(code, highlight_lines, |emit| {
        each_highlight_token(lang_tag, code, emit);
    })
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
