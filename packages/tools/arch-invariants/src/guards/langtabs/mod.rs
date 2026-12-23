//! `[INV:langtabs-complete]`: every non-`Rust-only` colocated crate under
//! `nativeview_mdx::COLOCATED_DOCS_ROOTS` (`packages/modules/*`, `packages/framework/*`) that
//! ships `docs/` must include a 6-language `<LangTabs>` block (`rust`, `swift`, `kotlin`, `dart`,
//! `cpp`, `typescript`) on `docs/index.mdx` and `docs/getting-started.mdx` (required for every
//! workspace spec crate declaring `[package.metadata.nativeview] spec`, and checked whenever
//! present for non-spec crates), ratcheted via `docs/langtabs-allowlist.txt`. Every `.mdx` page
//! across both `<crate>/docs/` (including `Rust-only` crates) and `docs/content/**/*.mdx` must
//! have zero unwrapped `rust`, `rs`, or non-`nativeview.toml` `toml` fenced code blocks outside
//! `<LangTabs>` / `<LangOnly lang="rust">`, zero `<LangTabs>` nested inside `<LangOnly>`, and
//! complete 6-language `<LangTabs>` (exempting partial `<LangTabs>` only under
//! `docs/content/hosts/`).

use std::collections::{BTreeMap, BTreeSet};

use nativeview_mdx::{
    COLOCATED_DOCS_ROOTS, CompiledPage, DOCS_CONTENT_DIR, LANGTABS_ALLOWLIST_PATH,
    LangTabsCompleteness, check_blocks_langtabs_complete, compile_document,
    content_page_allows_partial_langtabs, find_incomplete_langtabs,
    find_unwrapped_rust_code_blocks, frontmatter_is_rust_only, parse_langtabs_allowlist,
    validate_langtabs_allowlist_format,
};

use crate::{RepoIndex, Violation};

/// Minimum number of workspace spec crates so this guard can never silently go vacuous.
const MIN_EXPECTED_SPEC_MODULES: usize = 15;

/// Shrinking allowlist for `[INV:spec-docs-language-neutral]` listing pre-existing spec modules
/// whose `///` comments still mention Rust-only idioms (`Ok(`, `Err(`, `None`, `Some(`, `&str`,
/// `Vec<`, `Result<`). Remove a slug as soon as its spec docs are made language-neutral (stale
/// entries fail the guard). New modules must be language-neutral on day one.
const SPEC_DOCS_LANGUAGE_NEUTRAL_ALLOWLIST: &[&str] = &[];

const RUST_ONLY_DOC_TOKENS: &[&str] = &["Ok(", "Err(", "Some(", "&str", "Vec<", "Result<"];

/// One workspace spec crate resolved from Cargo metadata (`idx.graph`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct SpecDocTarget {
    slug: String,
    crate_rel: String,
    spec_rel: String,
}

/// Enforces `[INV:spec-docs-language-neutral]`: `///` doc comments in workspace spec files
/// (which flow into Swift, Kotlin, Dart, C++, and TypeScript API docs) must stay language-neutral
/// and never leak Rust-only idioms (`Ok(`, `Err(`, `None`, `Some(`, `&str`, `Vec<`, `Result<`).
pub fn check_spec_docs_language_neutral(idx: &RepoIndex) -> Vec<Violation> {
    let spec_modules = enumerate_spec_crates_from_graph(idx);
    check_spec_docs_language_neutral_for(idx, &spec_modules)
}

fn check_spec_docs_language_neutral_for(
    idx: &RepoIndex,
    spec_modules: &[SpecDocTarget],
) -> Vec<Violation> {
    let mut violations = Vec::new();
    assert!(
        spec_modules.len() >= MIN_EXPECTED_SPEC_MODULES,
        "expected >= {MIN_EXPECTED_SPEC_MODULES} spec crates from Cargo metadata, found {} ([INV:spec-docs-language-neutral])",
        spec_modules.len()
    );

    let spec_set: BTreeSet<&str> = spec_modules.iter().map(|s| s.slug.as_str()).collect();
    for &slug in SPEC_DOCS_LANGUAGE_NEUTRAL_ALLOWLIST {
        if !spec_set.contains(slug) {
            violations.push(Violation::new(
                "packages/tools/arch-invariants/src/guards/langtabs/mod.rs",
                1,
                slug,
                format!(
                    "Stale SPEC_DOCS_LANGUAGE_NEUTRAL_ALLOWLIST entry `{slug}`: no spec crate `{slug}` exists in Cargo metadata ([INV:spec-docs-language-neutral])"
                ),
            ));
        }
    }

    for target in spec_modules {
        let slug = &target.slug;
        let rel = &target.spec_rel;
        let Some(src) = idx.read_text(rel) else {
            continue;
        };
        let allowlisted = SPEC_DOCS_LANGUAGE_NEUTRAL_ALLOWLIST.contains(&slug.as_str());
        let mut hits: Vec<(usize, String, String)> = Vec::new();
        for (line_idx, line) in src.lines().enumerate() {
            let trimmed = line.trim_start();
            let Some(doc) = trimmed
                .strip_prefix("///")
                .filter(|rest| !rest.starts_with('/'))
            else {
                continue;
            };
            if let Some(tok) = find_rust_only_doc_token(doc) {
                hits.push((line_idx + 1, tok.to_owned(), trimmed.to_owned()));
            }
        }
        if hits.is_empty() {
            if allowlisted {
                violations.push(Violation::new(
                    "packages/tools/arch-invariants/src/guards/langtabs/mod.rs",
                    1,
                    slug.as_str(),
                    format!(
                        "Stale SPEC_DOCS_LANGUAGE_NEUTRAL_ALLOWLIST entry `{slug}`: `{rel}` is now language-neutral; remove `{slug}` to shrink the ratchet ([INV:spec-docs-language-neutral])"
                    ),
                ));
            }
        } else if !allowlisted {
            for (line_no, tok, snippet) in hits {
                violations.push(Violation::new(
                    rel,
                    line_no,
                    snippet,
                    format!(
                        "Spec doc comment in `{rel}` uses Rust-only idiom `{tok}`; rewrite in language-neutral prose because spec docs appear in Swift/Kotlin/Dart/C++/TS API docs ([INV:spec-docs-language-neutral])"
                    ),
                ));
            }
        }
    }

    violations
}

fn find_rust_only_doc_token(doc: &str) -> Option<&'static str> {
    for &tok in RUST_ONLY_DOC_TOKENS {
        if let Some(pos) = doc.find(tok) {
            let prev = doc[..pos].chars().next_back();
            let boundary_ok = tok.starts_with('&')
                || prev.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
            if boundary_ok {
                return Some(tok);
            }
        }
    }
    // Flag standalone `None` (not an explicit enum variant like `PredefinedMenuRole::None`).
    let mut search = doc;
    let mut offset = 0usize;
    while let Some(rel_pos) = search.find("None") {
        let abs = offset + rel_pos;
        let before = &doc[..abs];
        let after = &doc[abs + 4..];
        let prev_char = before.chars().next_back();
        let next_char = after.chars().next();
        let is_enum_variant = before.ends_with("::");
        let boundary_ok = !is_enum_variant
            && prev_char.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
            && next_char.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        if boundary_ok {
            return Some("None");
        }
        offset = abs + 4;
        search = &doc[offset..];
    }
    None
}

/// Enforces `[INV:langtabs-complete]` across all workspace spec crates, all colocated
/// module/framework crates under [`nativeview_mdx::COLOCATED_DOCS_ROOTS`] that ship `docs/`,
/// and all site documentation pages under [`nativeview_mdx::DOCS_CONTENT_DIR`].
pub fn check_langtabs_complete(idx: &RepoIndex) -> Vec<Violation> {
    let spec_modules = enumerate_spec_crates_from_graph(idx);
    check_langtabs_complete_for(idx, &spec_modules)
}

fn check_langtabs_complete_for(idx: &RepoIndex, spec_modules: &[SpecDocTarget]) -> Vec<Violation> {
    let mut violations = Vec::new();
    assert!(
        spec_modules.len() >= MIN_EXPECTED_SPEC_MODULES,
        "expected >= {MIN_EXPECTED_SPEC_MODULES} spec crates from Cargo metadata, found {} ([INV:langtabs-complete])",
        spec_modules.len()
    );

    let allowlist = match idx.read_text(LANGTABS_ALLOWLIST_PATH) {
        Some(raw) => {
            for (line, msg) in validate_langtabs_allowlist_format(&raw) {
                let snippet = raw.lines().nth(line.saturating_sub(1)).unwrap_or("").trim();
                violations.push(Violation::new(LANGTABS_ALLOWLIST_PATH, line, snippet, msg));
            }
            parse_langtabs_allowlist(&raw)
        }
        None => {
            violations.push(Violation::new(
                LANGTABS_ALLOWLIST_PATH,
                1,
                LANGTABS_ALLOWLIST_PATH,
                "Missing shrinking allowlist file `docs/langtabs-allowlist.txt` ([INV:langtabs-complete])",
            ));
            BTreeSet::new()
        }
    };

    let spec_set: BTreeSet<&str> = spec_modules.iter().map(|s| s.slug.as_str()).collect();
    for slug in &allowlist {
        if !spec_set.contains(slug.as_str()) {
            violations.push(Violation::new(
                LANGTABS_ALLOWLIST_PATH,
                1,
                slug.as_str(),
                format!(
                    "Stale allowlist entry `{slug}` in `{LANGTABS_ALLOWLIST_PATH}`: no spec crate `{slug}` exists in Cargo metadata; remove it ([INV:langtabs-complete])"
                ),
            ));
        }
    }

    let spec_by_rel: BTreeMap<&str, &SpecDocTarget> = spec_modules
        .iter()
        .map(|s| (s.crate_rel.as_str(), s))
        .collect();

    // Union of every colocated crate with `docs/*.mdx` and every workspace spec crate.
    let mut targets: BTreeMap<String, String> = BTreeMap::new();
    for &root in COLOCATED_DOCS_ROOTS {
        for slug in idx.dirs_in(root) {
            if slug.starts_with('.') {
                continue;
            }
            let crate_rel = format!("{root}/{slug}");
            let docs_dir = format!("{crate_rel}/docs");
            if idx
                .files_under(&docs_dir)
                .iter()
                .any(|rel| rel.ends_with(".mdx"))
            {
                targets.insert(crate_rel, slug);
            }
        }
    }
    for target in spec_modules {
        targets
            .entry(target.crate_rel.clone())
            .or_insert_with(|| target.slug.clone());
    }

    for (crate_rel, slug) in &targets {
        let spec_target = spec_by_rel.get(crate_rel.as_str()).copied();
        let allowlisted = spec_target.is_some() && allowlist.contains(slug);
        let docs_dir = format!("{crate_rel}/docs");
        let mdx_files: Vec<String> = idx
            .files_under(&docs_dir)
            .into_iter()
            .filter(|rel| rel.ends_with(".mdx"))
            .collect();

        let index_path = format!("{crate_rel}/docs/index.mdx");
        let gs_path = format!("{crate_rel}/docs/getting-started.mdx");

        let index_page = compile_if_present(idx, &format!("/modules/{slug}"), &index_path);
        let gs_page = compile_if_present(
            idx,
            &format!("/modules/{slug}/getting-started"),
            &gs_path,
        );

        let is_rust_only = spec_target.is_none()
            && index_page
                .as_ref()
                .is_some_and(|p| frontmatter_is_rust_only(&p.frontmatter));

        // Rule A: Every non-Rust-only colocated crate with `docs/` (and every spec crate, even
        // when `docs/` is missing or empty) must ship complete 6-language `<LangTabs>` on
        // `docs/index.mdx` and on `docs/getting-started.mdx` (required for spec crates, and
        // checked whenever present for non-spec crates).
        if !is_rust_only {
            let index_complete = match &index_page {
                Some(page) => {
                    check_page_langtabs(slug, &index_path, page, allowlisted, &mut violations)
                }
                None => {
                    if !allowlisted {
                        violations.push(Violation::new(
                            &index_path,
                            1,
                            "<LangTabs>",
                            format!(
                                "Crate `{slug}` is missing `{index_path}` with a 6-language `<LangTabs>` block ([INV:langtabs-complete])"
                            ),
                        ));
                    }
                    false
                }
            };

            let mut gs_complete = false;
            match &gs_page {
                Some(page) => {
                    gs_complete =
                        check_page_langtabs(slug, &gs_path, page, allowlisted, &mut violations);
                }
                None => {
                    if let Some(spec) = spec_target
                        && !allowlisted
                    {
                        violations.push(Violation::new(
                            &gs_path,
                            1,
                            &spec.spec_rel,
                            format!(
                                "Spec crate `{slug}` is missing `{gs_path}` with a 6-language `<LangTabs>` block ([INV:langtabs-complete])"
                            ),
                        ));
                    }
                }
            }

            if allowlisted && index_complete && gs_complete {
                violations.push(Violation::new(
                    LANGTABS_ALLOWLIST_PATH,
                    1,
                    slug.as_str(),
                    format!(
                        "Stale allowlist entry `{slug}` in `{LANGTABS_ALLOWLIST_PATH}`: `{crate_rel}/docs/` now has complete 6-language `<LangTabs>`; remove `{slug}` to shrink the ratchet ([INV:langtabs-complete])"
                    ),
                ));
            }
        }

        // Rule B: Every `.mdx` page under `<crate>/docs/` (both multi-language and Rust-only)
        // must have zero unwrapped `rust`, `rs`, or `toml` code blocks outside `<LangTabs>` /
        // `<LangOnly lang="rust">`, and every `<LangTabs>` on every page (including sub-pages)
        // must cover all 6 SDK languages and never be nested inside `<LangOnly>`.
        for mdx_rel in &mdx_files {
            let owned_page;
            let page = if mdx_rel == &index_path {
                match &index_page {
                    Some(p) => p,
                    None => continue,
                }
            } else if mdx_rel == &gs_path {
                match &gs_page {
                    Some(p) => p,
                    None => continue,
                }
            } else {
                let Some(p) = compile_if_present(idx, &format!("/modules/{slug}/page"), mdx_rel)
                else {
                    continue;
                };
                owned_page = p;
                &owned_page
            };

            let allowlist_exempt_tabs =
                allowlisted && (mdx_rel == &index_path || mdx_rel == &gs_path);
            check_page_blocks(
                mdx_rel,
                &format!("Crate `{slug}` `{mdx_rel}`"),
                page,
                !allowlist_exempt_tabs,
                false,
                &mut violations,
            );
        }
    }

    // Rule C: Every `.mdx` page under `docs/content/` must have zero unwrapped `rust`, `rs`, or
    // non-`nativeview.toml` `toml` code blocks, zero `<LangTabs>` nested inside `<LangOnly>`, and
    // complete 6-language `<LangTabs>` everywhere outside `docs/content/hosts/`.
    let content_mdx: Vec<String> = idx
        .files_under(DOCS_CONTENT_DIR)
        .into_iter()
        .filter(|rel| rel.ends_with(".mdx"))
        .collect();
    assert!(
        !content_mdx.is_empty(),
        "expected at least one .mdx file under `{DOCS_CONTENT_DIR}` ([INV:langtabs-complete])"
    );
    for mdx_rel in &content_mdx {
        let Some(page) = compile_if_present(idx, "/content", mdx_rel) else {
            continue;
        };
        check_page_blocks(
            mdx_rel,
            &format!("Docs page `{mdx_rel}`"),
            &page,
            true,
            content_page_allows_partial_langtabs(mdx_rel),
            &mut violations,
        );
    }

    violations
}

fn check_page_blocks(
    mdx_rel: &str,
    scope_label: &str,
    page: &CompiledPage,
    check_langtabs: bool,
    allow_partial_langtabs: bool,
    violations: &mut Vec<Violation>,
) {
    for hit in find_unwrapped_rust_code_blocks(&page.blocks) {
        violations.push(Violation::new(
            mdx_rel,
            hit.line,
            format!("```{}", hit.lang),
            format!(
                "Unwrapped `{}` code block in `{mdx_rel}` (line {}): upgrade to a 6-language `<LangTabs>` block or wrap Rust-only snippets in `<LangOnly lang=\"rust\">` ([INV:langtabs-complete])",
                hit.lang, hit.line
            ),
        ));
    }

    if !check_langtabs {
        return;
    }

    for hit in find_incomplete_langtabs(&page.blocks) {
        if hit.inside_lang_only {
            violations.push(Violation::new(
                mdx_rel,
                hit.line,
                "<LangTabs>",
                format!(
                    "{scope_label} (line {}) nests `<LangTabs>` inside `<LangOnly>`, hiding it from non-matching languages ([INV:langtabs-complete])",
                    hit.line
                ),
            ));
        }
        if !allow_partial_langtabs && !hit.missing.is_empty() {
            let names: Vec<&str> = hit.missing.iter().map(|l| l.as_str()).collect();
            violations.push(Violation::new(
                mdx_rel,
                hit.line,
                names.join(", "),
                format!(
                    "{scope_label} (line {}) `<LangTabs>` is missing SDK language(s): {} ([INV:langtabs-complete])",
                    hit.line,
                    names.join(", ")
                ),
            ));
        }
    }
}

fn compile_if_present(idx: &RepoIndex, route: &str, rel_path: &str) -> Option<CompiledPage> {
    let content = idx.read_text(rel_path)?;
    Some(compile_document(route, rel_path, &content))
}

fn check_page_langtabs(
    slug: &str,
    doc_path: &str,
    page: &CompiledPage,
    allowlisted: bool,
    violations: &mut Vec<Violation>,
) -> bool {
    match check_blocks_langtabs_complete(&page.blocks) {
        LangTabsCompleteness::Complete => find_incomplete_langtabs(&page.blocks).is_empty(),
        LangTabsCompleteness::NoLangTabs => {
            if !allowlisted {
                violations.push(Violation::new(
                    doc_path,
                    1,
                    "<LangTabs>",
                    format!(
                        "Crate `{slug}` `{doc_path}` has no `<LangTabs>` block covering all 6 SDK languages (rust, swift, kotlin, dart, cpp, typescript) ([INV:langtabs-complete])"
                    ),
                ));
            }
            false
        }
        // Incomplete `<LangTabs>` blocks (with exact line numbers) are reported in Rule B.
        LangTabsCompleteness::MissingLanguages(_) => false,
    }
}

fn enumerate_spec_crates_from_graph(idx: &RepoIndex) -> Vec<SpecDocTarget> {
    let mut out = Vec::new();
    for pkg in idx.graph.workspace().iter() {
        let Some(crate_rel) = crate::dag::workspace_rel_dir(&pkg) else {
            continue;
        };
        let Some(spec_file) = pkg
            .metadata_table()
            .get("nativeview")
            .and_then(|nv| nv.get("spec"))
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        let slug = crate_rel
            .rsplit('/')
            .next()
            .unwrap_or(pkg.name())
            .to_owned();
        out.push(SpecDocTarget {
            slug,
            spec_rel: format!("{crate_rel}/{spec_file}"),
            crate_rel,
        });
    }
    out.sort_by(|a, b| a.slug.cmp(&b.slug));
    out
}

#[cfg(test)]
mod tests;
