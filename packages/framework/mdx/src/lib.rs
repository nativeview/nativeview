//! Pure-Rust Markdown & declarative `.mdx` compiler, syntax highlighter, `_meta.toml` navigation
//! builder, compile-time validator, and compact binary full-text [`SearchIndex`].
//!
//! `nativeview-mdx` parses full CommonMark + GFM (reference links/images, Setext headings,
//! indented & fenced code blocks, recursive nested lists & blockquotes, pipe tables with
//! code-span/escaped pipes, task lists, autolink literals, single/double-tilde strikethrough, and
//! HTML5 character references), fenced `:::` directives (`callout`, `tabs`, `steps`, `cards`,
//! `demo`), and typed `<Component prop=... />` MDX tags with zero runtime JavaScript. Re-exported
//! from the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate as `nativeview::mdx`
//! (behind the `docs` feature).
//!
//! ![MDX and NativeView Docs Pipeline](https://nativeview.org/assets/docs/framework-docs-mdx.svg)
//!
//! ## Quick Start
//!
//! Add `nativeview-mdx` directly or enable `features = ["docs"]` on `nativeview`:
//!
//! ```toml
//! [dependencies]
//! nativeview-mdx = "0.1"
//! ```
//!
//! Compile a single `.mdx` document or build an entire documentation site with navigation and a
//! ranked full-text [`SearchIndex`]:
//!
//! ```rust
//! use nativeview_mdx::{
//!     CompileOptions, ComponentRegistry, SiteSource, compile_document, compile_site_with_validation,
//! };
//!
//! let page = compile_document(
//!     "/intro",
//!     "intro.mdx",
//!     "---\ntitle: Introduction\n---\n\n# Welcome\n\nBuild **native** docs in Rust.",
//! );
//! assert_eq!(page.title, "Introduction");
//! assert!(!page.blocks.is_empty());
//!
//! let mut source = SiteSource::new();
//! source.insert("index.mdx", "---\ntitle: Home\n---\n\n# Home\n\nSearchable content.");
//! let (site, diagnostics) = compile_site_with_validation(
//!     &source,
//!     &CompileOptions::default(),
//!     &ComponentRegistry::with_default_docs_components(),
//! );
//! assert!(diagnostics.is_empty());
//! assert!(!site.search_index.query("searchable", 5).is_empty());
//! ```
//!
//! ## Architecture & Key Modules
//!
//! - **Compilation entrypoints**: [`compile_document`], [`compile_site`], and
//!   [`compile_site_with_validation`] produce [`CompiledPage`] and [`CompiledSite`].
//! - **AST & Frontmatter** ([`ast`], [`frontmatter`], [`parser`], [`inline`]): typed [`Block`],
//!   [`Inline`], [`DirectiveBlock`], [`ComponentNode`], and YAML/TOML [`Frontmatter`].
//! - **Incremental Streaming** ([`stream`]): [`StreamingMarkdownParser`] with `O(tail)` per-chunk
//!   updates, immutable committed prefix, speculative inline closing, and exact `finish()` parity.
//! - **Syntax Highlighting** ([`highlight`]): bytecode-driven [`limn-hl`](https://crates.io/crates/limn-hl)
//!   highlighter supporting ~85 languages ([`Language`]) with owned line output ([`highlight_code`])
//!   and zero-allocation token streaming ([`each_highlight_token`], [`HighlightTokenRef`]).
//! - **Navigation & Codegen** ([`nav`], [`codegen`]): Nextra-style `_meta.toml` [`NavTree`]
//!   builder ([`build_navigation`]) and deterministic Rust module emitter ([`generate_rust_module`]).
//! - **Binary Full-Text Search** ([`search`]): zero-server [`SearchIndex`] with prefix + trigram
//!   ranking, zero-alloc [`SearchQueryScratch`] queries, and XXH64-checked binary encoding.
//! - **Compile-Time Validation** ([`validate`]): [`ComponentRegistry`] prop schema checks plus
//!   internal link, heading anchor, and `_meta.toml` manifest validation.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::fmt;
use std::sync::Arc;

pub mod api;
pub mod ast;
pub mod codegen;
mod directive;
pub mod frontmatter;
pub mod highlight;
pub mod inline;
mod tag;
mod meta_toml;
pub mod nav;
pub mod parser;
pub mod relative_links;
pub mod search;
pub mod stream;
pub mod validate;

pub use api::{
    API_INDEX_FILE_NAME, API_INDEX_MAGIC, API_INDEX_VERSION, ApiCrate, ApiIndex, ApiIndexError,
    ApiItem, ApiItemKind, ApiMember, ApiMemberKind, ApiRouteMatch, ApiSearchHit, ResolvedApiLink,
    first_doc_summary,
};
pub use ast::{
    Block, CalloutKind, CardItem, CodeBlock, CompiledPage, CompiledSite, ComponentNode,
    ComponentProp, DirectiveBlock, Frontmatter, Inline, IslandTrigger, ListItem, LiveBlock,
    PropValue, SlugGenerator, SourcePos, StepItem, TabItem, MdxTableAlign, TocHeading,
    normalize_route, slugify,
};
pub use codegen::{SiteCodegenOptions, generate_rust_module};
pub use frontmatter::parse_frontmatter;
pub use highlight::{
    CodeHighlighter, HighlightLine, HighlightSpan, HighlightTokenRef, Language, LimnHighlighter,
    MdxTokenKind, each_highlight_token, highlight_code, highlight_code_with,
    highlight_lines_from_tokens, warm_highlighter,
};
pub use inline::{inline_plain_text, is_safe_url, parse_inlines};
pub use nav::{
    MetaEntry, NavLink, NavNode, NavTree, PrevNext, SiteSource, build_navigation, parse_meta_toml,
    route_from_source_path,
};
pub use parser::{ParsedBody, parse_markdown_body, parse_markdown_body_with_highlighter};
pub use search::{
    Posting, SEARCH_INDEX_FILE_NAME, SEARCH_INDEX_MAGIC, SEARCH_INDEX_VERSION, SearchDoc,
    SearchHit, SearchHitRef, SearchIndex, SearchIndexError, SearchQueryScratch,
};
pub use stream::{StreamDelta, StreamOptions, StreamingMarkdownParser};
pub use validate::{
    ChildPropRef, ComponentRegistry, ComponentSchema, Diagnostic, DiagnosticKind, DiagnosticSeverity,
    DocsDiagnostic, PropSchema, MdxPropType, validate_meta_manifests, validate_site,
};

/// Compilation options for [`compile_document_with_options`] and [`compile_site`].
#[derive(Clone, Default)]
pub struct CompileOptions {
    /// Whether pages with `draft: true` in frontmatter are included in the compiled site.
    pub include_drafts: bool,
    /// Optional pluggable syntax highlighter invoked during compilation for fenced and indented
    /// code blocks (falls back to `limn-hl` when `None` or returning `None`).
    pub code_highlighter: Option<Arc<dyn CodeHighlighter>>,
}

impl fmt::Debug for CompileOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompileOptions")
            .field("include_drafts", &self.include_drafts)
            .field(
                "code_highlighter",
                &self.code_highlighter.as_ref().map(|_| "<CodeHighlighter>"),
            )
            .finish()
    }
}

impl CompileOptions {
    /// Sets whether draft pages are included in the compiled site.
    #[must_use]
    pub fn with_include_drafts(mut self, include_drafts: bool) -> Self {
        self.include_drafts = include_drafts;
        self
    }

    /// Attaches a pluggable [`CodeHighlighter`] used while compiling code blocks.
    #[must_use]
    pub fn with_code_highlighter(mut self, highlighter: impl CodeHighlighter + 'static) -> Self {
        self.code_highlighter = Some(Arc::new(highlighter));
        self
    }

    /// Attaches a shared [`CodeHighlighter`] used while compiling code blocks.
    #[must_use]
    pub fn with_shared_code_highlighter(mut self, highlighter: Arc<dyn CodeHighlighter>) -> Self {
        self.code_highlighter = Some(highlighter);
        self
    }
}

/// Compile a single `.md` or `.mdx` document into a [`CompiledPage`].
///
/// # Examples
///
/// ```rust
/// use nativeview_mdx::compile_document;
///
/// let page = compile_document("/guide/", "guide.mdx", "# Guide\n\nHello world.");
/// assert_eq!(page.route, "/guide");
/// assert_eq!(page.title, "Guide");
/// ```
pub fn compile_document(route: &str, source_path: &str, source: &str) -> CompiledPage {
    compile_document_with_options(route, source_path, source, &CompileOptions::default())
}

/// Compile a single `.md` or `.mdx` document into a [`CompiledPage`] using explicit [`CompileOptions`].
pub fn compile_document_with_options(
    route: &str,
    source_path: &str,
    source: &str,
    options: &CompileOptions,
) -> CompiledPage {
    let (frontmatter, body, body_start_line) = parse_frontmatter(source);
    let norm_route = normalize_route(route);
    let mut parsed = parse_markdown_body_with_highlighter(
        body,
        body_start_line,
        &frontmatter,
        &norm_route,
        options.code_highlighter.as_deref(),
    );

    let title = frontmatter
        .title
        .clone()
        .or_else(|| {
            parsed
                .toc
                .iter()
                .find(|h| h.level == 1)
                .map(|h| h.text.clone())
        })
        .unwrap_or_default();

    let description = frontmatter.description.clone().unwrap_or_else(|| {
        parsed
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Paragraph { content, .. } => {
                    let text = inline_plain_text(content).trim().to_string();
                    if text.is_empty() { None } else { Some(text) }
                }
                _ => None,
            })
            .unwrap_or_default()
    });

    // Generated pages (API reference) have no source file to be relative to.
    if !source_path.is_empty() {
        let base = relative_links::link_base(&norm_route, source_path);
        relative_links::resolve_relative_links(&mut parsed.blocks, &base);
    }

    CompiledPage {
        route: norm_route,
        source_path: source_path.to_string(),
        frontmatter,
        title,
        description,
        toc: parsed.toc,
        blocks: parsed.blocks,
        live_blocks: parsed.live_blocks,
        plain_text: parsed.plain_text,
        markdown: body.to_string(),
    }
}

impl CompiledPage {
    /// Standalone Markdown of the page for copying into other tools: the authored body, preceded
    /// by `# title` and a `> description` quote when the body does not open with its own H1.
    pub fn markdown_document(&self) -> String {
        let body = self.markdown.trim();
        if body.lines().find(|l| !l.trim().is_empty()).is_some_and(|l| l.starts_with("# ")) {
            return format!("{body}\n");
        }
        let mut out = format!("# {}\n\n", self.title);
        if !self.description.trim().is_empty() {
            out.push_str("> ");
            out.push_str(self.description.trim());
            out.push_str("\n\n");
        }
        if !body.is_empty() {
            out.push_str(body);
            out.push('\n');
        }
        out
    }
}

/// Compile an entire [`SiteSource`] into a [`CompiledSite`] (pages, navigation, pagination, and
/// binary [`SearchIndex`]).
pub fn compile_site(source: &SiteSource, options: &CompileOptions) -> CompiledSite {
    let mut pages = Vec::new();
    for (rel_path, content) in source.doc_files() {
        let route = route_from_source_path(rel_path);
        let page = compile_document_with_options(&route, rel_path, content, options);
        if page.frontmatter.draft && !options.include_drafts {
            continue;
        }
        pages.push(page);
    }

    let (nav, prev_next) = build_navigation(source, &pages);
    let search_index = SearchIndex::build(&pages);

    CompiledSite {
        pages,
        nav,
        prev_next,
        search_index,
    }
}

/// Compile a site and immediately run compile-time schema & cross-link validation.
pub fn compile_site_with_validation(
    source: &SiteSource,
    options: &CompileOptions,
    registry: &ComponentRegistry,
) -> (CompiledSite, Vec<Diagnostic>) {
    let site = compile_site(source, options);
    let diagnostics = validate_site(&site, registry);
    (site, diagnostics)
}
