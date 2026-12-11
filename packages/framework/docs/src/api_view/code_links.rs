//! Editor-style code intelligence for docs: Rust identifiers in code blocks and signatures
//! resolved against the API index (`ApiIndex::resolve_code_refs`) with the page's [`ApiScope`],
//! rendered as links with quick-doc cards ([`api_symbol_link`]), standard-library links, and
//! crate links.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use nativeview_mdx::{ApiIndex, ApiScope, CodeRefTarget, CompiledSite};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::AriaRole;
use nativeview_ui::{link_href_modifier, use_theme};
use nativeview_view::{AnyView, AriaProps, Node};

use crate::api_view::popover::{ApiSymbol, SymbolStyle, api_symbol_link, symbol_style};
use crate::render::{focusable_mod, html_hard_nav_mod};
use crate::route::DocsRoute;
use crate::state::{DocsAppState, DocsState, is_api_content_route, navigate_to_target};

/// Owned target of a resolved code identifier.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CodeLinkTarget {
    /// API item or member with a quick-doc card.
    Api(ApiSymbol),
    /// Crate overview page.
    Crate {
        route: DocsRoute,
        href: String,
        label: String,
    },
    /// External page (Rust standard library docs, repository files).
    External { url: String, label: String },
}

/// One linked identifier range of a code snippet.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CodeLink {
    pub range: Range<usize>,
    pub target: CodeLinkTarget,
}

thread_local! {
    /// Scope of the last page asked for: `(content route, site, API index, scope)`. Weak handles
    /// keep both allocations alive so a later site or index can never reuse their addresses.
    static PAGE_SCOPE: RefCell<Option<(String, Weak<CompiledSite>, Weak<ApiIndex>, Rc<ApiScope>)>> =
        const { RefCell::new(None) };
}

/// Scope of the active page: its crate plus the API types it references (cached per page, site,
/// and index), so unqualified members resolve to the types the page works with.
pub(crate) fn page_scope(s: &DocsAppState) -> Rc<ApiScope> {
    let route = s
        .config
        .content_route_for(s.active_route.as_str())
        .unwrap_or_default();
    PAGE_SCOPE.with(|cell| {
        if let Some((r, site, index, scope)) = cell.borrow().as_ref()
            && *r == route
            && std::ptr::eq(site.as_ptr(), Arc::as_ptr(&s.site))
            && std::ptr::eq(index.as_ptr(), Arc::as_ptr(&s.api_index))
        {
            return Rc::clone(scope);
        }
        let scope = Rc::new(match s.current_page() {
            Some(page) if !is_api_content_route(&route) => {
                s.api_index.scope_for_page(&route, &page.blocks)
            }
            _ => s.api_index.scope_for_route(&route),
        });
        *cell.borrow_mut() = Some((
            route,
            Arc::downgrade(&s.site),
            Arc::downgrade(&s.api_index),
            Rc::clone(&scope),
        ));
        scope
    })
}

/// Resolves the Rust `source` against the API index in the active page's scope. References to
/// the page itself (no member anchor) stay plain.
pub(crate) fn resolve_code_links(state: DocsState, source: &str) -> Vec<CodeLink> {
    state.with_untracked(|s| {
        let scope = page_scope(s);
        let active = s.config.content_route_for(s.active_route.as_str());
        s.api_index
            .resolve_code_refs(source, &scope)
            .into_iter()
            .filter_map(|r| {
                let target = match r.target {
                    CodeRefTarget::Api(link) => {
                        if link.anchor.is_none() && active.as_deref() == Some(link.route.as_str()) {
                            return None;
                        }
                        CodeLinkTarget::Api(ApiSymbol::from_link(s, &link))
                    }
                    CodeRefTarget::Crate(krate) => {
                        let route = s.config.docs_route_for_content(&krate.route());
                        if active.as_deref() == Some(krate.route().as_str()) {
                            return None;
                        }
                        CodeLinkTarget::Crate {
                            href: s.config.resolve_href(route.as_str()),
                            route,
                            label: format!("{} — crate", krate.lib_name),
                        }
                    }
                    CodeRefTarget::Std(url) => CodeLinkTarget::External {
                        url: url.to_owned(),
                        label: format!("std::{} — Rust standard library", &source[r.range.clone()]),
                    },
                };
                Some(CodeLink {
                    range: r.range,
                    target,
                })
            })
            .collect()
    })
}

/// Link view of `target` around a syntax-colored token `label`.
pub(crate) fn code_link_view(
    state: DocsState,
    target: CodeLinkTarget,
    label: AnyView,
    quick_doc: bool,
) -> AnyView {
    match target {
        CodeLinkTarget::Api(symbol) => {
            api_symbol_link(state, symbol, label, SymbolStyle::Token, quick_doc)
        }
        CodeLinkTarget::Crate {
            route,
            href,
            label: a11y,
        } => AnyView::new(
            plain_link(href, a11y, SymbolStyle::Token)
                .test_id("docs-code-crate-link")
                .on_press(move |_| navigate_to_target(state, Some(route.clone()), None))
                .child(label),
        ),
        CodeLinkTarget::External { url, label: a11y } => {
            AnyView::new(external_link(url, a11y, SymbolStyle::Token, label))
        }
    }
}

/// Focusable link node with `href`, accessible `label`, and a symbol link style.
pub(crate) fn plain_link(href: String, label: String, style: SymbolStyle) -> Node {
    Node::new()
        .aria(AriaProps::new().role(AriaRole::Link).label(label))
        .with(focusable_mod())
        .with(link_href_modifier(href))
        .style(move || symbol_style(&use_theme(), style))
}

/// Link leaving the docs site (hard navigation on the web, the OS browser natively).
pub(crate) fn external_link(
    url: String,
    label: String,
    style: SymbolStyle,
    child: AnyView,
) -> Node {
    let open = url.clone();
    plain_link(url, label, style)
        .test_id("docs-code-external-link")
        .with(html_hard_nav_mod(true))
        .on_press(move |_| {
            if !nativeview_style::PlatformKind::runtime().is_web() {
                nativeview_ui::open_external_url(&open);
            }
        })
        .child(child)
}

/// Repository directories whose paths, written as inline code, link to the repository host.
const REPO_ROOTS: &[&str] = &[
    "packages/",
    "examples/",
    "docs/",
    "hosts/",
    "scripts/",
    "apps/",
    ".github/",
    ".cargo/",
];

/// Repository host URL of `path` (`{repo}/blob/main/{path}#L{line}`; `tree` for directories),
/// or `None` unless `path` is a plain relative repository path: no `..`/`.` segment, `\`, `?`,
/// `#`, `%`, `:` (scheme), whitespace, or leading/doubled `/`, so index or docs data can never
/// point the link outside the repository.
pub(crate) fn repo_url(repo: &str, path: &str, line: u32) -> Option<String> {
    let base = repo.trim_end_matches('/');
    let path = path.trim_start_matches("./");
    let plain = !path.is_empty()
        && !path.starts_with('/')
        && !path.contains("//")
        && path
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'?' | b'#' | b'%' | b':'))
        && !path.split('/').any(|seg| seg == ".." || seg == ".");
    if !plain {
        return None;
    }
    let kind = if path.ends_with('/') { "tree" } else { "blob" };
    let path = path.trim_end_matches('/');
    Some(if line > 0 {
        format!("{base}/{kind}/main/{path}#L{line}")
    } else {
        format!("{base}/{kind}/main/{path}")
    })
}

/// URL of inline code naming a repository file or directory (`packages/…/nativeview.toml`,
/// `docs/content/`, `packages/core/host-swift`, `packages/modules/camera`): a path under a
/// repository root ending in a file extension, a trailing `/`, or a workspace directory path.
/// Generated output (`*.generated.*`, `generated/` directories) is never committed, so it stays
/// plain.
pub(crate) fn repo_file_url(repo: &str, code: &str) -> Option<String> {
    let path = code.trim();
    let path = path.strip_prefix("./").unwrap_or(path);
    let plain = path.len() <= 240
        && REPO_ROOTS.iter().any(|root| path.starts_with(root))
        && path.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-' | b'+' | b'@')
        })
        && !path.contains("//")
        && !path.contains("..")
        && !path.contains(".generated.")
        && !path.split('/').any(|segment| segment == "generated");
    if !plain {
        return None;
    }
    let leaf = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let is_file = leaf.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && (1..=8).contains(&ext.len())
            && ext.bytes().all(|b| b.is_ascii_alphanumeric())
    });
    if path.ends_with('/') || is_file {
        return repo_url(repo, path, 0);
    }
    let is_workspace_dir = (path.starts_with("packages/") && path.matches('/').count() >= 2
        || path.starts_with("examples/") && path.matches('/').count() >= 1)
        && path
            .split('/')
            .all(|seg| !seg.is_empty() && !seg.starts_with('.') && !seg.ends_with('.'));
    if is_workspace_dir {
        let dir_path = format!("{path}/");
        return repo_url(repo, &dir_path, 0);
    }
    None
}

/// Inline code chip linking to a repository file on the repository host.
pub(crate) fn repo_file_link(
    url: String,
    code: String,
    font_size: nativeview_view::Prop<u32>,
) -> AnyView {
    let size = font_size.into_copy();
    let label = nativeview_view::Text(code.clone()).style(move || {
        let theme = use_theme();
        let link = theme.text.link;
        nativeview_style::TypedStyle::new()
            .display(nativeview_tables::tables::Display::Inline)
            .font_size(size.get().saturating_sub(1).max(11) as f32)
            .font_family(theme.typography.code.family.css())
            .color(theme.text.primary)
            .on_hover_with(|p| p.color(link))
    });
    AnyView::new(
        external_link(
            url,
            format!("{code} — source"),
            SymbolStyle::Chip(size),
            AnyView::new(label),
        )
        .test_id("docs-inline-repo-link"),
    )
}

#[cfg(test)]
mod tests {
    use super::{repo_file_url, repo_url};

    const REPO: &str = "https://github.com/org/repo/";

    #[test]
    fn repo_paths_link_files_and_directories_only() {
        assert_eq!(
            repo_file_url(REPO, "packages/modules/camera/example/nativeview.toml").as_deref(),
            Some(
                "https://github.com/org/repo/blob/main/packages/modules/camera/example/nativeview.toml"
            )
        );
        assert_eq!(
            repo_file_url(REPO, "./docs/content/").as_deref(),
            Some("https://github.com/org/repo/tree/main/docs/content")
        );
        assert_eq!(
            repo_file_url(REPO, " hosts/apple/Package.swift ").as_deref(),
            Some("https://github.com/org/repo/blob/main/hosts/apple/Package.swift")
        );
        assert_eq!(
            repo_file_url(REPO, "packages/core/host-swift").as_deref(),
            Some("https://github.com/org/repo/tree/main/packages/core/host-swift")
        );
        assert_eq!(
            repo_file_url(REPO, "packages/modules/camera").as_deref(),
            Some("https://github.com/org/repo/tree/main/packages/modules/camera")
        );
        assert_eq!(
            repo_file_url(REPO, "examples/studio-workspace/cdylib").as_deref(),
            Some("https://github.com/org/repo/tree/main/examples/studio-workspace/cdylib")
        );
        for plain in [
            "nativeview.toml",
            "Cargo.toml",
            "packages/modules/*/docs/",
            "packages/core",
            "packages/../etc/passwd",
            "packages//x.rs",
            "docs/a b.md",
            "packages/x.",
            "packages/core/host-cxx/include/nv/generated/nv_abi.generated.h",
            "packages/core/host-cxx/include/nv/generated/",
            "packages/core/host-cxx/include/nv/generated",
            "packages/.gitignore",
            "https://github.com/x.rs",
        ] {
            assert_eq!(repo_file_url(REPO, plain), None, "{plain}");
        }
        assert_eq!(
            repo_url(REPO, "src/lib.rs", 12).as_deref(),
            Some("https://github.com/org/repo/blob/main/src/lib.rs#L12")
        );
        assert_eq!(
            repo_url(REPO, "./docs/", 0).as_deref(),
            Some("https://github.com/org/repo/tree/main/docs")
        );
        for unsafe_path in [
            "",
            "../secrets.rs",
            "src/../../x.rs",
            "src/./x.rs",
            "/etc/passwd",
            "src//x.rs",
            "src\\x.rs",
            "src/x.rs?raw=1",
            "src/x.rs#L1",
            "src/%2e%2e/x.rs",
            "https://evil.example/x.rs",
            "javascript:alert(1)",
            "src/a b.rs",
            "src/a\tb.rs",
            "src/é.rs",
        ] {
            assert_eq!(repo_url(REPO, unsafe_path, 3), None, "{unsafe_path:?}");
        }
    }

    /// Every inline-code repository path in the docs autolinks, so each must exist.
    #[test]
    fn docs_repo_path_links_resolve_to_existing_files() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut docs = Vec::new();
        let mut dirs = vec![root.join("docs/content")];
        for module in std::fs::read_dir(root.join("packages/modules"))
            .into_iter()
            .flatten()
            .flatten()
        {
            dirs.push(module.path().join("docs"));
        }
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "mdx" || e == "md") {
                    docs.push(path);
                }
            }
        }
        assert!(docs.len() > 50, "docs not found under {}", root.display());
        let mut missing = Vec::new();
        for doc in &docs {
            let text = std::fs::read_to_string(doc).unwrap_or_default();
            let mut in_fence = false;
            for line in text.lines() {
                if line.trim_start().starts_with("```") {
                    in_fence = !in_fence;
                }
                if in_fence {
                    continue;
                }
                for (n, code) in line.split('`').enumerate() {
                    if n % 2 == 1
                        && let Some(url) = repo_file_url(REPO, code)
                    {
                        let rel = url.splitn(2, "/main/").nth(1).unwrap_or_default();
                        if !root.join(rel).exists() {
                            missing.push(format!("{}: {code}", doc.display()));
                        }
                    }
                }
            }
        }
        assert!(
            missing.is_empty(),
            "repository paths in docs that do not exist:\n{}",
            missing.join("\n")
        );
    }
}
