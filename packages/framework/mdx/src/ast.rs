//! Core AST, frontmatter, and compiled-site types for `nativeview-mdx`.

use std::collections::BTreeMap;
use std::sync::Arc;

pub use crate::ast_meta::{Frontmatter, SlugGenerator, normalize_route, slugify};
use crate::highlight::HighlightedCode;
use crate::nav::{NavTree, PrevNext};
use crate::search::SearchIndex;

/// 1-based line and column location in a source document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourcePos {
    /// 1-based line number.
    pub line: usize,
    /// 1-based column number.
    pub column: usize,
}

impl SourcePos {
    /// Constructs a 1-based source position.
    pub const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

impl Default for SourcePos {
    fn default() -> Self {
        Self { line: 1, column: 1 }
    }
}

/// Table-of-contents heading entry extracted from a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocHeading {
    /// Heading depth (`1..=6`).
    pub level: u8,
    /// Unique URL anchor slug.
    pub id: String,
    /// Plain-text heading label.
    pub text: String,
    /// 1-based source line number.
    pub line: usize,
}

/// Column alignment in a GFM table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MdxTableAlign {
    /// No explicit alignment marker.
    None,
    /// Left-aligned column (`:---`).
    Left,
    /// Center-aligned column (`:---:`).
    Center,
    /// Right-aligned column (`---:`).
    Right,
}

/// Fenced code block AST node with pre-computed syntax highlighting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlock {
    /// Optional fence language tag (e.g. `"rust"`, `"toml"`).
    pub lang: Option<String>,
    /// Optional code block title from fence metadata (`title="..."`).
    pub title: Option<String>,
    /// 1-based line numbers highlighted via `{1,3-5}` fence metadata.
    pub highlight_lines: Vec<usize>,
    /// Whether line numbers should be rendered (`showLineNumbers`).
    pub show_line_numbers: bool,
    /// Whether this block is flagged as a live playground snippet (`live`).
    pub live: bool,
    /// Raw trailing fence metadata string.
    pub meta: String,
    /// Raw unhighlighted source code.
    pub code: String,
    /// Pre-tokenized syntax highlighting table referencing byte ranges in [`Self::code`].
    pub highlighted: HighlightedCode,
    /// 1-based starting line number in the document.
    pub line: usize,
}

/// Extracted live Rust code snippet (` ```rust live `).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveBlock {
    /// Deterministic identifier derived from route and index.
    pub id: String,
    /// Fence language tag.
    pub lang: String,
    /// Optional block title.
    pub title: Option<String>,
    /// Raw snippet source code.
    pub code: String,
    /// 1-based starting line number.
    pub line: usize,
}

/// Single list item (with optional GFM task-list checkbox state).
#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    /// `Some(true)` / `Some(false)` for GFM task items, `None` for regular items.
    pub checked: Option<bool>,
    /// Nested block content of this item.
    pub blocks: Vec<Block>,
    /// 1-based starting line number.
    pub line: usize,
}

/// Semantic kind of a `:::callout` directive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalloutKind {
    /// Helpful tip or best practice.
    Tip,
    /// Neutral informational note.
    Info,
    /// Cautionary warning.
    Warning,
    /// Critical or destructive danger notice.
    Danger,
    /// General editorial note.
    Note,
}

impl CalloutKind {
    /// Parses a callout kind label (case-insensitive, defaulting to [`Self::Info`]).
    pub fn parse(raw: &str) -> Self {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("tip") {
            Self::Tip
        } else if s.eq_ignore_ascii_case("warning")
            || s.eq_ignore_ascii_case("warn")
            || s.eq_ignore_ascii_case("caution")
        {
            Self::Warning
        } else if s.eq_ignore_ascii_case("danger")
            || s.eq_ignore_ascii_case("error")
            || s.eq_ignore_ascii_case("important")
        {
            Self::Danger
        } else if s.eq_ignore_ascii_case("note") {
            Self::Note
        } else {
            Self::Info
        }
    }

    /// Returns the canonical lowercase directive name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tip => "tip",
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Danger => "danger",
            Self::Note => "note",
        }
    }
}

pub use nativeview_island::IslandTrigger;

/// Single tab panel inside a `:::tabs` directive.
#[derive(Debug, Clone, PartialEq)]
pub struct TabItem {
    /// Tab button label.
    pub label: String,
    /// Tab body blocks.
    pub blocks: Vec<Block>,
    /// 1-based starting line number.
    pub line: usize,
}

/// Single numbered step inside a `:::steps` directive.
#[derive(Debug, Clone, PartialEq)]
pub struct StepItem {
    /// Step heading title.
    pub title: String,
    /// Step body blocks.
    pub blocks: Vec<Block>,
    /// 1-based starting line number.
    pub line: usize,
}

/// Single link/content card inside a `:::cards` directive.
#[derive(Debug, Clone, PartialEq)]
pub struct CardItem {
    /// Card title.
    pub title: String,
    /// Optional destination route or URL.
    pub href: Option<String>,
    /// Optional short description.
    pub description: Option<String>,
    /// Optional icon identifier.
    pub icon: Option<String>,
    /// Optional nested body blocks.
    pub blocks: Vec<Block>,
    /// 1-based starting line number.
    pub line: usize,
}

/// Fenced `:::` directive AST variants.
#[derive(Debug, Clone, PartialEq)]
pub enum DirectiveBlock {
    /// Admonition / callout box (`:::callout`).
    Callout {
        /// Callout tone.
        kind: CalloutKind,
        /// Optional custom heading title.
        title: Option<String>,
        /// Nested body blocks.
        blocks: Vec<Block>,
        /// 1-based starting line number.
        line: usize,
    },
    /// Tabbed content group (`:::tabs`).
    Tabs {
        /// Ordered tab items.
        items: Vec<TabItem>,
        /// 1-based starting line number.
        line: usize,
    },
    /// Numbered step-by-step guide (`:::steps`).
    Steps {
        /// Ordered step items.
        items: Vec<StepItem>,
        /// 1-based starting line number.
        line: usize,
    },
    /// Card grid (`:::cards`).
    Cards {
        /// Card entries.
        items: Vec<CardItem>,
        /// Requested grid column count (`:::cards{cols=3}`); `None` uses the renderer default.
        cols: Option<u8>,
        /// 1-based starting line number.
        line: usize,
    },
    /// Embedded interactive playground/island (`:::demo`).
    Demo {
        /// Registered playground identifier.
        id: String,
        /// Island hydration strategy.
        hydrate: IslandTrigger,
        /// Optional explicit height in logical pixels.
        height: Option<u32>,
        /// Optional demo caption/title.
        title: Option<String>,
        /// Optional fallback or companion blocks.
        blocks: Vec<Block>,
        /// 1-based starting line number.
        line: usize,
    },
    /// Extensible custom `:::<name>` directive.
    Custom {
        /// Directive name.
        name: String,
        /// Parsed key-value attributes.
        attrs: BTreeMap<String, String>,
        /// Nested body blocks.
        blocks: Vec<Block>,
        /// 1-based starting line number.
        line: usize,
    },
}

/// Typed prop value for declarative `.mdx` `<Component ... />` tags.
#[derive(Debug, Clone, PartialEq)]
pub enum PropValue {
    /// UTF-8 string value.
    String(String),
    /// 64-bit signed integer value.
    Int(i64),
    /// 64-bit floating-point value.
    Float(f64),
    /// Boolean flag value.
    Bool(bool),
}

impl PropValue {
    /// Returns the human-readable schema type name (`"string"`, `"int"`, `"float"`, `"bool"`).
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::String(_) => "string",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::Bool(_) => "bool",
        }
    }
}

/// Single component prop with its source location.
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentProp {
    /// Prop attribute name.
    pub name: String,
    /// Parsed typed prop value.
    pub value: PropValue,
    /// Source location of the prop.
    pub pos: SourcePos,
}

/// Declarative `.mdx` component invocation (self-closing or paired).
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentNode {
    /// PascalCase component name.
    pub name: String,
    /// Parsed attribute list.
    pub props: Vec<ComponentProp>,
    /// Nested child blocks (empty for self-closing tags).
    pub children: Vec<Block>,
    /// Whether the tag was written in self-closing `<Foo />` form.
    pub self_closing: bool,
    /// Source location of the opening tag.
    pub pos: SourcePos,
}

impl ComponentNode {
    /// Look up a prop's typed value by name.
    pub fn prop(&self, name: &str) -> Option<&PropValue> {
        self.props.iter().find(|p| p.name == name).map(|p| &p.value)
    }

    /// The string value of prop `name` (`None` when absent or not a string).
    pub fn prop_str(&self, name: &str) -> Option<&str> {
        match self.prop(name)? {
            PropValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

/// Block-level AST node.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// ATX heading (`#` .. `######`).
    Heading {
        /// Heading level (`1..=6`).
        level: u8,
        /// Unique URL anchor slug.
        id: String,
        /// Parsed inline children.
        content: Vec<Inline>,
        /// Flattened plain-text heading label.
        text: String,
        /// 1-based source line number.
        line: usize,
    },
    /// Paragraph block.
    Paragraph {
        /// Parsed inline content.
        content: Vec<Inline>,
        /// 1-based starting line number.
        line: usize,
    },
    /// Fenced code block.
    CodeBlock(CodeBlock),
    /// Display LaTeX math block (`$$...$$`).
    Math {
        /// Raw LaTeX source content.
        latex: String,
        /// 1-based starting line number.
        line: usize,
    },
    /// Ordered or unordered list.
    List {
        /// `true` for numbered lists, `false` for bullet lists.
        ordered: bool,
        /// Starting number for ordered lists.
        start: usize,
        /// List items.
        items: Vec<ListItem>,
        /// 1-based starting line number.
        line: usize,
    },
    /// GFM pipe table.
    Table {
        /// Per-column alignments.
        alignments: Vec<MdxTableAlign>,
        /// Header row cells.
        headers: Vec<Vec<Inline>>,
        /// Body rows of inline cells.
        rows: Vec<Vec<Vec<Inline>>>,
        /// 1-based starting line number.
        line: usize,
    },
    /// Blockquote (`>`).
    Blockquote {
        /// Nested quoted blocks.
        blocks: Vec<Block>,
        /// 1-based starting line number.
        line: usize,
    },
    /// Horizontal rule (`---`, `***`, `___`).
    ThematicBreak {
        /// 1-based source line number.
        line: usize,
    },
    /// Fenced `:::` directive block.
    Directive(DirectiveBlock),
    /// Declarative MDX component tag.
    Component(ComponentNode),
    /// Sanitized `<details>` / `<summary>` collapsible disclosure block.
    Details {
        /// Parsed summary heading inlines (defaults to `"Details"` when `<summary>` is omitted).
        summary: Vec<Inline>,
        /// Nested child blocks inside the disclosure body.
        blocks: Vec<Block>,
        /// Whether the disclosure starts expanded (`<details open>`).
        open: bool,
        /// 1-based starting line number.
        line: usize,
    },
}

/// Inline-level AST node.
#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    /// Plain text run.
    Text(String),
    /// Bold / strong span (`**...**`).
    Strong(Vec<Inline>),
    /// Italic / emphasis span (`*...*`).
    Emphasis(Vec<Inline>),
    /// Strikethrough span (`~~...~~`).
    Strikethrough(Vec<Inline>),
    /// Sanitized HTML underline span (`<u>...</u>`).
    Underline(Vec<Inline>),
    /// Sanitized HTML highlight span (`<mark>...</mark>`).
    Highlight(Vec<Inline>),
    /// Sanitized HTML keyboard input chip (`<kbd>...</kbd>`).
    Kbd(Vec<Inline>),
    /// Sanitized HTML subscript span (`<sub>...</sub>`).
    Subscript(Vec<Inline>),
    /// Sanitized HTML superscript span (`<sup>...</sup>`).
    Superscript(Vec<Inline>),
    /// Inline code span (`` `...` ``).
    Code(String),
    /// Inline LaTeX math span (`$...$`).
    Math(String),
    /// Markdown hyperlink (`[text](url "title")`).
    Link {
        /// Link label inlines.
        text: Vec<Inline>,
        /// Target URL or internal route.
        url: String,
        /// Optional hover title.
        title: Option<String>,
        /// Source position.
        pos: SourcePos,
    },
    /// Markdown or sanitized HTML image (`![alt](url "title")` or `<img ...>`).
    Image {
        /// Alternative text.
        alt: String,
        /// Image URL or path.
        url: String,
        /// Optional title.
        title: Option<String>,
        /// Optional explicit width in logical pixels (from sanitized `<img width=...>`).
        width: Option<u32>,
        /// Optional explicit height in logical pixels (from sanitized `<img height=...>`).
        height: Option<u32>,
        /// Source position.
        pos: SourcePos,
    },
    /// Bare or angle-bracket autolink.
    Autolink {
        /// Destination URL.
        url: String,
        /// Source position.
        pos: SourcePos,
    },
    /// Explicit line break (`\` or two trailing spaces).
    HardBreak,
    /// Inline declarative MDX component tag.
    InlineComponent(ComponentNode),
}

/// Compiled Markdown / MDX page.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledPage {
    /// Normalized site route (e.g. `"/guides/routing"`).
    pub route: String,
    /// Original relative file path (e.g. `"guides/routing.mdx"`).
    pub source_path: String,
    /// Parsed frontmatter metadata.
    pub frontmatter: Frontmatter,
    /// Resolved page title.
    pub title: String,
    /// Resolved page summary description.
    pub description: String,
    /// Extracted table-of-contents headings.
    pub toc: Vec<TocHeading>,
    /// Parsed top-level blocks.
    pub blocks: Vec<Block>,
    /// Extracted `live` code blocks.
    pub live_blocks: Vec<LiveBlock>,
    /// Concatenated plain text for excerpts and search.
    pub plain_text: String,
    /// Links of the page's code, stored for browsers (`None` resolves them live).
    pub code_refs: Option<crate::api::StoredCodeRefs>,
}

/// Full compiled documentation site.
#[derive(Debug, Clone)]
pub struct CompiledSite {
    /// Compiled non-draft (or all, if configured) pages (metadata-only when lazily compiled).
    pub pages: Vec<CompiledPage>,
    /// Deterministic sidebar navigation tree.
    pub nav: NavTree,
    /// Previous/next pagination map keyed by route.
    pub prev_next: BTreeMap<String, PrevNext>,
    /// Built full-text search index, shared by every mount of the site.
    pub search_index: Arc<SearchIndex>,
    #[cfg(feature = "compile")]
    pub(crate) lazy_pages: BTreeMap<String, crate::LazyCompiledPage>,
    pub(crate) remote_pages: BTreeMap<String, crate::RemotePageSlot>,
}
