//! Core AST, frontmatter, and compiled-site types for `nativeview-mdx`.

use std::collections::{BTreeMap, HashMap};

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

/// Typed frontmatter metadata parsed from `---` (or `+++`) headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frontmatter {
    /// Optional page title overriding the first H1 heading.
    pub title: Option<String>,
    /// Optional summary description overriding the lead paragraph.
    pub description: Option<String>,
    /// Optional numeric sort priority in sidebar navigation.
    pub order: Option<i64>,
    /// Optional sidebar/header badge text (e.g. `"New"`).
    pub badge: Option<String>,
    /// Optional sidebar/header icon identifier.
    pub icon: Option<String>,
    /// Whether the page table of contents is enabled (default `true`).
    pub toc: bool,
    /// Whether the page is a draft excluded from production builds by default.
    pub draft: bool,
    /// Optional canonical URL override for SEO metadata.
    pub canonical: Option<String>,
    /// Page tags list.
    pub tags: Vec<String>,
    /// Custom string metadata map (plus stringified custom scalars).
    pub meta: BTreeMap<String, String>,
    /// Custom string-array metadata fields.
    pub arrays: BTreeMap<String, Vec<String>>,
}

impl Frontmatter {
    /// Playground id of the page's live stage (`stage: module-camera`): an always-visible demo
    /// shown beside the text, and appended to the page's Markdown twin.
    #[must_use]
    pub fn stage(&self) -> Option<&str> {
        self.meta.get("stage").map(|s| s.trim()).filter(|s| !s.is_empty())
    }

    /// Documentation page type declared in frontmatter (`type: tutorial | how-to | reference | explanation`).
    #[must_use]
    pub fn page_type(&self) -> Option<&str> {
        self.meta.get("type").map(|s| s.trim()).filter(|s| !s.is_empty())
    }
}

impl Default for Frontmatter {
    fn default() -> Self {
        Self {
            title: None,
            description: None,
            order: None,
            badge: None,
            icon: None,
            toc: true,
            draft: false,
            canonical: None,
            tags: Vec::new(),
            meta: BTreeMap::new(),
            arrays: BTreeMap::new(),
        }
    }
}

impl Frontmatter {
    /// Look up a frontmatter key as a string (used by `{frontmatter.<key>}` interpolation).
    pub fn resolve_str(&self, key: &str) -> Option<String> {
        match key {
            "title" => self.title.clone(),
            "description" => self.description.clone(),
            "order" => self.order.map(|v| v.to_string()),
            "badge" => self.badge.clone(),
            "icon" => self.icon.clone(),
            "toc" => Some(self.toc.to_string()),
            "draft" => Some(self.draft.to_string()),
            "canonical" => self.canonical.clone(),
            "tags" if !self.tags.is_empty() => Some(self.tags.join(", ")),
            other => self
                .meta
                .get(other)
                .cloned()
                .or_else(|| self.arrays.get(other).map(|arr| arr.join(", "))),
        }
    }

    /// Look up a frontmatter key as a typed [`PropValue`].
    pub fn resolve_prop(&self, key: &str) -> Option<PropValue> {
        match key {
            "order" => self.order.map(PropValue::Int),
            "toc" => Some(PropValue::Bool(self.toc)),
            "draft" => Some(PropValue::Bool(self.draft)),
            _ => self.resolve_str(key).map(PropValue::String),
        }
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
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::ReprEnum)]
pub enum MdxTableAlign {
    /// No explicit alignment marker.
    None = 0,
    /// Left-aligned column (`:---`).
    Left = 1,
    /// Center-aligned column (`:---:`).
    Center = 2,
    /// Right-aligned column (`---:`).
    Right = 3,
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
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::ReprEnum)]
pub enum CalloutKind {
    /// Helpful tip or best practice.
    Tip = 0,
    /// Neutral informational note.
    Info = 1,
    /// Cautionary warning.
    Warning = 2,
    /// Critical or destructive danger notice.
    Danger = 3,
    /// General editorial note.
    Note = 4,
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
    /// Markdown image (`![alt](url "title")`).
    Image {
        /// Alternative text.
        alt: String,
        /// Image URL or path.
        url: String,
        /// Optional title.
        title: Option<String>,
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
    /// Built full-text search index.
    pub search_index: SearchIndex,
    #[cfg(feature = "compile")]
    pub(crate) lazy_pages: BTreeMap<String, crate::LazyCompiledPage>,
    pub(crate) remote_pages: BTreeMap<String, crate::RemotePageSlot>,
}

/// GitHub-style deterministic heading slugifier.
pub fn slugify(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_dash = false;
    for ch in input.trim().chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_dash = false;
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "section".to_string()
    } else {
        out
    }
}

/// Stateful slug generator that disambiguates duplicates (`slug`, `slug-1`, `slug-2`, ...).
#[derive(Debug, Default, Clone)]
pub struct SlugGenerator {
    seen: HashMap<String, usize>,
}

impl SlugGenerator {
    /// Generates the next unique heading slug, appending `-1`, `-2`, ... on collisions.
    pub fn next_slug(&mut self, heading_text: &str) -> String {
        let base = slugify(heading_text);
        if !self.seen.contains_key(&base) {
            self.seen.insert(base.clone(), 0);
            return base;
        }
        let mut count = self.seen[&base] + 1;
        let mut candidate = format!("{base}-{count}");
        while self.seen.contains_key(&candidate) {
            count += 1;
            candidate = format!("{base}-{count}");
        }
        self.seen.insert(base, count);
        self.seen.insert(candidate.clone(), 0);
        candidate
    }
}

/// Normalize an internal site route to start with `/` and have no trailing `/` (except `"/"`).
pub fn normalize_route(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    let without_query = trimmed.split(['?', '#']).next().unwrap_or("");
    let cleaned = without_query.trim_matches('/');
    if cleaned.is_empty() {
        "/".to_string()
    } else {
        format!("/{cleaned}")
    }
}
