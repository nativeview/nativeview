//! `cargo nve docs check` — standalone generic `nve-mdx` validation plus optional site-package
//! delegation (so custom `PlaygroundRegistry` `<LiveDemo>` IDs are verified without linking any
//! example crate into `nve-cli`).

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::process::Command;

use nve_mdx::{
    CompileOptions, ComponentRegistry, Diagnostic, DiagnosticSeverity, SiteSource,
    compile_site_with_validation, parse_meta_toml,
};

use crate::docs::build::resolve_site_package_bin;

/// Unified diagnostic emitted by standalone `nve docs check`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DocsDiagnostic {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl fmt::Display for DocsDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}",
            self.file, self.line, self.column, self.message
        )
    }
}

/// CLI entrypoint for `cargo nve docs check`.
pub(crate) fn run_check(
    content_dir: &Path,
    site_package: Option<&str>,
    generic: bool,
) -> Result<(), String> {
    if !generic
        && let Some((pkg, bin_path)) = resolve_site_package_bin(site_package)?
    {
        let status = Command::new(&bin_path)
            .arg("check")
            .arg("--content")
            .arg(content_dir)
            .status()
            .map_err(|e| format!("failed to run docs site binary '{}' ({pkg}): {e}", bin_path.display()))?;
        return if status.success() {
            Ok(())
        } else {
            Err(format!("`{pkg} check` exited with {status}"))
        };
    }

    run_generic_check(content_dir)
}

/// Standalone `nve-mdx` validation for any external documentation directory.
pub(crate) fn run_generic_check(content_dir: &Path) -> Result<(), String> {
    if !content_dir.is_dir() {
        return Err(format!(
            "content directory does not exist: {}",
            content_dir.display()
        ));
    }

    let source = SiteSource::from_dir(content_dir)
        .map_err(|e| format!("failed to read {}: {e}", content_dir.display()))?;
    let meta_count = source
        .files
        .keys()
        .filter(|k| k.ends_with("_meta.toml"))
        .count();

    let registry = ComponentRegistry::new();
    let (site, mdx_diags) =
        compile_site_with_validation(&source, &CompileOptions::default(), &registry);

    let mut diagnostics: Vec<DocsDiagnostic> = mdx_diags
        .into_iter()
        .filter(|d| d.severity == DiagnosticSeverity::Error)
        .map(from_mdx_diag)
        .collect();

    validate_meta_manifests(&source, &mut diagnostics);

    diagnostics.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.column.cmp(&b.column))
    });

    if !diagnostics.is_empty() {
        for diag in &diagnostics {
            eprintln!("  [error] {diag}");
        }
        return Err(format!(
            "docs check failed with {} error(s) across {} pages",
            diagnostics.len(),
            site.pages.len()
        ));
    }

    let search_bytes = site
        .search_index
        .encode()
        .map_err(|e| format!("failed to encode {}: {e}", nve_mdx::SEARCH_INDEX_FILE_NAME))?
        .len();

    println!(
        "✓ docs check passed: {} pages, {} _meta.toml manifests, {} ({:.1} KiB)",
        site.pages.len(),
        meta_count,
        nve_mdx::SEARCH_INDEX_FILE_NAME,
        search_bytes as f64 / 1024.0
    );
    Ok(())
}

fn from_mdx_diag(d: Diagnostic) -> DocsDiagnostic {
    DocsDiagnostic {
        file: d.file,
        line: d.line,
        column: d.column,
        message: d.message,
    }
}

fn validate_meta_manifests(source: &SiteSource, out: &mut Vec<DocsDiagnostic>) {
    for (rel_path, content) in &source.files {
        if !rel_path.ends_with("_meta.toml") {
            continue;
        }
        let dir_prefix = rel_path
            .strip_suffix("_meta.toml")
            .unwrap_or("")
            .trim_end_matches('/');

        let mut direct_stems = BTreeSet::new();
        let mut child_dirs = BTreeSet::new();
        let search_prefix = if dir_prefix.is_empty() {
            String::new()
        } else {
            format!("{dir_prefix}/")
        };

        for file_key in source.files.keys() {
            let Some(rest) = file_key.strip_prefix(&search_prefix) else {
                continue;
            };
            if let Some((sub, _)) = rest.split_once('/') {
                child_dirs.insert(sub.to_string());
            } else if let Some(stem) = rest.strip_suffix(".mdx").or_else(|| rest.strip_suffix(".md"))
            {
                direct_stems.insert(stem.to_string());
            }
        }

        for entry in parse_meta_toml(content) {
            if entry.separator || entry.href.is_some() || entry.hidden {
                continue;
            }
            if !direct_stems.contains(&entry.key) && !child_dirs.contains(&entry.key) {
                out.push(DocsDiagnostic {
                    file: rel_path.clone(),
                    line: 1,
                    column: 1,
                    message: format!(
                        "_meta.toml references missing page or directory '{}'",
                        entry.key
                    ),
                });
            }
        }
    }
}
