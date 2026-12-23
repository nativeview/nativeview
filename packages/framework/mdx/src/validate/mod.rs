//! Compile-time MDX component schema, internal route, and heading-anchor validator.

use std::collections::{HashMap, HashSet};

use crate::ast::{
    Block, CompiledPage, CompiledSite, ComponentNode, DirectiveBlock, Inline, PropValue, SourcePos,
    normalize_route,
};

mod guidelines;
mod langtabs;
mod meta;
mod schema;
pub use self::guidelines::{
    EXTRA_HYPE_ADJECTIVES, FORBIDDEN_INTERNAL_TERMS, FORBIDDEN_INTERNAL_TYPES,
    FORBIDDEN_PROMO_WORDS, VALID_PAGE_TYPES, contains_internal_type, contains_layer_number,
    contains_word_phrase, is_allowed_badge, validate_page_guidelines, validate_site_guidelines,
};
pub use self::langtabs::{
    DOCS_CONTENT_DIR, IncompleteLangTabs, LANG_ONLY_COMPONENT, LANG_TABS_COMPONENT,
    LANGTABS_ALLOWLIST_PATH, LangPageIssue, LangTabsCompleteness, LangTabsCoverage,
    UnwrappedRustCodeBlock, check_blocks_langtabs_complete, code_block_sdk_language,
    content_page_allows_partial_langtabs, find_incomplete_langtabs,
    find_unwrapped_rust_code_blocks, frontmatter_is_rust_only, is_doc_page_path,
    parse_lang_only_languages, parse_langtabs_allowlist, validate_langtabs_allowlist_format,
    validate_page_lang_blocks, validate_page_lang_blocks_with_coverage,
};
pub use self::meta::{DocsDiagnostic, validate_meta_manifests};
pub use self::schema::{ChildPropRef, ComponentRegistry, ComponentSchema, MdxPropType, PropSchema};

/// Severity level of a validation [`Diagnostic`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    /// Hard validation failure.
    Error,
    /// Non-fatal advisory warning.
    Warning,
}

/// Classification of a compile-time MDX validation [`Diagnostic`].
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

/// Validate a full [`CompiledSite`] against `registry` and cross-page links/anchors.
pub fn validate_site(site: &CompiledSite, registry: &ComponentRegistry) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut routes: HashMap<String, HashSet<String>> = HashMap::new();
    let mut route_owner: HashMap<String, String> = HashMap::new();

    for page in &site.pages {
        if let Some(first_file) = route_owner.get(&page.route) {
            diagnostics.push(Diagnostic {
                severity: DiagnosticSeverity::Error,
                kind: DiagnosticKind::DuplicateRoute,
                file: page.source_path.clone(),
                line: 1,
                column: 1,
                message: format!(
                    "Duplicate route '{}' (already defined by '{}')",
                    page.route, first_file
                ),
            });
        } else {
            route_owner.insert(page.route.clone(), page.source_path.clone());
        }

        if page.title.trim().is_empty() {
            diagnostics.push(Diagnostic {
                severity: DiagnosticSeverity::Error,
                kind: DiagnosticKind::EmptyTitle,
                file: page.source_path.clone(),
                line: 1,
                column: 1,
                message: format!(
                    "Page '{}' has an empty title; set `title` in frontmatter or add a `# Heading`",
                    page.source_path
                ),
            });
        }

        let anchors: HashSet<String> = page.toc.iter().map(|h| h.id.clone()).collect();
        routes.entry(page.route.clone()).or_default().extend(anchors);
    }

    for page in &site.pages {
        validate_blocks(
            &page.blocks,
            page,
            &routes,
            registry,
            &mut diagnostics,
        );
    }

    diagnostics.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.column.cmp(&b.column))
    });
    diagnostics
}

fn validate_blocks(
    blocks: &[Block],
    page: &CompiledPage,
    routes: &HashMap<String, HashSet<String>>,
    registry: &ComponentRegistry,
    out: &mut Vec<Diagnostic>,
) {
    for block in blocks {
        match block {
            Block::Heading { content, .. } | Block::Paragraph { content, .. } => {
                validate_inlines(content, page, routes, registry, out);
            }
            Block::List { items, .. } => {
                for item in items {
                    validate_blocks(&item.blocks, page, routes, registry, out);
                }
            }
            Block::Table { headers, rows, .. } => {
                for h in headers {
                    validate_inlines(h, page, routes, registry, out);
                }
                for row in rows {
                    for cell in row {
                        validate_inlines(cell, page, routes, registry, out);
                    }
                }
            }
            Block::Blockquote { blocks, .. } => {
                validate_blocks(blocks, page, routes, registry, out);
            }
            Block::Directive(dir) => match dir {
                DirectiveBlock::Callout { blocks, .. }
                | DirectiveBlock::Demo { blocks, .. }
                | DirectiveBlock::Custom { blocks, .. } => {
                    validate_blocks(blocks, page, routes, registry, out);
                }
                DirectiveBlock::Tabs { items, .. } => {
                    for item in items {
                        validate_blocks(&item.blocks, page, routes, registry, out);
                    }
                }
                DirectiveBlock::Steps { items, .. } => {
                    for item in items {
                        validate_blocks(&item.blocks, page, routes, registry, out);
                    }
                }
                DirectiveBlock::Cards { items, .. } => {
                    for item in items {
                        if let Some(href) = &item.href {
                            validate_link(href, SourcePos::new(item.line, 1), page, routes, out);
                        }
                        validate_blocks(&item.blocks, page, routes, registry, out);
                    }
                }
            },
            Block::Component(comp) => {
                validate_component(comp, page, routes, registry, out);
            }
            Block::CodeBlock(_) | Block::Math { .. } | Block::ThematicBreak { .. } => {}
        }
    }
}

fn validate_inlines(
    inlines: &[Inline],
    page: &CompiledPage,
    routes: &HashMap<String, HashSet<String>>,
    registry: &ComponentRegistry,
    out: &mut Vec<Diagnostic>,
) {
    for inline in inlines {
        match inline {
            Inline::Strong(c) | Inline::Emphasis(c) | Inline::Strikethrough(c) => {
                validate_inlines(c, page, routes, registry, out);
            }
            Inline::Link { text, url, pos, .. } => {
                validate_link(url, *pos, page, routes, out);
                validate_inlines(text, page, routes, registry, out);
            }
            Inline::InlineComponent(comp) => {
                validate_component(comp, page, routes, registry, out);
            }
            Inline::Image { url, pos, .. } | Inline::Autolink { url, pos } => {
                if !crate::inline::is_safe_url(url) {
                    out.push(unsafe_url_diag(url, *pos, page));
                }
            }
            Inline::Text(_) | Inline::Code(_) | Inline::Math(_) | Inline::HardBreak => {}
        }
    }
}

fn validate_component(
    comp: &ComponentNode,
    page: &CompiledPage,
    routes: &HashMap<String, HashSet<String>>,
    registry: &ComponentRegistry,
    out: &mut Vec<Diagnostic>,
) {
    let Some(schema) = registry.get(&comp.name) else {
        out.push(Diagnostic {
            severity: DiagnosticSeverity::Error,
            kind: DiagnosticKind::UnknownComponent,
            file: page.source_path.clone(),
            line: comp.pos.line,
            column: comp.pos.column,
            message: format!(
                "Unknown MDX component `<{}>`; register it in ComponentRegistry",
                comp.name
            ),
        });
        validate_blocks(&comp.children, page, routes, registry, out);
        return;
    };

    if !schema.allow_children && !comp.children.is_empty() {
        out.push(Diagnostic {
            severity: DiagnosticSeverity::Error,
            kind: DiagnosticKind::ChildrenNotAllowed,
            file: page.source_path.clone(),
            line: comp.pos.line,
            column: comp.pos.column,
            message: format!(
                "Component `<{}>` does not accept children; use self-closing syntax",
                comp.name
            ),
        });
    }

    for req in schema.props.iter().filter(|p| p.required) {
        if comp.prop(&req.name).is_none() {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Error,
                kind: DiagnosticKind::MissingRequiredProp,
                file: page.source_path.clone(),
                line: comp.pos.line,
                column: comp.pos.column,
                message: format!(
                    "Component `<{}>` is missing required prop `{}` (expected {})",
                    comp.name,
                    req.name,
                    req.ty.as_str()
                ),
            });
        }
    }

    for prop in &comp.props {
        if let Some(prop_schema) = schema.props.iter().find(|p| p.name == prop.name) {
            if !prop_schema.ty.matches(&prop.value) {
                out.push(Diagnostic {
                    severity: DiagnosticSeverity::Error,
                    kind: DiagnosticKind::PropTypeMismatch,
                    file: page.source_path.clone(),
                    line: prop.pos.line,
                    column: prop.pos.column,
                    message: format!(
                        "Prop `{}` on `<{}>` expects {}, got {}",
                        prop.name,
                        comp.name,
                        prop_schema.ty.as_str(),
                        prop.value.type_name()
                    ),
                });
            }
            if prop.name == "href"
                && let PropValue::String(href) = &prop.value
            {
                validate_link(href, prop.pos, page, routes, out);
            }
        } else if !schema.allow_unknown_props {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Error,
                kind: DiagnosticKind::UnknownProp,
                file: page.source_path.clone(),
                line: prop.pos.line,
                column: prop.pos.column,
                message: format!(
                    "Unknown prop `{}` on component `<{}>`",
                    prop.name, comp.name
                ),
            });
        }
    }

    for r in &schema.child_refs {
        let Some(PropValue::String(want)) = comp.prop(&r.prop) else {
            continue;
        };
        let available: Vec<&str> = comp
            .children
            .iter()
            .filter_map(|b| match b {
                Block::Component(c) if c.name == r.child => match c.prop(&r.child_prop) {
                    Some(PropValue::String(v)) => Some(v.as_str()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        if !available.contains(&want.as_str()) {
            let pos = comp
                .props
                .iter()
                .find(|p| p.name == r.prop)
                .map_or(comp.pos, |p| p.pos);
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Error,
                kind: DiagnosticKind::UnresolvedChildRef,
                file: page.source_path.clone(),
                line: pos.line,
                column: pos.column,
                message: format!(
                    "`<{} {}=\"{want}\">` matches no `<{} {}>`; expected one of {available:?}",
                    comp.name, r.prop, r.child, r.child_prop
                ),
            });
        }
    }

    validate_blocks(&comp.children, page, routes, registry, out);
}

fn validate_link(
    url: &str,
    pos: SourcePos,
    page: &CompiledPage,
    routes: &HashMap<String, HashSet<String>>,
    out: &mut Vec<Diagnostic>,
) {
    let trimmed = url.trim();
    if !crate::inline::is_safe_url(trimmed) {
        out.push(unsafe_url_diag(trimmed, pos, page));
        return;
    }
    if trimmed.is_empty()
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("tel:")
        || trimmed.starts_with("data:")
    {
        return;
    }

    // Same-page anchor `#heading-id`.
    if let Some(anchor) = trimmed.strip_prefix('#') {
        if !anchor.is_empty() && !page.toc.iter().any(|h| h.id == anchor) {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Error,
                kind: DiagnosticKind::BrokenAnchor,
                file: page.source_path.clone(),
                line: pos.line,
                column: pos.column,
                message: format!(
                    "Broken heading anchor `#{anchor}` in '{}'",
                    page.source_path
                ),
            });
        }
        return;
    }

    // Internal site route `/foo/bar` or `/foo/bar#anchor`.
    if trimmed.starts_with('/') {
        let (path_part, anchor_part) = match trimmed.split_once('#') {
            Some((p, a)) => (p, Some(a)),
            None => (trimmed, None),
        };
        let target_route = normalize_route(path_part);
        // Generated API reference pages (`/api`, `/api/<crate>`, `/api/<crate>/<kind>.<Item>`)
        // are produced from rustdoc rather than `.mdx` source files.
        if target_route == "/api" || is_valid_api_route(&target_route) {
            return;
        }
        let Some(target_anchors) = routes.get(&target_route) else {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Error,
                kind: DiagnosticKind::BrokenInternalLink,
                file: page.source_path.clone(),
                line: pos.line,
                column: pos.column,
                message: format!(
                    "Broken internal link `{trimmed}` (route `{target_route}` does not exist)"
                ),
            });
            return;
        };
        if let Some(anchor) = anchor_part
            && !anchor.is_empty()
            && !target_anchors.contains(anchor)
        {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Error,
                kind: DiagnosticKind::BrokenAnchor,
                file: page.source_path.clone(),
                line: pos.line,
                column: pos.column,
                message: format!(
                    "Broken anchor `#{anchor}` on internal route `{target_route}`"
                ),
            });
        }
    }
}

fn is_valid_api_route(route: &str) -> bool {
    let Some(rest) = route.strip_prefix("/api/") else {
        return false;
    };
    !rest.is_empty()
        && rest.split('/').all(|seg| {
            !seg.is_empty()
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
}

fn unsafe_url_diag(url: &str, pos: SourcePos, page: &CompiledPage) -> Diagnostic {
    Diagnostic {
        severity: DiagnosticSeverity::Error,
        kind: DiagnosticKind::UnsafeUrlScheme,
        file: page.source_path.clone(),
        line: pos.line,
        column: pos.column,
        message: format!("Unsafe URL scheme rejected: `{url}`"),
    }
}
