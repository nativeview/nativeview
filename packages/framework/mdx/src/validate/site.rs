//! Compile-time site cross-link, anchor, and component schema validation.

use std::collections::{HashMap, HashSet};

pub use crate::api::is_valid_api_route;
use crate::api::ApiIndex;
use crate::ast::{
    Block, CompiledPage, CompiledSite, ComponentNode, DirectiveBlock, Inline, PropValue, SourcePos,
    normalize_route,
};

use super::schema::ComponentRegistry;
use super::{Diagnostic, DiagnosticKind, DiagnosticSeverity};

/// Validate a full [`CompiledSite`] against `registry` and cross-page links/anchors.
pub fn validate_site(site: &CompiledSite, registry: &ComponentRegistry) -> Vec<Diagnostic> {
    validate_site_with_api(site, registry, None)
}

/// Validate a full [`CompiledSite`] against `registry`, cross-page links/anchors, and an optional
/// [`ApiIndex`].
///
/// When `api_index` is `Some` and non-empty, every `/api/...` link is verified against the real
/// indexed crates, items, and member anchors. Otherwise `/api/...` links are checked syntactically
/// via [`is_valid_api_route`].
pub fn validate_site_with_api(
    site: &CompiledSite,
    registry: &ComponentRegistry,
    api_index: Option<&ApiIndex>,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut routes: HashMap<String, HashSet<String>> = HashMap::new();
    let mut route_owner: HashMap<String, String> = HashMap::new();
    let active_api = api_index.filter(|idx| !idx.is_empty());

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
            active_api,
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
    api_index: Option<&ApiIndex>,
    registry: &ComponentRegistry,
    out: &mut Vec<Diagnostic>,
) {
    for block in blocks {
        match block {
            Block::Heading { content, .. } | Block::Paragraph { content, .. } => {
                validate_inlines(content, page, routes, api_index, registry, out);
            }
            Block::List { items, .. } => {
                for item in items {
                    validate_blocks(&item.blocks, page, routes, api_index, registry, out);
                }
            }
            Block::Table { headers, rows, .. } => {
                for h in headers {
                    validate_inlines(h, page, routes, api_index, registry, out);
                }
                for row in rows {
                    for cell in row {
                        validate_inlines(cell, page, routes, api_index, registry, out);
                    }
                }
            }
            Block::Blockquote { blocks, .. } => {
                validate_blocks(blocks, page, routes, api_index, registry, out);
            }
            Block::Directive(dir) => match dir {
                DirectiveBlock::Callout { blocks, .. }
                | DirectiveBlock::Demo { blocks, .. }
                | DirectiveBlock::Custom { blocks, .. } => {
                    validate_blocks(blocks, page, routes, api_index, registry, out);
                }
                DirectiveBlock::Tabs { items, .. } => {
                    for item in items {
                        validate_blocks(&item.blocks, page, routes, api_index, registry, out);
                    }
                }
                DirectiveBlock::Steps { items, .. } => {
                    for item in items {
                        validate_blocks(&item.blocks, page, routes, api_index, registry, out);
                    }
                }
                DirectiveBlock::Cards { items, .. } => {
                    for item in items {
                        if let Some(href) = &item.href {
                            validate_link(
                                href,
                                SourcePos::new(item.line, 1),
                                page,
                                routes,
                                api_index,
                                out,
                            );
                        }
                        validate_blocks(&item.blocks, page, routes, api_index, registry, out);
                    }
                }
            },
            Block::Component(comp) => {
                validate_component(comp, page, routes, api_index, registry, out);
            }
            Block::Details {
                summary, blocks, ..
            } => {
                validate_inlines(summary, page, routes, api_index, registry, out);
                validate_blocks(blocks, page, routes, api_index, registry, out);
            }
            Block::CodeBlock(_) | Block::Math { .. } | Block::ThematicBreak { .. } => {}
        }
    }
}

fn validate_inlines(
    inlines: &[Inline],
    page: &CompiledPage,
    routes: &HashMap<String, HashSet<String>>,
    api_index: Option<&ApiIndex>,
    registry: &ComponentRegistry,
    out: &mut Vec<Diagnostic>,
) {
    for inline in inlines {
        match inline {
            Inline::Strong(c)
            | Inline::Emphasis(c)
            | Inline::Strikethrough(c)
            | Inline::Underline(c)
            | Inline::Highlight(c)
            | Inline::Kbd(c)
            | Inline::Subscript(c)
            | Inline::Superscript(c) => {
                validate_inlines(c, page, routes, api_index, registry, out);
            }
            Inline::Link { text, url, pos, .. } => {
                validate_link(url, *pos, page, routes, api_index, out);
                validate_inlines(text, page, routes, api_index, registry, out);
            }
            Inline::InlineComponent(comp) => {
                validate_component(comp, page, routes, api_index, registry, out);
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
    api_index: Option<&ApiIndex>,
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
        validate_blocks(&comp.children, page, routes, api_index, registry, out);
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
                validate_link(href, prop.pos, page, routes, api_index, out);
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

    validate_blocks(&comp.children, page, routes, api_index, registry, out);
}

fn validate_link(
    url: &str,
    pos: SourcePos,
    page: &CompiledPage,
    routes: &HashMap<String, HashSet<String>>,
    api_index: Option<&ApiIndex>,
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

    if trimmed.starts_with('/') {
        let (path_part, anchor_part) = match trimmed.split_once('#') {
            Some((p, a)) => (p, Some(a)),
            None => (trimmed, None),
        };
        let target_route = normalize_route(path_part);
        if target_route == "/api" || target_route.starts_with("/api/") {
            if let Some(idx) = api_index {
                if !idx.has_route(&target_route) {
                    out.push(Diagnostic {
                        severity: DiagnosticSeverity::Error,
                        kind: DiagnosticKind::BrokenInternalLink,
                        file: page.source_path.clone(),
                        line: pos.line,
                        column: pos.column,
                        message: format!(
                            "Broken API link `{trimmed}` (route `{target_route}` not found in API index)"
                        ),
                    });
                } else if let Some(anchor) = anchor_part
                    && !anchor.is_empty()
                    && !idx.has_route_anchor(&target_route, anchor)
                {
                    out.push(Diagnostic {
                        severity: DiagnosticSeverity::Error,
                        kind: DiagnosticKind::BrokenAnchor,
                        file: page.source_path.clone(),
                        line: pos.line,
                        column: pos.column,
                        message: format!(
                            "Broken API anchor `#{anchor}` on route `{target_route}`"
                        ),
                    });
                }
            } else if target_route != "/api" && !is_valid_api_route(&target_route) {
                out.push(Diagnostic {
                    severity: DiagnosticSeverity::Error,
                    kind: DiagnosticKind::BrokenInternalLink,
                    file: page.source_path.clone(),
                    line: pos.line,
                    column: pos.column,
                    message: format!(
                        "Malformed API link `{trimmed}` (expected `/api`, `/api/<crate>`, or `/api/<crate>/<kind>.<Item>`)"
                    ),
                });
            }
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

#[cfg(test)]
mod tests {
    use super::is_valid_api_route;

    #[test]
    fn valid_api_routes_match_crate_and_kind_item_grammar() {
        for route in [
            "/api/nativeview-ui",
            "/api/nativeview-ui/",
            "/api/nativeview-ui/struct.Sheet",
            "/api/nativeview-ui/struct.SheetDock",
            "/api/nativeview-ui/fn.use_sheet_dock",
            "/api/nativeview-ui/components/overlays/struct.Sheet",
            "/api/nativeview_core/enum.HeroTransitionMode",
        ] {
            assert!(is_valid_api_route(route), "expected valid API route: {route}");
        }
    }

    #[test]
    fn invalid_api_routes_reject_traversal_unknown_kinds_and_malformed_segments() {
        for route in [
            "/api",
            "/api/",
            "/api/..",
            "/api/.",
            "/api/nativeview-ui/..",
            "/api/nativeview-ui/./struct.Sheet",
            "/api/nativeview-ui/../struct.Sheet",
            "/api/nativeview-ui/bogus.Sheet",
            "/api/nativeview-ui/struct.Sheet.Extra",
            "/api/nativeview-ui/struct.",
            "/api/nativeview-ui/.Sheet",
            "/api/nativeview-ui/Sheet",
            "/api/nativeview-ui//struct.Sheet",
            "/api/123bad/struct.Sheet",
            "/api/nativeview-ui/struct.123Bad",
        ] {
            assert!(!is_valid_api_route(route), "expected invalid API route: {route}");
        }
    }
}
