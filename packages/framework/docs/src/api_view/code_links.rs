//! Editor-style code intelligence for docs: identifiers in code blocks and signatures across
//! all SDK languages (`Rust`, `Swift`, `Kotlin`, `Dart`, `C++`, `TypeScript`) resolved against
//! the API index (`ApiIndex::resolve_code_refs`) with the page's [`ApiScope`], rendered as links
//! with quick-doc cards ([`api_symbol_link`]), official standard-library links, and crate links.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use nativeview_mdx::{ApiIndex, ApiLanguage, ApiScope, CodeRef, CodeRefTarget, CompiledSite};
use nativeview_tables::tables::AriaRole;
use nativeview_ui::{link_href_modifier, use_theme};
use nativeview_view::{AnyView, AriaProps, Node};

use crate::api_view::popover::{
    ApiSymbol, SymbolStyle, api_symbol_link, inline_code_chip_label, symbol_style,
};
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

/// The last page's scope: `(content route, language, site, API index, scope)`.
type PageScope = (String, ApiLanguage, Weak<CompiledSite>, Weak<ApiIndex>, Rc<ApiScope>);

thread_local! {
    /// Scope of the last page asked for: `(content route, language, site, API index, scope)`.
    /// Weak handles keep both allocations alive so a later site or index can never reuse their
    /// addresses.
    static PAGE_SCOPE: RefCell<Option<PageScope>> = const { RefCell::new(None) };
}

/// Scope of the active page in `language`: its crate plus the API types it references (cached per
/// page, language, site, and index), so unqualified members resolve to the types the page works
/// with.
pub(crate) fn page_scope(s: &DocsAppState, language: ApiLanguage) -> Rc<ApiScope> {
    let route = s
        .config
        .content_route_for(s.active_route.as_str())
        .unwrap_or_default();
    PAGE_SCOPE.with(|cell| {
        if let Some((r, lang, site, index, scope)) = cell.borrow().as_ref()
            && *r == route
            && *lang == language
            && std::ptr::eq(site.as_ptr(), Arc::as_ptr(&s.site))
            && std::ptr::eq(index.as_ptr(), Arc::as_ptr(&s.api_index))
        {
            return Rc::clone(scope);
        }
        let scope = Rc::new(match s.current_page() {
            Some(page) if !is_api_content_route(&route) => {
                s.api_index.scope_for_page_in(&route, &page.blocks, language)
            }
            _ => s.api_index.scope_for_route_in(&route, language),
        });
        *cell.borrow_mut() = Some((
            route,
            language,
            Arc::downgrade(&s.site),
            Arc::downgrade(&s.api_index),
            Rc::clone(&scope),
        ));
        scope
    })
}

/// Links of the code block `source` on the active page, from the results stored with the page or
/// else resolved in the page's scope.
pub(crate) fn resolve_code_links(
    state: DocsState,
    language: ApiLanguage,
    source: &str,
) -> Vec<CodeLink> {
    state.with_untracked(|s| {
        let stored = s.current_page().and_then(|page| page.code_refs.as_ref());
        match stored {
            Some(stored) => {
                code_links(s, language, source, stored.code_refs(&s.api_index, language, source))
            }
            None => signature_links(s, language, source),
        }
    })
}

/// Links of an API signature, which never belongs to a page's own code.
pub(crate) fn resolve_signature_links(
    state: DocsState,
    language: ApiLanguage,
    source: &str,
) -> Vec<CodeLink> {
    state.with_untracked(|s| signature_links(s, language, source))
}

fn signature_links(s: &DocsAppState, language: ApiLanguage, source: &str) -> Vec<CodeLink> {
    let refs = s.api_index.resolve_code_refs(source, &page_scope(s, language));
    code_links(s, language, source, refs)
}

/// Link targets of `refs`. References to the page itself (no member anchor) stay plain.
fn code_links(
    s: &DocsAppState,
    language: ApiLanguage,
    source: &str,
    refs: Vec<CodeRef<'_>>,
) -> Vec<CodeLink> {
    let active = s.config.content_route_for(s.active_route.as_str());
    refs.into_iter()
        .filter_map(|r| {
            let target = match r.target {
                CodeRefTarget::Api(link) => {
                    if link.anchor.is_none() && active.as_deref() == Some(link.route.as_str()) {
                        return None;
                    }
                    CodeLinkTarget::Api(ApiSymbol::from_link(s, &link))
                }
                CodeRefTarget::Crate(krate) => {
                    let route = s.localized_route_for_content(&krate.route());
                    if active.as_deref() == Some(krate.route().as_str()) {
                        return None;
                    }
                    CodeLinkTarget::Crate {
                        href: s.config.resolve_href(route.as_str()),
                        route,
                        label: format!("{} — crate", krate.lib_name),
                    }
                }
                CodeRefTarget::Std(url) => {
                    let ident = &source[r.range.clone()];
                    let label = if language == ApiLanguage::Rust {
                        format!("std::{ident} — Rust standard library")
                    } else {
                        format!("{ident} — {} standard library", language.label())
                    };
                    CodeLinkTarget::External {
                        url: url.to_owned(),
                        label,
                    }
                }
            };
            Some(CodeLink {
                range: r.range,
                target,
            })
        })
        .collect()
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
            api_symbol_link(state, symbol, label, SymbolStyle::Token { external: false }, quick_doc)
        }
        CodeLinkTarget::Crate {
            route,
            href,
            label: a11y,
        } => AnyView::new(
            plain_link(href, a11y, SymbolStyle::Token { external: false })
                .test_id("docs-code-crate-link")
                .on_press(move |_| navigate_to_target(state, Some(route.clone()), None))
                .child(label),
        ),
        CodeLinkTarget::External { url, label: a11y } => {
            AnyView::new(external_link(url, a11y, SymbolStyle::Token { external: true }, label))
        }
    }
}

/// Focusable link node with `href`, accessible `label`, and a symbol link style.
pub(crate) fn plain_link(href: String, label: String, style: SymbolStyle) -> Node {
    Node::new()
        .group()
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
    let label = inline_code_chip_label(code.clone(), size, true);
    AnyView::new(
        external_link(
            url,
            format!("{code} — source"),
            SymbolStyle::Chip {
                font_size: size,
                external: true,
            },
            label,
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

    /// Every inline-code repository path in the docs autolinks, so each must exist; the
    /// repository docs (`docs/*.md`) must also keep their relative Markdown links resolvable. The
    /// changelog names files as they were when each entry shipped, so it is not checked.
    #[test]
    fn docs_repo_path_links_resolve_to_existing_files() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let read_dir = |dir: &std::path::Path| {
            std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path())
        };
        let is_doc = |path: &std::path::Path| path.extension().is_some_and(|e| e == "mdx" || e == "md");
        let repo_docs: Vec<_> = read_dir(&root.join("docs"))
            .filter(|p| p.is_file() && is_doc(p) && !p.ends_with("CHANGELOG.md"))
            .collect();
        assert!(repo_docs.len() >= 5, "docs/*.md not found under {}", root.display());
        let mut docs = repo_docs.clone();
        let mut dirs = vec![root.join("docs/content")];
        let crates = nativeview_mdx::colocated_crates(&root).expect("colocated docs crates");
        dirs.extend(crates.iter().filter(|c| c.has_docs).map(|c| root.join(c.docs_rel())));
        while let Some(dir) = dirs.pop() {
            for path in read_dir(&dir) {
                if path.is_dir() {
                    dirs.push(path);
                } else if is_doc(&path) {
                    docs.push(path);
                }
            }
        }
        assert!(docs.len() > 50, "docs not found under {}", root.display());
        let mut missing = Vec::new();
        for doc in &docs {
            let text = std::fs::read_to_string(doc).unwrap_or_default();
            let check_markdown_links = repo_docs.contains(doc);
            let mut in_fence = false;
            for (line_no, line) in text.lines().enumerate() {
                if line.trim_start().starts_with("```") {
                    in_fence = !in_fence;
                }
                if in_fence {
                    continue;
                }
                let at = |what: &str| format!("{}:{}: {what}", doc.display(), line_no + 1);
                for (is_code, segment) in inline_spans(line) {
                    if is_code {
                        if let Some(url) = repo_file_url(REPO, segment) {
                            let rel = url.split_once("/main/").map(|(_, rel)| rel).unwrap_or_default();
                            if !root.join(rel).exists() {
                                missing.push(at(segment));
                            }
                        }
                    } else if check_markdown_links {
                        for target in markdown_link_targets(segment) {
                            let path = target.split('#').next().unwrap_or_default();
                            let external = target.contains("://") || target.starts_with("mailto:");
                            if !external && !path.is_empty() && !doc.with_file_name(path).exists() {
                                missing.push(at(target));
                            }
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

    /// Splits one Markdown line into `(is_code, text)` runs: a code span opens with a run of N
    /// backticks and closes at the next run of exactly N (CommonMark), so ``` ``a`b`` ``` is one
    /// span; an unmatched run stays prose.
    fn inline_spans(line: &str) -> Vec<(bool, &str)> {
        let run_at = |i: usize| line[i..].bytes().take_while(|&b| b == b'`').count();
        let mut spans = Vec::new();
        let (mut prose_start, mut i) = (0, 0);
        while let Some(offset) = line[i..].find('`') {
            let open = i + offset;
            let n = run_at(open);
            let mut j = open + n;
            let close = loop {
                match line[j..].find('`') {
                    Some(o) if run_at(j + o) == n => break Some(j + o),
                    Some(o) => j += o + run_at(j + o),
                    None => break None,
                }
            };
            match close {
                Some(close) => {
                    spans.push((false, &line[prose_start..open]));
                    spans.push((true, line[open + n..close].trim()));
                    prose_start = close + n;
                    i = prose_start;
                }
                None => i = open + n,
            }
        }
        spans.push((false, &line[prose_start..]));
        spans
    }

    #[test]
    fn inline_spans_match_backtick_runs() {
        assert_eq!(
            inline_spans("a `x` b ``[`y`](u)`` c ` d"),
            [(false, "a "), (true, "x"), (false, " b "), (true, "[`y`](u)"), (false, " c ` d")]
        );
    }

    /// Destinations of inline Markdown links (`[label](target)`) in prose outside code spans.
    fn markdown_link_targets(prose: &str) -> impl Iterator<Item = &str> {
        prose.split("](").skip(1).filter_map(|rest| match rest.strip_prefix('<') {
            Some(bracketed) => bracketed.split_once('>').map(|(target, _)| target),
            None => rest[..rest.find(')')?].split_whitespace().next(),
        })
    }

    #[test]
    fn markdown_link_targets_skip_titles_and_angle_brackets() {
        let targets: Vec<_> =
            markdown_link_targets("see [a](./A.md), [b](<b c.md> \"T\"), [c](x.md#h) and (not) [d]").collect();
        assert_eq!(targets, ["./A.md", "b c.md", "x.md#h"]);
    }
}
