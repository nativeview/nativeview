//! `nativeview-docs-site check` — validates frontmatter, internal links, `#anchors`, `_meta.toml`
//! ordering entries, duplicate routes, and `<LiveDemo>` IDs against `PlaygroundRegistry`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nativeview_docs::primitives::lang::code_block_language;
use nativeview_docs::{
    LANG_ONLY_TAG, LANG_TABS_TAG, MODULE_BENTO_REGISTRY_PREFIX, PlaygroundRegistry,
    default_component_registry, parse_lang_only_list,
};
use nativeview_mdx::{
    Block, CompileOptions, CompiledPage, CompiledSite, ComponentNode, DiagnosticSeverity, DirectiveBlock,
    DocsDiagnostic, Inline, LANGTABS_ALLOWLIST_PATH, LangTabsCompleteness, PropValue, SiteSource,
    check_blocks_langtabs_complete, colocated_crates, compile_site_with_validation,
    expand_code_includes, find_incomplete_langtabs, find_unwrapped_rust_code_blocks,
    frontmatter_is_rust_only, parse_langtabs_allowlist, validate_langtabs_allowlist_format,
    validate_meta_manifests, validate_site_guidelines,
};

/// Complete validation summary returned by [`validate_content_dir`].
pub(crate) struct CheckResult {
    pub site: CompiledSite,
    pub diagnostics: Vec<DocsDiagnostic>,
    pub warnings: Vec<DocsDiagnostic>,
    pub page_count: usize,
    pub meta_count: usize,
    pub demo_count: usize,
    pub search_bytes: usize,
}

/// Load, compile, and strictly validate a documentation content directory.
pub(crate) fn validate_content_dir(content_dir: &Path) -> Result<CheckResult, String> {
    if !content_dir.is_dir() {
        return Err(format!(
            "content directory does not exist: {}",
            content_dir.display()
        ));
    }

    let mut source = SiteSource::from_dir(content_dir)
        .map_err(|e| format!("failed to read {}: {e}", content_dir.display()))?;
    let mut disk_paths: BTreeMap<String, PathBuf> = source
        .files
        .keys()
        .map(|rel| (rel.clone(), content_dir.join(rel)))
        .collect();
    merge_colocated_module_docs(content_dir, &mut source, &mut disk_paths)?;

    let include_root = content_dir
        .parent()
        .and_then(Path::parent)
        .filter(|p| p.join("packages").is_dir() || p.join("docs").is_dir())
        .unwrap_or(content_dir);
    let mut raw_sources: BTreeMap<String, String> = BTreeMap::new();
    let mut include_diagnostics = Vec::new();
    for (virtual_path, content) in &mut source.files {
        if !(virtual_path.ends_with(".mdx") || virtual_path.ends_with(".md")) {
            continue;
        }
        raw_sources.insert(virtual_path.clone(), content.clone());
        let Some(disk_path) = disk_paths.get(virtual_path) else {
            continue;
        };
        let expanded = expand_code_includes(content, virtual_path, disk_path, include_root);
        *content = expanded.markdown;
        include_diagnostics.extend(expanded.diagnostics);
    }

    let meta_count = source
        .files
        .keys()
        .filter(|k| k.as_str() == "_meta.toml" || k.ends_with("/_meta.toml"))
        .count();

    let registry = default_component_registry();
    let (site, mdx_diags) =
        compile_site_with_validation(&source, &CompileOptions::default(), &registry);

    let mut diagnostics: Vec<DocsDiagnostic> = mdx_diags
        .into_iter()
        .filter(|d| d.severity == DiagnosticSeverity::Error)
        .map(DocsDiagnostic::from)
        .collect();
    diagnostics.extend(include_diagnostics);

    validate_meta_manifests(&source, &mut diagnostics);
    validate_module_docs_lang_coverage(content_dir, &site, &mut diagnostics);

    let playgrounds = nativeview_docs_site::playground_registry();
    let mut demo_ids_seen = BTreeSet::new();
    for page in &site.pages {
        validate_page_demos(page, &playgrounds, &mut demo_ids_seen, &mut diagnostics);
    }

    let mut warnings: Vec<DocsDiagnostic> = Vec::new();
    for diag in validate_site_guidelines(&site, &raw_sources) {
        match diag.severity {
            DiagnosticSeverity::Error => diagnostics.push(DocsDiagnostic::from(diag)),
            DiagnosticSeverity::Warning => warnings.push(DocsDiagnostic::from(diag)),
        }
    }

    diagnostics.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.column.cmp(&b.column))
    });
    warnings.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.column.cmp(&b.column))
    });

    let page_count = site.pages.len();
    let search_bytes = site
        .search_index
        .encode()
        .map_err(|e| format!("failed to encode {}: {e}", nativeview_mdx::SEARCH_INDEX_FILE_NAME))?
        .len();

    Ok(CheckResult {
        site,
        diagnostics,
        warnings,
        page_count,
        meta_count,
        demo_count: demo_ids_seen.len(),
        search_bytes,
    })
}

/// CLI entrypoint for `nativeview-docs-site check`.
pub(crate) fn run_check(content_dir: &Path) -> Result<(), String> {
    let report = validate_content_dir(content_dir)?;
    if !report.warnings.is_empty() {
        let mut by_page: BTreeMap<&str, usize> = BTreeMap::new();
        for w in &report.warnings {
            *by_page.entry(w.file.as_str()).or_insert(0) += 1;
        }
        let mut ranked: Vec<(&str, usize)> = by_page.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        eprintln!(
            "  [warn] {} guideline warning(s) across {} untyped page(s):",
            report.warnings.len(),
            ranked.len()
        );
        for (file, count) in &ranked {
            eprintln!("    {count:>4}  {file}");
        }
    }
    if !report.diagnostics.is_empty() {
        for diag in &report.diagnostics {
            eprintln!("  [error] {diag}");
        }
        return Err(format!(
            "docs check failed with {} error(s) across {} pages",
            report.diagnostics.len(),
            report.page_count
        ));
    }

    println!(
        "✓ docs check passed: {} pages, {} _meta.toml manifests, {} live demos, {} guideline warnings, {} ({:.1} KiB)",
        report.page_count,
        report.meta_count,
        report.demo_count,
        report.warnings.len(),
        nativeview_mdx::SEARCH_INDEX_FILE_NAME,
        report.search_bytes as f64 / 1024.0
    );
    Ok(())
}

fn validate_page_demos(
    page: &CompiledPage,
    playgrounds: &PlaygroundRegistry,
    seen_ids: &mut BTreeSet<String>,
    out: &mut Vec<DocsDiagnostic>,
) {
    if let Some(stage) = page.frontmatter.stage() {
        check_demo_id(stage, &page.source_path, 1, 1, playgrounds, seen_ids, out);
    }
    walk_blocks_for_demos(&page.blocks, &page.source_path, playgrounds, seen_ids, out);
}

fn walk_blocks_for_demos(
    blocks: &[Block],
    file: &str,
    playgrounds: &PlaygroundRegistry,
    seen_ids: &mut BTreeSet<String>,
    out: &mut Vec<DocsDiagnostic>,
) {
    for block in blocks {
        match block {
            Block::Directive(DirectiveBlock::Demo {
                id, line, blocks, ..
            }) => {
                check_demo_id(id, file, *line, 1, playgrounds, seen_ids, out);
                walk_blocks_for_demos(blocks, file, playgrounds, seen_ids, out);
            }
            Block::Directive(DirectiveBlock::Callout { blocks, .. })
            | Block::Directive(DirectiveBlock::Custom { blocks, .. })
            | Block::Blockquote { blocks, .. } => {
                walk_blocks_for_demos(blocks, file, playgrounds, seen_ids, out);
            }
            Block::Directive(DirectiveBlock::Tabs { items, .. }) => {
                for item in items {
                    walk_blocks_for_demos(&item.blocks, file, playgrounds, seen_ids, out);
                }
            }
            Block::Directive(DirectiveBlock::Steps { items, .. }) => {
                for item in items {
                    walk_blocks_for_demos(&item.blocks, file, playgrounds, seen_ids, out);
                }
            }
            Block::Directive(DirectiveBlock::Cards { items, .. }) => {
                for item in items {
                    walk_blocks_for_demos(&item.blocks, file, playgrounds, seen_ids, out);
                }
            }
            Block::List { items, .. } => {
                for item in items {
                    walk_blocks_for_demos(&item.blocks, file, playgrounds, seen_ids, out);
                }
            }
            Block::Component(comp) => {
                // `(component, prop, registry prefix)`: props naming a registered playground.
                const REGISTRY_PROPS: [(&str, &str, &str); 3] = [
                    ("LiveDemo", "id", ""),
                    ("Demo", "id", ""),
                    ("ModuleBento", "id", MODULE_BENTO_REGISTRY_PREFIX),
                ];
                for (name, prop, prefix) in REGISTRY_PROPS {
                    if comp.name != name {
                        continue;
                    }
                    let Some(PropValue::String(id)) = comp.prop(prop) else {
                        continue;
                    };
                    if prefix.is_empty() {
                        check_demo_id(id, file, comp.pos.line, comp.pos.column, playgrounds, seen_ids, out);
                        continue;
                    }
                    let key = format!("{prefix}{id}");
                    seen_ids.insert(key.clone());
                    if playgrounds.get(&key).is_none() {
                        out.push(DocsDiagnostic {
                            file: file.to_owned(),
                            line: comp.pos.line,
                            column: comp.pos.column,
                            message: format!(
                                "Unknown {name} {prop} '{id}' (not registered under '{key}' in PlaygroundRegistry)"
                            ),
                        });
                    }
                }
                if comp.name == LANG_TABS_TAG {
                    check_lang_tabs(comp, file, out);
                }
                if comp.name == LANG_ONLY_TAG {
                    check_lang_only(comp, file, out);
                }
                walk_blocks_for_demos(&comp.children, file, playgrounds, seen_ids, out);
            }
            Block::Heading { content, .. } | Block::Paragraph { content, .. } => {
                walk_inlines_for_demos(content, file, playgrounds, seen_ids, out);
            }
            Block::Table { headers, rows, .. } => {
                for h in headers {
                    walk_inlines_for_demos(h, file, playgrounds, seen_ids, out);
                }
                for row in rows {
                    for cell in row {
                        walk_inlines_for_demos(cell, file, playgrounds, seen_ids, out);
                    }
                }
            }
            Block::CodeBlock(_) | Block::Math { .. } | Block::ThematicBreak { .. } => {}
        }
    }
}

fn walk_inlines_for_demos(
    inlines: &[Inline],
    file: &str,
    playgrounds: &PlaygroundRegistry,
    seen_ids: &mut BTreeSet<String>,
    out: &mut Vec<DocsDiagnostic>,
) {
    for inline in inlines {
        match inline {
            Inline::InlineComponent(comp) => {
                if (comp.name == "LiveDemo" || comp.name == "Demo")
                    && let Some(PropValue::String(id)) = comp.prop("id")
                {
                    check_demo_id(
                        id,
                        file,
                        comp.pos.line,
                        comp.pos.column,
                        playgrounds,
                        seen_ids,
                        out,
                    );
                }
            }
            Inline::Strong(c) | Inline::Emphasis(c) | Inline::Strikethrough(c) => {
                walk_inlines_for_demos(c, file, playgrounds, seen_ids, out);
            }
            Inline::Link { text, .. } => {
                walk_inlines_for_demos(text, file, playgrounds, seen_ids, out);
            }
            _ => {}
        }
    }
}

fn check_demo_id(
    id: &str,
    file: &str,
    line: usize,
    column: usize,
    playgrounds: &PlaygroundRegistry,
    seen_ids: &mut BTreeSet<String>,
    out: &mut Vec<DocsDiagnostic>,
) {
    seen_ids.insert(id.to_string());
    if !playgrounds.contains(id) {
        out.push(DocsDiagnostic {
            file: file.to_string(),
            line,
            column,
            message: format!(
                "Unknown LiveDemo id '{id}' (registered demos: {})",
                playgrounds.ids().join(", ")
            ),
        });
    }
}

/// Validates `<LangOnly lang="...">` names only known SDK language tokens.
fn check_lang_only(comp: &nativeview_mdx::ComponentNode, file: &str, out: &mut Vec<DocsDiagnostic>) {
    let raw = match comp.prop("lang") {
        Some(PropValue::String(s)) => s.as_str(),
        _ => "",
    };
    if let Err(message) = parse_lang_only_list(raw) {
        out.push(DocsDiagnostic {
            file: file.to_owned(),
            line: comp.pos.line,
            column: comp.pos.column,
            message,
        });
    }
}

/// Every `<LangTabs>` child is a fenced block in a distinct SDK language (fence tag or
/// `sdk=<language>` meta).
fn check_lang_tabs(comp: &ComponentNode, file: &str, out: &mut Vec<DocsDiagnostic>) {
    if comp.children.is_empty() {
        out.push(DocsDiagnostic {
            file: file.to_owned(),
            line: comp.pos.line,
            column: comp.pos.column,
            message: "<LangTabs> is empty".to_owned(),
        });
    }
    let mut seen = BTreeSet::new();
    for child in &comp.children {
        let problem = match child {
            Block::CodeBlock(cb) => match code_block_language(cb) {
                Some(language) if !seen.insert(language.as_str()) => {
                    Some(format!("<LangTabs> has two {} blocks", language.label()))
                }
                Some(_) => None,
                None => Some(format!(
                    "<LangTabs> block `{}` names no SDK language: use a language fence tag or add `sdk=<rust|swift|kotlin|dart|cpp|typescript>`",
                    cb.lang.as_deref().unwrap_or("")
                )),
            },
            _ => Some("<LangTabs> children must be fenced code blocks".to_owned()),
        };
        if let Some(message) = problem {
            out.push(DocsDiagnostic { file: file.to_owned(), line: comp.pos.line, column: comp.pos.column, message });
        }
    }
}

fn merge_colocated_module_docs(
    content_dir: &Path,
    source: &mut SiteSource,
    disk_paths: &mut BTreeMap<String, PathBuf>,
) -> Result<(), String> {
    let Some(repo_root) = content_dir.parent().and_then(Path::parent) else {
        return Ok(());
    };
    for krate in colocated_crates(repo_root)?.into_iter().filter(|c| c.has_docs) {
        let docs_dir = repo_root.join(krate.docs_rel());
        let sub = SiteSource::from_dir(&docs_dir)
            .map_err(|e| format!("failed to read {}: {e}", docs_dir.display()))?;
        for (rel, content) in sub.files {
            let vpath = format!("modules/{}/{rel}", krate.slug);
            disk_paths.insert(vpath.clone(), docs_dir.join(&rel));
            source.insert(vpath, content);
        }
    }
    Ok(())
}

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
/// - Every non-`Rust-only` colocated crate with `docs/` (and every spec crate, even when `docs/`
///   is missing or empty) must ship complete 6-language `<LangTabs>` on `modules/<slug>/index.mdx`
///   and `modules/<slug>/getting-started.mdx`, ratcheted by `docs/langtabs-allowlist.txt`.
/// - Every compiled `modules/<slug>/*.mdx` page across all colocated crates (including `Rust-only`
///   crates) must have zero unwrapped `rust`, `rs`, or `toml` fenced code blocks outside
///   `<LangTabs>` / `<LangOnly lang="rust">`, and every `<LangTabs>` on every page must cover all
///   6 SDK languages and never be nested inside `<LangOnly>`.
fn validate_module_docs_lang_coverage(
    content_dir: &Path,
    site: &CompiledSite,
    out: &mut Vec<DocsDiagnostic>,
) {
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
            .filter(|p| p.source_path.starts_with(&prefix) && p.source_path.ends_with(".mdx"))
        {
            for hit in find_unwrapped_rust_code_blocks(&page.blocks) {
                out.push(DocsDiagnostic {
                    file: page.source_path.clone(),
                    line: hit.line,
                    column: 1,
                    message: format!(
                        "Unwrapped `{}` code block in `{}` (line {}): upgrade to a 6-language `<LangTabs>` block or wrap Rust-only snippets in `<LangOnly lang=\"rust\">` ([INV:langtabs-complete])",
                        hit.lang, page.source_path, hit.line
                    ),
                });
            }
            let allowlist_exempt_tabs =
                allowlisted && (page.source_path == index_vpath || page.source_path == gs_vpath);
            if !allowlist_exempt_tabs {
                for hit in find_incomplete_langtabs(&page.blocks) {
                    if hit.inside_lang_only {
                        out.push(DocsDiagnostic {
                            file: page.source_path.clone(), line: hit.line, column: 1,
                            message: format!(
                                "Module `{slug}` `{}` (line {}) nests `<LangTabs>` inside `<LangOnly>`, hiding it from non-matching languages ([INV:langtabs-complete])",
                                page.source_path, hit.line
                            ),
                        });
                    }
                    if !hit.missing.is_empty() {
                        let names: Vec<&str> = hit.missing.iter().map(|l| l.as_str()).collect();
                        out.push(DocsDiagnostic {
                            file: page.source_path.clone(), line: hit.line, column: 1,
                            message: format!(
                                "Module `{slug}` `{}` (line {}) `<LangTabs>` is missing SDK language(s): {} ([INV:langtabs-complete])",
                                page.source_path, hit.line, names.join(", ")
                            ),
                        });
                    }
                }
            }
        }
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

#[cfg(test)]
mod tests;
