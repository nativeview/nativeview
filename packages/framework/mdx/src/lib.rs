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

#[cfg(feature = "compile")]
use std::fmt;
use std::sync::Arc;

#[cfg(feature = "compile")]
#[macro_use]
pub mod spec;

pub mod api;
pub mod ast;
mod ast_meta;
#[cfg(feature = "compile")]
pub mod codegen;
#[cfg(feature = "compile")]
pub mod direct;
#[cfg(feature = "compile")]
mod directive;
#[cfg(feature = "compile")]
pub mod frontmatter;
pub mod highlight;
#[cfg(feature = "compile")]
pub mod include;
pub mod inline;
#[cfg(feature = "compile")]
mod tag;
#[cfg(feature = "compile")]
mod meta_toml;
pub mod nav;
pub mod page_codec;
#[cfg(feature = "compile")]
pub mod parser;
#[cfg(feature = "compile")]
pub mod relative_links;
#[cfg(feature = "compile")]
pub mod runtime_service;
pub mod search;
#[cfg(feature = "compile")]
pub mod stream;
#[cfg(feature = "compile")]
pub mod to_markdown;
pub mod validate;

#[cfg(all(feature = "cdylib", feature = "compile", nv_runtime_module))]
mod cdylib_exports;

#[cfg(feature = "compile")]
pub use direct::DirectMdxEngine;
#[cfg(feature = "compile")]
pub use runtime_service::{
    MdxRuntimeServiceHandle, MdxRuntimeServiceOps, mdx_runtime_service,
    register_mdx_direct_service, unregister_mdx_direct_service, wire_to_direct_mdx_service,
};

pub use api::{
    API_INDEX_FILE_NAME, API_INDEX_MAGIC, API_INDEX_VERSION, API_MANIFEST_FILE_NAME, ApiCrate,
    ApiIndex, ApiIndexError, ApiItem, ApiItemKind, ApiLanguage, ApiMember, ApiMemberExample,
    ApiMemberKind, ApiRouteMatch, ApiScope, ApiSearchHit, CodeRef, CodeRefTarget, LinkedRun,
    ResolvedApiLink, StoredCodeRefs, api_crate_shard_path, extract_member_examples,
    member_prose_for_display,
    first_doc_summary, highlighted_source, is_valid_api_route, overlay_code_refs,
    strip_member_examples_section,
};
#[cfg(feature = "compile")]
pub use api::{rust_std_doc_url, std_doc_url};
pub use ast::{
    Block, CalloutKind, CardItem, CodeBlock, CompiledPage, CompiledSite, ComponentNode,
    ComponentProp, DirectiveBlock, Frontmatter, Inline, IslandTrigger, ListItem, LiveBlock,
    MdxTableAlign, PropValue, SlugGenerator, SourcePos, StepItem, TabItem, TocHeading,
    normalize_route, slugify,
};
#[cfg(feature = "compile")]
pub use codegen::{SiteCodegenOptions, generate_rust_module};
#[cfg(feature = "compile")]
pub use frontmatter::parse_frontmatter;
pub use highlight::{
    CodeHighlighter, HighlightLine, HighlightSpan, HighlightTokenRef, HighlightedCode,
    IncrementalHighlighter, Language, LimnHighlighter, MdxTokenKind, each_highlight_token,
    highlight_code, highlight_code_into, highlight_code_with, highlight_lines_from_tokens,
    highlight_lines_from_tokens_into, warm_highlighter,
};
#[cfg(feature = "compile")]
pub use include::{ExpandedIncludes, expand_code_includes};
pub use inline::{inline_plain_text, is_safe_url};
#[cfg(feature = "compile")]
pub use inline::parse_inlines;
pub use nav::{
    COLOCATED_DOCS_ROOTS, ColocatedCrate, NavLink, NavNode, NavTree, PrevNext, SiteSource,
    colocated_crates, route_from_source_path,
};
#[cfg(feature = "compile")]
pub use nav::{MetaEntry, build_navigation, parse_meta_toml};
pub use page_codec::{
    NAV_MANIFEST_FILE_NAME, NAV_MANIFEST_MAGIC, NAV_MANIFEST_VERSION, NavManifest,
    NavManifestCodec, NavPageMeta, PAGE_MAGIC, PAGE_VERSION, PageCodec, PageCodecError,
    PageLoader, page_asset_slug,
};
#[cfg(feature = "compile")]
pub use parser::{ParsedBody, parse_markdown_body, parse_markdown_body_with_highlighter};
pub use search::{
    Posting, SEARCH_INDEX_FILE_NAME, SEARCH_INDEX_MAGIC, SEARCH_INDEX_VERSION, SearchDoc,
    SearchHit, SearchHitRef, SearchIndex, SearchIndexError, SearchQueryScratch,
};
#[cfg(feature = "compile")]
pub use stream::{StreamDelta, StreamOptions, StreamingMarkdownParser};
pub use validate::{
    LANG_ONLY_COMPONENT, LANG_TABS_COMPONENT, code_block_sdk_language, is_allowed_badge,
    parse_lang_only_languages,
};
#[cfg(feature = "compile")]
pub use validate::{
    ChildPropRef, ComponentRegistry, ComponentSchema, DOCS_CONTENT_DIR, Diagnostic, DiagnosticKind,
    DiagnosticSeverity, DocsDiagnostic, IncompleteLangTabs, LANGTABS_ALLOWLIST_PATH, LangPageIssue,
    LangTabsCompleteness, LangTabsCoverage, MdxPropType, PropSchema, UnwrappedRustCodeBlock,
    VALID_PAGE_TYPES, check_blocks_langtabs_complete, content_page_allows_partial_langtabs,
    find_incomplete_langtabs, find_unwrapped_rust_code_blocks, frontmatter_is_rust_only,
    is_doc_page_path, parse_langtabs_allowlist, validate_langtabs_allowlist_format,
    validate_meta_manifests, validate_page_guidelines, validate_page_lang_blocks,
    validate_page_lang_blocks_with_coverage, validate_site, validate_site_guidelines,
    validate_site_with_api,
};

/// Compilation options for [`compile_document_with_options`] and [`compile_site`].
#[cfg(feature = "compile")]
#[derive(Clone, Default)]
pub struct CompileOptions {
    /// Whether pages with `draft: true` in frontmatter are included in the compiled site.
    pub include_drafts: bool,
    /// Optional pluggable syntax highlighter invoked during compilation for fenced and indented
    /// code blocks (falls back to `limn-hl` when `None` or returning `None`).
    pub code_highlighter: Option<Arc<dyn CodeHighlighter>>,
}

#[cfg(feature = "compile")]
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

#[cfg(feature = "compile")]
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
#[cfg(feature = "compile")]
pub fn compile_document(route: &str, source_path: &str, source: &str) -> CompiledPage {
    compile_document_with_options(route, source_path, source, &CompileOptions::default())
}

/// Compile a single `.md` or `.mdx` document into a [`CompiledPage`] using explicit [`CompileOptions`].
#[cfg(feature = "compile")]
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
        code_refs: None,
    }
}

/// Compile an entire [`SiteSource`] into a [`CompiledSite`] (pages, navigation, pagination, and
/// binary [`SearchIndex`]).
#[cfg(feature = "compile")]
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

    CompiledSite::new(pages, nav, prev_next, search_index)
}

#[cfg(feature = "compile")]
#[derive(Clone)]
enum LazyPageSource {
    Owned(String),
    Loader(std::sync::Arc<dyn Fn(&str) -> String + Send + Sync>),
}

#[cfg(feature = "compile")]
impl std::fmt::Debug for LazyPageSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Owned(s) => f.debug_tuple("Owned").field(&s.len()).finish(),
            Self::Loader(_) => f.write_str("Loader(..)"),
        }
    }
}

#[cfg(feature = "compile")]
#[derive(Debug, Clone)]
pub(crate) struct LazyCompiledPage {
    source_path: String,
    source: LazyPageSource,
    compiled: std::sync::Arc<std::sync::OnceLock<CompiledPage>>,
}

#[cfg(feature = "compile")]
impl LazyCompiledPage {
    pub(crate) fn get_or_compile(&self, route: &str) -> &CompiledPage {
        self.compiled.get_or_init(|| match &self.source {
            LazyPageSource::Owned(src) => compile_document(route, &self.source_path, src),
            LazyPageSource::Loader(load) => {
                let src = load(&self.source_path);
                compile_document(route, &self.source_path, &src)
            }
        })
    }
}

pub(crate) use page_codec::RemotePageSlot;

/// Parses only frontmatter plus fallback title/description for a document without parsing its
/// Markdown AST or running syntax highlighting.
#[cfg(feature = "compile")]
#[must_use]
pub fn compile_document_metadata(route: &str, source_path: &str, source: &str) -> CompiledPage {
    let (frontmatter, body, _body_start_line) = parse_frontmatter(source);
    let norm_route = normalize_route(route);

    let mut first_h1: Option<String> = None;
    let mut first_para: Option<String> = None;
    let mut in_fence = false;
    for raw_line in body.lines() {
        let line = raw_line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || line.is_empty() {
            continue;
        }
        if let Some(h1) = line.strip_prefix("# ") {
            if first_h1.is_none() {
                first_h1 = Some(h1.trim().to_owned());
            }
            continue;
        }
        if !line.starts_with('#') && !line.starts_with('<') && first_para.is_none() {
            first_para = Some(line.to_owned());
        }
        if first_h1.is_some() && first_para.is_some() {
            break;
        }
    }

    let title = frontmatter.title.clone().or(first_h1).unwrap_or_default();
    let description = frontmatter.description.clone().or(first_para).unwrap_or_default();
    CompiledPage {
        source_path: source_path.to_owned(),
        frontmatter,
        title,
        description,
        ..CompiledPage::stub(norm_route)
    }
}

impl CompiledSite {
    /// Constructs a [`CompiledSite`] with eagerly compiled pages.
    #[must_use]
    pub fn new(
        pages: Vec<CompiledPage>,
        nav: NavTree,
        prev_next: std::collections::BTreeMap<String, PrevNext>,
        search_index: SearchIndex,
    ) -> Self {
        Self {
            pages,
            nav,
            prev_next,
            search_index: Arc::new(search_index),
            #[cfg(feature = "compile")]
            lazy_pages: std::collections::BTreeMap::new(),
            remote_pages: std::collections::BTreeMap::new(),
        }
    }

    /// Returns `true` if `route` exists in this site without compiling its body.
    #[must_use]
    pub fn has_page(&self, route: &str) -> bool {
        let norm = normalize_route(route);
        if self.remote_pages.contains_key(&norm) {
            return true;
        }
        #[cfg(feature = "compile")]
        if self.lazy_pages.contains_key(&norm) {
            return true;
        }
        self.pages.iter().any(|p| p.route == norm)
    }

    /// Look up a compiled page by normalized route (e.g. `"/guides/routing"`), compiling and
    /// caching its body on first access when created via `Self::compile_lazy`.
    pub fn page(&self, route: &str) -> Option<&CompiledPage> {
        let norm = normalize_route(route);
        if let Some(page) = self.remote_pages.get(&norm).and_then(RemotePageSlot::page) {
            return Some(page);
        }
        #[cfg(feature = "compile")]
        if let Some(lazy) = self.lazy_pages.get(&norm) {
            return Some(lazy.get_or_compile(&norm));
        }
        self.pages.iter().find(|p| p.route == norm)
    }

    /// Returns the first non-draft page, compiling it on demand when lazily backed.
    pub fn first_page(&self) -> Option<&CompiledPage> {
        self.pages.first().and_then(|p| self.page(&p.route).or(Some(p)))
    }

    /// Builds navigation and route metadata eagerly while deferring full Markdown parsing and
    /// syntax highlighting of each page until [`Self::page`] is requested for that route.
    #[cfg(feature = "compile")]
    #[must_use]
    pub fn compile_lazy(source: &SiteSource, search_index: SearchIndex) -> Self {
        let mut pages = Vec::new();
        let mut lazy_pages = std::collections::BTreeMap::new();
        for (rel_path, content) in source.doc_files() {
            let route = route_from_source_path(rel_path);
            let meta = compile_document_metadata(&route, rel_path, content);
            if meta.frontmatter.draft {
                continue;
            }
            lazy_pages.insert(
                meta.route.clone(),
                LazyCompiledPage {
                    source_path: rel_path.to_owned(),
                    source: LazyPageSource::Owned(content.to_owned()),
                    compiled: std::sync::Arc::new(std::sync::OnceLock::new()),
                },
            );
            pages.push(meta);
        }
        let (nav, prev_next) = build_navigation(source, &pages);
        Self {
            pages,
            nav,
            prev_next,
            search_index: Arc::new(search_index),
            lazy_pages,
            remote_pages: std::collections::BTreeMap::new(),
        }
    }

    /// Builds navigation and route metadata from lightweight `meta_source` (e.g. `_meta.toml` +
    /// frontmatter headers) while loading each full document on demand via `loader` when
    /// [`Self::page`] is first requested for that route.
    #[cfg(feature = "compile")]
    #[must_use]
    pub fn compile_lazy_with_loader(
        meta_source: &SiteSource,
        search_index: SearchIndex,
        loader: impl Fn(&str) -> String + Send + Sync + 'static,
    ) -> Self {
        let loader: std::sync::Arc<dyn Fn(&str) -> String + Send + Sync> =
            std::sync::Arc::new(loader);
        let mut pages = Vec::new();
        let mut lazy_pages = std::collections::BTreeMap::new();
        for (rel_path, header) in meta_source.doc_files() {
            let route = route_from_source_path(rel_path);
            let meta = compile_document_metadata(&route, rel_path, header);
            if meta.frontmatter.draft {
                continue;
            }
            lazy_pages.insert(
                meta.route.clone(),
                LazyCompiledPage {
                    source_path: rel_path.to_owned(),
                    source: LazyPageSource::Loader(std::sync::Arc::clone(&loader)),
                    compiled: std::sync::Arc::new(std::sync::OnceLock::new()),
                },
            );
            pages.push(meta);
        }
        let (nav, prev_next) = build_navigation(meta_source, &pages);
        Self {
            pages,
            nav,
            prev_next,
            search_index: Arc::new(search_index),
            lazy_pages,
            remote_pages: std::collections::BTreeMap::new(),
        }
    }
}

/// Compile a site and immediately run compile-time schema & cross-link validation.
#[cfg(feature = "compile")]
pub fn compile_site_with_validation(
    source: &SiteSource,
    options: &CompileOptions,
    registry: &ComponentRegistry,
) -> (CompiledSite, Vec<Diagnostic>) {
    let site = compile_site(source, options);
    let diagnostics = validate_site(&site, registry);
    (site, diagnostics)
}

#[cfg(all(doctest, feature = "compile"))]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/getting-started.mdx")]
    pub struct GettingStartedMdx;
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;
}
