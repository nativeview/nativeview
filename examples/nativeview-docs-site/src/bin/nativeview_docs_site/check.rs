//! `nativeview-docs-site check` — validates frontmatter, internal links, `#anchors`, `_meta.toml`
//! ordering entries, duplicate routes, and `<LiveDemo>` IDs against `PlaygroundRegistry`.

use std::collections::BTreeSet;
use std::path::Path;

use nativeview_docs::{
    MODULE_BENTO_REGISTRY_PREFIX, MODULE_GUIDE_HERO_REGISTRY_PREFIX, PlaygroundRegistry,
    default_component_registry,
};
use nativeview_mdx::{
    Block, CompileOptions, CompiledPage, CompiledSite, DiagnosticSeverity, DirectiveBlock,
    DocsDiagnostic, Inline, PropValue, SiteSource, compile_site_with_validation,
    validate_meta_manifests,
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
    merge_colocated_module_docs(content_dir, &mut source)?;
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

    validate_meta_manifests(&source, &mut diagnostics);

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
                } else if comp.name == "ModuleBento"
                    && let Some(PropValue::String(id)) = comp.prop("id")
                {
                    let key = format!("{MODULE_BENTO_REGISTRY_PREFIX}{id}");
                    seen_ids.insert(key.clone());
                    if playgrounds.get(&key).is_none() {
                        out.push(DocsDiagnostic {
                            file: file.to_owned(),
                            line: comp.pos.line,
                            column: comp.pos.column,
                            message: format!(
                                "Unknown ModuleBento id '{id}' (not registered under '{key}' in PlaygroundRegistry)"
                            ),
                        });
                    }
                } else if comp.name == "ModuleGuideHero"
                    && let Some(PropValue::String(id)) = comp.prop("id")
                {
                    let key = format!("{MODULE_GUIDE_HERO_REGISTRY_PREFIX}{id}");
                    seen_ids.insert(key.clone());
                    if playgrounds.get(&key).is_none() {
                        out.push(DocsDiagnostic {
                            file: file.to_owned(),
                            line: comp.pos.line,
                            column: comp.pos.column,
                            message: format!(
                                "Unknown ModuleGuideHero id '{id}' (not registered under '{key}' in PlaygroundRegistry)"
                            ),
                        });
                    }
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

fn merge_colocated_module_docs(content_dir: &Path, source: &mut SiteSource) -> Result<(), String> {
    let Some(repo_root) = content_dir.parent().and_then(Path::parent) else {
        return Ok(());
    };
    let modules_root = repo_root.join("packages").join("modules");
    if !modules_root.is_dir() {
        return Ok(());
    }
    let entries = std::fs::read_dir(&modules_root)
        .map_err(|e| format!("failed to read {}: {e}", modules_root.display()))?;
    let mut module_docs: Vec<(String, std::path::PathBuf)> = Vec::new();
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
            source.insert(format!("modules/{slug}/{rel}"), content);
        }
    }
    Ok(())
}
