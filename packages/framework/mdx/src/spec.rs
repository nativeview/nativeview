//! Declarative Hybrid FFI specification for `nativeview-mdx`.
//!
//! CommonMark + GFM + MDX parser emitting strongly typed recursive AST tagged unions (`Block`,
//! `Inline`, `DirectiveBlock`, `PropValue`), incremental LLM streaming Markdown parser, bytecode
//! syntax highlighter, and binary trigram full-text search index shared across Rust, C++20,
//! Swift 6, Kotlin, Dart, and TypeScript via a single Rust implementation.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "mdx")]
pub mod ffi {
    /// Opaque handle to an incremental streaming Markdown parser.
    #[nv_hybrid_handle(close = "stream_destroy")]
    pub struct StreamParserHandle;

    /// Opaque handle to an in-memory binary full-text search index.
    #[nv_hybrid_handle(close = "search_destroy")]
    pub struct SearchIndexHandle;

    /// Semantic syntax highlighting token classification.
    #[nv_hybrid_enum]
    pub enum MdxTokenKind {
        /// Unstyled plain text or whitespace.
        Plain = 0,
        /// Language keyword.
        Keyword = 1,
        /// Built-in or user-defined type name.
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
        /// Attribute, annotation, preprocessor directive, or key.
        Attribute = 8,
        /// Punctuation and operators.
        Punctuation = 9,
        /// Added line in a unified diff.
        DiffAdd = 10,
        /// Removed line in a unified diff.
        DiffDel = 11,
    }

    /// Column alignment in a GFM pipe table.
    #[nv_hybrid_enum]
    pub enum MdxTableAlign {
        /// No explicit alignment marker.
        Unset = 0,
        /// Left-aligned column.
        Left = 1,
        /// Center-aligned column.
        Center = 2,
        /// Right-aligned column.
        Right = 3,
    }

    /// Semantic tone of a fenced `:::callout` directive.
    #[nv_hybrid_enum]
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

    /// Hydration strategy for an embedded `:::demo` interactive island.
    #[nv_hybrid_enum]
    pub enum IslandTrigger {
        /// Hydrate as soon as the page loads.
        Load = 0,
        /// Hydrate when the container first intersects the viewport.
        Visible = 1,
        /// Hydrate when the host main thread is idle.
        Idle = 2,
        /// Hydrate on the first user interaction inside the island.
        Interaction = 3,
        /// Adapt between immediate load and interaction based on device tier.
        Adaptive = 4,
    }

    /// 1-based line and column location in a source document.
    #[nv_hybrid_struct]
    pub struct SourcePos {
        /// 1-based line number.
        pub line: u32,
        /// 1-based column number.
        pub column: u32,
    }

    /// Key-value string pair used for frontmatter entries and custom directive attributes.
    #[nv_hybrid_struct]
    pub struct KeyValue {
        /// Attribute or frontmatter key.
        pub key: String,
        /// Stringified value.
        pub value: String,
    }

    /// Single syntax-highlighted token span within a source line.
    #[nv_hybrid_struct]
    pub struct HighlightSpan {
        /// Semantic token kind.
        pub kind: MdxTokenKind,
        /// Token text slice.
        pub text: String,
    }

    /// Single syntax-highlighted source line.
    #[nv_hybrid_struct]
    pub struct HighlightLine {
        /// 1-based line number.
        pub line_no: u32,
        /// True when flagged via fence highlight metadata.
        pub highlighted: bool,
        /// Ordered token spans covering this line.
        pub tokens: Vec<HighlightSpan>,
    }

    /// Fenced or indented code block with precomputed syntax highlighting.
    #[nv_hybrid_struct]
    pub struct CodeBlock {
        /// Optional fence language tag.
        pub lang: Option<String>,
        /// Optional block title from fence metadata.
        pub title: Option<String>,
        /// 1-based line numbers highlighted via fence metadata.
        pub highlight_lines: Vec<u32>,
        /// Whether line numbers should be displayed.
        pub show_line_numbers: bool,
        /// Whether this block is flagged as a live playground snippet.
        pub live: bool,
        /// Raw trailing fence metadata string.
        pub meta: String,
        /// Raw unhighlighted source code.
        pub code: String,
        /// Pre-tokenized syntax highlighting lines.
        pub highlighted: Vec<HighlightLine>,
        /// 1-based starting line number in the document.
        pub line: u32,
    }

    /// Typed prop value for declarative MDX component tags.
    #[nv_hybrid_tagged_enum]
    pub enum PropValue {
        /// UTF-8 string prop value.
        Text(String),
        /// 64-bit signed integer prop value.
        Integer(i64),
        /// 64-bit floating-point prop value.
        Number(f64),
        /// Boolean flag prop value.
        Flag(bool),
    }

    /// Single prop attribute attached to a declarative MDX component tag.
    #[nv_hybrid_struct]
    pub struct ComponentProp {
        /// Attribute name.
        pub name: String,
        /// Parsed typed prop value.
        pub value: PropValue,
        /// Source position of the attribute.
        pub pos: SourcePos,
    }

    /// Declarative MDX component invocation (self-closing or paired).
    #[nv_hybrid_struct]
    pub struct ComponentNode {
        /// PascalCase component name.
        pub name: String,
        /// Parsed prop attribute list.
        pub props: Vec<ComponentProp>,
        /// Nested child blocks (empty for self-closing tags).
        pub children: Vec<Block>,
        /// True when written in self-closing form.
        pub self_closing: bool,
        /// Source position of the opening tag.
        pub pos: SourcePos,
    }

    /// Single item inside an ordered or unordered list.
    #[nv_hybrid_struct]
    pub struct ListItem {
        /// Optional GFM task-list checkbox state (empty for regular items).
        pub checked: Option<bool>,
        /// Nested block content of this item.
        pub blocks: Vec<Block>,
        /// 1-based starting line number.
        pub line: u32,
    }

    /// Single cell in a GFM pipe table row or header.
    #[nv_hybrid_struct]
    pub struct TableCell {
        /// Parsed inline content inside this cell.
        pub inlines: Vec<Inline>,
    }

    /// Single body row in a GFM pipe table.
    #[nv_hybrid_struct]
    pub struct TableRow {
        /// Ordered cells in this row.
        pub cells: Vec<TableCell>,
    }

    /// Single tab panel inside a `:::tabs` directive.
    #[nv_hybrid_struct]
    pub struct TabItem {
        /// Tab button label.
        pub label: String,
        /// Nested body blocks for this tab.
        pub blocks: Vec<Block>,
        /// 1-based starting line number.
        pub line: u32,
    }

    /// Single numbered step inside a `:::steps` directive.
    #[nv_hybrid_struct]
    pub struct StepItem {
        /// Step heading title.
        pub title: String,
        /// Nested body blocks for this step.
        pub blocks: Vec<Block>,
        /// 1-based starting line number.
        pub line: u32,
    }

    /// Single link or content card inside a `:::cards` directive.
    #[nv_hybrid_struct]
    pub struct CardItem {
        /// Card heading title.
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
        pub line: u32,
    }

    /// Inline-level Markdown and MDX AST node.
    #[nv_hybrid_tagged_enum]
    pub enum Inline {
        /// Plain text run.
        Text(String),
        /// Strong / bold inline span.
        Strong(Vec<Inline>),
        /// Emphasis / italic inline span.
        Emphasis(Vec<Inline>),
        /// Strikethrough inline span.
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
        /// Inline code span.
        Code(String),
        /// Inline LaTeX math span.
        Math(String),
        /// Hyperlink with inline label children.
        Link {
            /// Parsed link label inlines.
            text: Vec<Inline>,
            /// Target URL or internal route.
            url: String,
            /// Optional hover title.
            title: Option<String>,
            /// Source location.
            pos: SourcePos,
        },
        /// Image element with alt text and destination URL.
        Image {
            /// Alternative text.
            alt: String,
            /// Image URL or path.
            url: String,
            /// Optional title.
            title: Option<String>,
            /// Optional explicit width in logical pixels.
            width: Option<u32>,
            /// Optional explicit height in logical pixels.
            height: Option<u32>,
            /// Source location.
            pos: SourcePos,
        },
        /// Bare or angle-bracket autolink.
        Autolink {
            /// Destination URL.
            url: String,
            /// Source location.
            pos: SourcePos,
        },
        /// Explicit hard line break.
        HardBreak,
        /// Inline declarative MDX component tag.
        InlineComponent(Box<ComponentNode>),
    }

    /// Fenced `:::` directive AST node.
    #[nv_hybrid_tagged_enum]
    pub enum DirectiveBlock {
        /// Admonition or callout box (`:::callout`).
        Callout {
            /// Callout semantic tone.
            kind: CalloutKind,
            /// Optional custom heading title.
            title: Option<String>,
            /// Nested body blocks.
            blocks: Vec<Block>,
            /// 1-based starting line number.
            line: u32,
        },
        /// Tabbed content group (`:::tabs`).
        Tabs {
            /// Ordered tab items.
            items: Vec<TabItem>,
            /// 1-based starting line number.
            line: u32,
        },
        /// Numbered step-by-step guide (`:::steps`).
        Steps {
            /// Ordered step items.
            items: Vec<StepItem>,
            /// 1-based starting line number.
            line: u32,
        },
        /// Card grid (`:::cards`).
        Cards {
            /// Card entries.
            items: Vec<CardItem>,
            /// Optional requested column count.
            cols: Option<u8>,
            /// 1-based starting line number.
            line: u32,
        },
        /// Embedded interactive playground island (`:::demo`).
        Demo {
            /// Registered playground identifier.
            id: String,
            /// Island hydration strategy.
            hydrate: IslandTrigger,
            /// Optional explicit height in logical pixels.
            height: Option<u32>,
            /// Optional demo caption or title.
            title: Option<String>,
            /// Optional companion blocks.
            blocks: Vec<Block>,
            /// 1-based starting line number.
            line: u32,
        },
        /// Extensible custom `:::<name>` directive.
        Custom {
            /// Directive name.
            name: String,
            /// Parsed key-value attributes.
            attrs: Vec<KeyValue>,
            /// Nested body blocks.
            blocks: Vec<Block>,
            /// 1-based starting line number.
            line: u32,
        },
    }

    /// Block-level Markdown and MDX AST node.
    #[nv_hybrid_tagged_enum]
    pub enum Block {
        /// ATX or Setext heading (`level` in `1..=6`).
        Heading {
            /// Heading depth (`1..=6`).
            level: u8,
            /// Unique URL anchor slug.
            id: String,
            /// Parsed inline children.
            content: Vec<Inline>,
            /// Flattened plain-text heading label.
            text: String,
            /// 1-based source line number.
            line: u32,
        },
        /// Paragraph block.
        Paragraph {
            /// Parsed inline content.
            content: Vec<Inline>,
            /// 1-based starting line number.
            line: u32,
        },
        /// Fenced or indented code block.
        CodeBlock(CodeBlock),
        /// Display LaTeX math block (`$$...$$`).
        Math {
            /// Raw LaTeX source content.
            latex: String,
            /// 1-based starting line number.
            line: u32,
        },
        /// Ordered or unordered list.
        List {
            /// True for numbered lists, false for bullet lists.
            ordered: bool,
            /// Starting number for ordered lists.
            start: u32,
            /// List items.
            items: Vec<ListItem>,
            /// 1-based starting line number.
            line: u32,
        },
        /// GFM pipe table.
        Table {
            /// Per-column alignments.
            alignments: Vec<MdxTableAlign>,
            /// Header row cells.
            headers: Vec<TableCell>,
            /// Body rows of inline cells.
            rows: Vec<TableRow>,
            /// 1-based starting line number.
            line: u32,
        },
        /// Quoted container block (`>`).
        Blockquote {
            /// Nested quoted blocks.
            blocks: Vec<Block>,
            /// 1-based starting line number.
            line: u32,
        },
        /// Horizontal rule (`---`, `***`, `___`).
        ThematicBreak {
            /// 1-based source line number.
            line: u32,
        },
        /// Fenced `:::` directive block.
        Directive(Box<DirectiveBlock>),
        /// Declarative MDX component invocation.
        Component(Box<ComponentNode>),
        /// Sanitized `<details>` / `<summary>` disclosure container block.
        Details {
            /// Summary heading inlines.
            summary: Vec<Inline>,
            /// Nested body blocks.
            blocks: Vec<Block>,
            /// Whether initially expanded (`<details open>`).
            open: bool,
            /// 1-based starting line number.
            line: u32,
        },
    }

    /// Table-of-contents heading entry extracted from a compiled document.
    #[nv_hybrid_struct]
    pub struct TocHeading {
        /// Heading depth (`1..=6`).
        pub level: u8,
        /// Unique URL anchor slug.
        pub id: String,
        /// Plain-text heading label.
        pub text: String,
        /// 1-based source line number.
        pub line: u32,
    }

    /// Compiled Markdown/MDX document with frontmatter, table of contents, and typed AST blocks.
    #[nv_hybrid_struct]
    pub struct CompiledDocument {
        /// Normalized document route.
        pub route: String,
        /// Original relative source file path.
        pub source_path: String,
        /// Resolved document title.
        pub title: String,
        /// Resolved summary description.
        pub description: String,
        /// Flattened frontmatter key-value pairs.
        pub frontmatter: Vec<KeyValue>,
        /// Extracted table-of-contents headings.
        pub toc: Vec<TocHeading>,
        /// Parsed top-level AST blocks.
        pub blocks: Vec<Block>,
        /// Concatenated plain text for excerpts and search.
        pub plain_text: String,
    }

    /// Configuration controlling live tail preview behavior during streaming Markdown parsing.
    #[nv_hybrid_struct]
    pub struct StreamOptions {
        /// When true, unclosed inline delimiters in the active tail are speculatively closed.
        pub close_unclosed_inlines: bool,
        /// When true, in-progress fenced code blocks in the active tail are syntax highlighted.
        pub highlight_streaming_code: bool,
    }

    /// Incremental update returned by `stream_push_chunk` and `stream_finish`.
    #[nv_hybrid_struct]
    pub struct StreamUpdate {
        /// Inclusive start index of newly committed blocks in the parser's committed list.
        pub committed_start: u32,
        /// Exclusive end index of newly committed blocks in the parser's committed list.
        pub committed_end: u32,
        /// True when a late link reference definition invalidated previously committed blocks.
        pub committed_invalidated: bool,
        /// True when the active trailing preview blocks changed during this update.
        pub tail_changed: bool,
        /// Newly committed top-level AST blocks (or all committed blocks when `committed_invalidated` is true).
        pub new_committed: Vec<Block>,
        /// Current in-progress trailing AST blocks (empty after `stream_finish`).
        pub tail: Vec<Block>,
        /// True once `stream_finish` has finalized the stream.
        pub finished: bool,
    }

    /// Input document compiled and indexed by `search_build`.
    #[nv_hybrid_struct]
    pub struct SearchDocInput {
        /// Normalized page route.
        pub route: String,
        /// Source file path for relative link resolution.
        pub source_path: String,
        /// Raw Markdown or MDX document source.
        pub source: String,
    }

    /// Ranked full-text search hit returned by `search_query`.
    #[nv_hybrid_struct]
    pub struct SearchHit {
        /// Normalized page route.
        pub route: String,
        /// Page title.
        pub title: String,
        /// Matched heading section title.
        pub section: String,
        /// Matched heading anchor slug (empty for the page root entry).
        pub anchor: String,
        /// Preview text excerpt.
        pub excerpt: String,
        /// Combined relevance score (higher is better).
        pub score: f32,
    }

    /// Markdown/MDX parser, AST compiler, syntax highlighter, streaming parser, and search service.
    #[nv_hybrid_module(name = "Mdx", binding = "direct", impl = "rust")]
    pub trait MdxSpec {
        /// Compiles a single Markdown or MDX document into frontmatter, TOC, and typed AST blocks.
        fn compile_document(
            &self,
            route: String,
            source_path: String,
            source: String,
        ) -> CompiledDocument;

        /// Parses leading `---` or `+++` frontmatter into key-value pairs.
        fn parse_frontmatter(&self, source: String) -> Vec<KeyValue>;

        /// Highlights `code` using the bytecode grammar matching `language` (falls back to plain text).
        fn highlight_code(&self, language: String, code: String) -> Vec<HighlightLine>;

        /// Returns true when `url` uses a safe scheme (rejecting `javascript:`, `vbscript:`, and unsafe `data:`).
        fn is_safe_url(&self, url: String) -> bool;

        /// Generates a deterministic GitHub-style heading anchor slug from `text`.
        fn slugify(&self, text: String) -> String;

        /// Creates an incremental streaming Markdown parser handle configured with `options`.
        fn stream_create(&self, options: StreamOptions) -> StreamParserHandle;

        /// Appends a UTF-8 chunk to the streaming parser and returns newly committed and trailing AST blocks.
        fn stream_push_chunk(
            &self,
            handle: StreamParserHandle,
            chunk: String,
        ) -> Result<StreamUpdate, NvModStatus>;

        /// Finalizes the streaming parser, flushing remaining trailing blocks into the committed list.
        fn stream_finish(&self, handle: StreamParserHandle) -> Result<StreamUpdate, NvModStatus>;

        /// Destroys a streaming parser handle and releases its internal buffers.
        fn stream_destroy(&self, handle: StreamParserHandle) -> Result<(), NvModStatus>;

        /// Returns the count of currently open streaming parser handles.
        fn live_stream_count(&self) -> u32;

        /// Compiles `docs` and builds a ranked full-text search index handle.
        fn search_build(&self, docs: Vec<SearchDocInput>) -> Result<SearchIndexHandle, NvModStatus>;

        /// Serializes a search index handle into a compact XXH64-verified binary payload.
        fn search_encode(&self, handle: SearchIndexHandle) -> Result<Vec<u8>, NvModStatus>;

        /// Decodes and validates a binary search index payload into a queryable handle.
        fn search_decode(&self, bytes: Vec<u8>) -> Result<SearchIndexHandle, NvModStatus>;

        /// Queries a search index handle and returns up to `limit` ranked hits.
        fn search_query(
            &self,
            handle: SearchIndexHandle,
            text: String,
            limit: u32,
        ) -> Result<Vec<SearchHit>, NvModStatus>;

        /// Destroys a search index handle and frees its index tables.
        fn search_destroy(&self, handle: SearchIndexHandle) -> Result<(), NvModStatus>;

        /// Returns the count of currently open search index handles.
        fn live_search_count(&self) -> u32;
    }
}

pub use ffi::*;
