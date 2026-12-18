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
    check_blocks_langtabs_complete, compile_site_with_validation, expand_code_includes,
    parse_langtabs_allowlist, validate_meta_manifests,
};

/// Complete validation summary returned by [`validate_content_dir`].
pub(crate) struct CheckResult {
    pub site: CompiledSite,
    pub diagnostics: Vec<DocsDiagnostic>,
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
    let mut include_diagnostics = Vec::new();
    for (virtual_path, content) in &mut source.files {
        if !(virtual_path.ends_with(".mdx") || virtual_path.ends_with(".md")) {
            continue;
        }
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
    validate_spec_modules_langtabs(content_dir, &site, &mut diagnostics);

    let playgrounds = nativeview_docs_site::playground_registry();
    let mut demo_ids_seen = BTreeSet::new();
    for page in &site.pages {
        validate_page_demos(page, &playgrounds, &mut demo_ids_seen, &mut diagnostics);
    }

    diagnostics.sort_by(|a, b| {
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
        page_count,
        meta_count,
        demo_count: demo_ids_seen.len(),
        search_bytes,
    })
}

/// CLI entrypoint for `nativeview-docs-site check`.
pub(crate) fn run_check(content_dir: &Path) -> Result<(), String> {
    let report = validate_content_dir(content_dir)?;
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
        "✓ docs check passed: {} pages, {} _meta.toml manifests, {} live demos, {} ({:.1} KiB)",
        report.page_count,
        report.meta_count,
        report.demo_count,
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
    let modules_root = repo_root.join("packages").join("modules");
    if !modules_root.is_dir() {
        return Ok(());
    }
    let entries = std::fs::read_dir(&modules_root)
        .map_err(|e| format!("failed to read {}: {e}", modules_root.display()))?;
    let mut module_docs: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("read_dir entry in {}: {e}", modules_root.display()))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(slug) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if slug.starts_with('.') {
            continue;
        }
        let docs_dir = path.join("docs");
        if docs_dir.is_dir() {
            module_docs.push((slug, docs_dir));
        }
    }
    module_docs.sort_by(|a, b| a.0.cmp(&b.0));

    for (slug, docs_dir) in module_docs {
        let sub = SiteSource::from_dir(&docs_dir)
            .map_err(|e| format!("failed to read {}: {e}", docs_dir.display()))?;
        for (rel, content) in sub.files {
            let vpath = format!("modules/{slug}/{rel}");
            disk_paths.insert(vpath.clone(), docs_dir.join(&rel));
            source.insert(vpath, content);
        }
    }
    Ok(())
}

/// Enforces `[INV:langtabs-complete]` inside `nativeview-docs-site check`: every module with
/// `packages/modules/<cap>/src/spec.rs` must ship a `docs/getting-started.mdx` page containing a
/// `<LangTabs>` covering all 6 SDK languages, ratcheted by `docs/langtabs-allowlist.txt`.
fn validate_spec_modules_langtabs(
    content_dir: &Path,
    site: &CompiledSite,
    out: &mut Vec<DocsDiagnostic>,
) {
    let Some(repo_root) = content_dir.parent().and_then(Path::parent) else {
        return;
    };
    let modules_root = repo_root.join("packages").join("modules");
    if !modules_root.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&modules_root) else {
        return;
    };
    let mut spec_modules: BTreeSet<String> = BTreeSet::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || !path.join("src").join("spec.rs").is_file() {
            continue;
        }
        if let Some(slug) = entry.file_name().to_str()
            && !slug.starts_with('.')
        {
            spec_modules.insert(slug.to_owned());
        }
    }
    if spec_modules.is_empty() {
        return;
    }

    let allowlist_path = repo_root.join(LANGTABS_ALLOWLIST_PATH);
    let allowlist = match std::fs::read_to_string(&allowlist_path) {
        Ok(raw) => parse_langtabs_allowlist(&raw),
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

    for slug in &allowlist {
        if !spec_modules.contains(slug) {
            out.push(DocsDiagnostic {
                file: LANGTABS_ALLOWLIST_PATH.to_owned(),
                line: 1,
                column: 1,
                message: format!(
                    "Stale allowlist entry `{slug}`: no `packages/modules/{slug}/src/spec.rs` exists ([INV:langtabs-complete])"
                ),
            });
        }
    }

    for slug in &spec_modules {
        let vpath = format!("modules/{slug}/getting-started.mdx");
        let allowlisted = allowlist.contains(slug);
        match site.pages.iter().find(|p| p.source_path == vpath) {
            None => {
                if !allowlisted {
                    out.push(DocsDiagnostic {
                        file: format!("packages/modules/{slug}/docs/getting-started.mdx"),
                        line: 1,
                        column: 1,
                        message: format!(
                            "Spec module `{slug}` is missing `docs/getting-started.mdx` with a 6-language `<LangTabs>` ([INV:langtabs-complete])"
                        ),
                    });
                }
            }
            Some(page) => match check_blocks_langtabs_complete(&page.blocks) {
                LangTabsCompleteness::Complete => {
                    if allowlisted {
                        out.push(DocsDiagnostic {
                            file: LANGTABS_ALLOWLIST_PATH.to_owned(),
                            line: 1,
                            column: 1,
                            message: format!(
                                "Stale allowlist entry `{slug}`: `packages/modules/{slug}/docs/getting-started.mdx` now has complete 6-language `<LangTabs>`; remove `{slug}` from `{LANGTABS_ALLOWLIST_PATH}` ([INV:langtabs-complete])"
                            ),
                        });
                    }
                }
                LangTabsCompleteness::NoLangTabs => {
                    if !allowlisted {
                        out.push(DocsDiagnostic {
                            file: vpath,
                            line: 1,
                            column: 1,
                            message: format!(
                                "Spec module `{slug}` getting-started page has no `<LangTabs>` covering all 6 SDK languages ([INV:langtabs-complete])"
                            ),
                        });
                    }
                }
                LangTabsCompleteness::MissingLanguages(missing) => {
                    if !allowlisted {
                        let names: Vec<&str> = missing.iter().map(|l| l.as_str()).collect();
                        out.push(DocsDiagnostic {
                            file: vpath,
                            line: 1,
                            column: 1,
                            message: format!(
                                "Spec module `{slug}` getting-started `<LangTabs>` is missing SDK language(s): {} ([INV:langtabs-complete])",
                                names.join(", ")
                            ),
                        });
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_content_dir_expands_lang_tabs_includes_and_fails_on_missing_file_or_region() {
        let tmp = std::env::temp_dir().join(format!("nv-docs-check-inc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let content = tmp.join("docs/content");
        let examples = tmp.join("docs/examples");
        std::fs::create_dir_all(&content).unwrap();
        std::fs::create_dir_all(&examples).unwrap();
        std::fs::write(
            examples.join("Main.swift"),
            "// #region copy\nlet x = 42\n// #endregion\n",
        )
        .unwrap();
        std::fs::write(
            content.join("index.mdx"),
            "---\ntitle: Home\n---\n\n<LangTabs>\n\n```swift file=../examples/Main.swift region=copy\n```\n\n</LangTabs>\n",
        )
        .unwrap();

        let ok = validate_content_dir(&content).expect("validate valid include");
        assert!(ok.diagnostics.is_empty(), "unexpected diagnostics: {:?}", ok.diagnostics);
        assert!(ok.site.pages[0].plain_text.contains("let x = 42"));

        std::fs::write(
            content.join("broken.mdx"),
            "---\ntitle: Broken\n---\n\n```swift file=../examples/Missing.swift\n```\n\n```swift file=../examples/Main.swift region=missing\n```\n",
        )
        .unwrap();
        let err = validate_content_dir(&content).expect("validate broken include");
        assert_eq!(err.diagnostics.len(), 2, "diagnostics: {:?}", err.diagnostics);
        assert!(err.diagnostics[0].message.contains("does not exist"));
        assert!(err.diagnostics[1].message.contains("region `missing` not found"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
