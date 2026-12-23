//! Site-wide `[INV:langtabs-complete]` validation for `nativeview-docs-site check`, covering
//! both colocated module/framework crates and all `docs/content/` `.md`/`.mdx` pages.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use nativeview_mdx::{
    CompiledPage, CompiledSite, DocsDiagnostic, LANGTABS_ALLOWLIST_PATH, LangTabsCompleteness,
    LangTabsCoverage, check_blocks_langtabs_complete, colocated_crates,
    content_page_allows_partial_langtabs, find_incomplete_langtabs, frontmatter_is_rust_only,
    is_doc_page_path, parse_langtabs_allowlist, validate_langtabs_allowlist_format,
    validate_page_lang_blocks_with_coverage,
};

fn crate_has_spec(crate_dir: &Path) -> bool {
    if crate_dir.join("src/spec.rs").is_file() {
        return true;
    }
    let Ok(manifest) = std::fs::read_to_string(crate_dir.join("Cargo.toml")) else {
        return false;
    };
    let mut in_nv_meta = false;
    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_nv_meta = line == "[package.metadata.nativeview]";
            continue;
        }
        if in_nv_meta
            && let Some((k, _)) = line.split_once('=')
            && k.trim() == "spec"
        {
            return true;
        }
    }
    false
}

/// Enforces `[INV:langtabs-complete]` inside `nativeview-docs-site check`:
/// - Every `docs/content/**/*.mdx` page must have zero unwrapped `rust`, `rs`, or
///   non-`nativeview.toml` `toml` fenced code blocks, zero `<LangTabs>` nested inside
///   `<LangOnly>`, and complete 6-language `<LangTabs>` everywhere outside `docs/content/hosts/`.
/// - Every non-`Rust-only` colocated crate with `docs/` (and every spec crate, even when `docs/`
///   is missing or empty) must ship complete 6-language `<LangTabs>` on `modules/<slug>/index.mdx`
///   and `modules/<slug>/getting-started.mdx`, ratcheted by `docs/langtabs-allowlist.txt`.
/// - Every compiled `modules/<slug>/*.mdx` page across all colocated crates (including `Rust-only`
///   crates) must have zero unwrapped `rust`, `rs`, or non-`nativeview.toml` `toml` fenced code
///   blocks outside `<LangTabs>` / `<LangOnly lang="rust">`, and every `<LangTabs>` on every page
///   must cover all 6 SDK languages and never be nested inside `<LangOnly>`.
pub(super) fn validate_site_lang_coverage(
    content_dir: &Path,
    colocated_vpaths: &BTreeSet<String>,
    site: &CompiledSite,
    out: &mut Vec<DocsDiagnostic>,
) {
    // 1. Validate all top-level `docs/content/` `.md`/`.mdx` pages (not merged from colocated crates).
    for page in site.pages.iter().filter(|p| {
        is_doc_page_path(&p.source_path) && !colocated_vpaths.contains(&p.source_path)
    }) {
        let coverage = if content_page_allows_partial_langtabs(&page.source_path) {
            LangTabsCoverage::AtLeastTwo
        } else {
            LangTabsCoverage::AllSix
        };
        check_page_blocks(
            &format!("Docs page `{}`", page.source_path),
            page,
            coverage,
            out,
        );
    }

    // 2. Validate colocated module/framework crates under `packages/{modules,framework}/*`.
    let Some(repo_root) = content_dir.parent().and_then(Path::parent) else {
        return;
    };
    let Ok(crates) = colocated_crates(repo_root) else {
        return;
    };
    let spec_modules: BTreeMap<String, String> = crates
        .iter()
        .filter(|c| crate_has_spec(&repo_root.join(&c.rel_dir)))
        .map(|c| (c.slug.clone(), c.rel_dir.clone()))
        .collect();

    let allowlist = if spec_modules.is_empty() {
        BTreeSet::new()
    } else {
        let allowlist_path = repo_root.join(LANGTABS_ALLOWLIST_PATH);
        let list = match std::fs::read_to_string(&allowlist_path) {
            Ok(raw) => {
                for (line, message) in validate_langtabs_allowlist_format(&raw) {
                    out.push(DocsDiagnostic {
                        file: LANGTABS_ALLOWLIST_PATH.to_owned(),
                        line,
                        column: 1,
                        message,
                    });
                }
                parse_langtabs_allowlist(&raw)
            }
            Err(_) => {
                out.push(DocsDiagnostic {
                    file: LANGTABS_ALLOWLIST_PATH.to_owned(),
                    line: 1,
                    column: 1,
                    message: format!(
                        "Missing `{LANGTABS_ALLOWLIST_PATH}` allowlist ([INV:langtabs-complete])"
                    ),
                });
                BTreeSet::new()
            }
        };
        for slug in &list {
            if !spec_modules.contains_key(slug) {
                out.push(DocsDiagnostic {
                    file: LANGTABS_ALLOWLIST_PATH.to_owned(),
                    line: 1,
                    column: 1,
                    message: format!(
                        "Stale allowlist entry `{slug}`: no spec crate `{slug}` exists ([INV:langtabs-complete])"
                    ),
                });
            }
        }
        list
    };

    for krate in crates
        .into_iter()
        .filter(|c| c.has_docs || spec_modules.contains_key(&c.slug))
    {
        let slug = &krate.slug;
        let is_spec = spec_modules.contains_key(slug);
        let allowlisted = is_spec && allowlist.contains(slug);

        let index_vpath = format!("modules/{slug}/index.mdx");
        let gs_vpath = format!("modules/{slug}/getting-started.mdx");
        let index_page = site.pages.iter().find(|p| p.source_path == index_vpath);
        let gs_page = site.pages.iter().find(|p| p.source_path == gs_vpath);
        let is_rust_only =
            !is_spec && index_page.is_some_and(|p| frontmatter_is_rust_only(&p.frontmatter));

        if !is_rust_only {
            let index_complete = match index_page {
                Some(page) => {
                    check_module_page_langtabs(slug, &index_vpath, page, allowlisted, out)
                }
                None => {
                    if !allowlisted {
                        out.push(DocsDiagnostic {
                            file: format!("{}/docs/index.mdx", krate.rel_dir),
                            line: 1,
                            column: 1,
                            message: format!(
                                "Module `{slug}` is missing `docs/index.mdx` with a 6-language `<LangTabs>` ([INV:langtabs-complete])"
                            ),
                        });
                    }
                    false
                }
            };

            let mut gs_complete = false;
            match gs_page {
                Some(page) => {
                    gs_complete =
                        check_module_page_langtabs(slug, &gs_vpath, page, allowlisted, out);
                }
                None if is_spec && !allowlisted => out.push(DocsDiagnostic {
                    file: format!("{}/docs/getting-started.mdx", krate.rel_dir),
                    line: 1,
                    column: 1,
                    message: format!(
                        "Spec module `{slug}` is missing `docs/getting-started.mdx` with a 6-language `<LangTabs>` ([INV:langtabs-complete])"
                    ),
                }),
                None => {}
            }

            if allowlisted && index_complete && gs_complete {
                out.push(DocsDiagnostic {
                    file: LANGTABS_ALLOWLIST_PATH.to_owned(),
                    line: 1,
                    column: 1,
                    message: format!(
                        "Stale allowlist entry `{slug}`: `{}/docs/` now has complete 6-language `<LangTabs>`; remove `{slug}` from `{LANGTABS_ALLOWLIST_PATH}` ([INV:langtabs-complete])",
                        krate.rel_dir
                    ),
                });
            }
        }

        let prefix = format!("modules/{slug}/");
        for page in site
            .pages
            .iter()
            .filter(|p| p.source_path.starts_with(&prefix) && is_doc_page_path(&p.source_path))
        {
            let coverage = if allowlisted
                && (page.source_path == index_vpath || page.source_path == gs_vpath)
            {
                LangTabsCoverage::Allowlisted
            } else {
                LangTabsCoverage::AllSix
            };
            check_page_blocks(
                &format!("Module `{slug}` `{}`", page.source_path),
                page,
                coverage,
                out,
            );
        }
    }
}

fn check_page_blocks(
    scope_label: &str,
    page: &CompiledPage,
    coverage: LangTabsCoverage,
    out: &mut Vec<DocsDiagnostic>,
) {
    for issue in validate_page_lang_blocks_with_coverage(&page.blocks, coverage) {
        out.push(DocsDiagnostic {
            file: page.source_path.clone(),
            line: issue.line,
            column: issue.column,
            message: format!("{scope_label} (line {}): {}", issue.line, issue.message),
        });
    }
}

fn check_module_page_langtabs(
    slug: &str,
    vpath: &str,
    page: &CompiledPage,
    allowlisted: bool,
    out: &mut Vec<DocsDiagnostic>,
) -> bool {
    match check_blocks_langtabs_complete(&page.blocks) {
        LangTabsCompleteness::Complete => find_incomplete_langtabs(&page.blocks).is_empty(),
        LangTabsCompleteness::NoLangTabs => {
            if !allowlisted {
                out.push(DocsDiagnostic {
                    file: vpath.to_owned(),
                    line: 1,
                    column: 1,
                    message: format!(
                        "Module `{slug}` `{vpath}` has no `<LangTabs>` covering all 6 SDK languages ([INV:langtabs-complete])"
                    ),
                });
            }
            false
        }
        LangTabsCompleteness::MissingLanguages(_) => false,
    }
}
