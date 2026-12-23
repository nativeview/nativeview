//! Compile-time MDX component schema, internal route, and heading-anchor validator.

#[cfg(feature = "compile")]
mod guidelines;
#[cfg(feature = "compile")]
mod langtabs;
#[cfg(feature = "compile")]
mod meta;
pub(crate) mod runtime;
#[cfg(feature = "compile")]
mod schema;
#[cfg(feature = "compile")]
mod site;

pub use self::runtime::{
    LANG_ONLY_COMPONENT, LANG_TABS_COMPONENT, code_block_sdk_language, is_allowed_badge,
    parse_lang_only_languages,
};

#[cfg(feature = "compile")]
pub use self::guidelines::{
    EXTRA_HYPE_ADJECTIVES, FORBIDDEN_INTERNAL_TERMS, FORBIDDEN_INTERNAL_TYPES,
    FORBIDDEN_PROMO_WORDS, VALID_PAGE_TYPES, contains_internal_type, contains_layer_number,
    contains_word_phrase, validate_page_guidelines, validate_site_guidelines,
};
#[cfg(feature = "compile")]
pub use self::langtabs::{
    DOCS_CONTENT_DIR, IncompleteLangTabs, LANGTABS_ALLOWLIST_PATH, LangPageIssue,
    LangTabsCompleteness, LangTabsCoverage, UnwrappedRustCodeBlock,
    check_blocks_langtabs_complete, content_page_allows_partial_langtabs,
    find_incomplete_langtabs, find_unwrapped_rust_code_blocks, frontmatter_is_rust_only,
    is_doc_page_path, parse_langtabs_allowlist, validate_langtabs_allowlist_format,
    validate_page_lang_blocks, validate_page_lang_blocks_with_coverage,
};
#[cfg(feature = "compile")]
pub use self::meta::{DocsDiagnostic, validate_meta_manifests};
#[cfg(feature = "compile")]
pub use self::schema::{ChildPropRef, ComponentRegistry, ComponentSchema, MdxPropType, PropSchema};
#[cfg(feature = "compile")]
pub use self::site::{is_valid_api_route, validate_site, validate_site_with_api};

/// Severity level of a validation [`Diagnostic`].
#[cfg(feature = "compile")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    /// Hard validation failure.
    Error,
    /// Non-fatal advisory warning.
    Warning,
}

/// Classification of a compile-time MDX validation [`Diagnostic`].
#[cfg(feature = "compile")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticKind {
    /// Component tag is not registered in [`ComponentRegistry`].
    UnknownComponent,
    /// Required component prop was omitted.
    MissingRequiredProp,
    /// Prop is not declared on the component schema.
    UnknownProp,
    /// Prop value type does not match its schema.
    PropTypeMismatch,
    /// Children were supplied to a childless component.
    ChildrenNotAllowed,
    /// Prop names a child (see [`ChildPropRef`]) that does not exist.
    UnresolvedChildRef,
    /// Internal link targets a route that does not exist in the site.
    BrokenInternalLink,
    /// Internal link `#anchor` does not match any heading on the target page.
    BrokenAnchor,
    /// Page has neither frontmatter `title` nor an H1 heading.
    EmptyTitle,
    /// Multiple source files resolved to the same normalized route.
    DuplicateRoute,
    /// Link, autolink, or image uses a dangerous URL scheme (`javascript:`, `vbscript:`, unsafe `data:`).
    UnsafeUrlScheme,
    /// Frontmatter `type:` is missing or not one of the allowed page types.
    GuidelinePageType,
    /// Heading violates sentence case, word limit, code-span, parenthesis, or type-list rules.
    GuidelineHeading,
    /// Sentence exceeds the maximum of 2 inline code spans.
    GuidelineInlineCodeDensity,
    /// Public page contains a forbidden engine-internal term.
    GuidelineInternalTerm,
    /// Public page contains a forbidden promotional adjective.
    GuidelinePromotionalWord,
    /// Title, heading, or badge uses a count as a selling point.
    GuidelineSellingPointCount,
    /// Rust fenced code block is inline instead of included via `file=…`.
    GuidelineInlineRustSnippet,
}

/// Actionable compile-time validation diagnostic with 1-based file location.
#[cfg(feature = "compile")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Error or warning severity.
    pub severity: DiagnosticSeverity,
    /// Machine-readable diagnostic category.
    pub kind: DiagnosticKind,
    /// Relative source file path.
    pub file: String,
    /// 1-based line number.
    pub line: usize,
    /// 1-based column number.
    pub column: usize,
    /// Human-readable error message.
    pub message: String,
}
