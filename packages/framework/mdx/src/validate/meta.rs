//! Manifest validation (`_meta.toml`) and unified [`DocsDiagnostic`] type.

use std::collections::BTreeSet;
use std::fmt;

use crate::nav::{SiteSource, parse_meta_toml};

use super::Diagnostic;

/// Unified location-tagged documentation validation diagnostic shared across CLI and site checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocsDiagnostic {
    /// Relative source file path.
    pub file: String,
    /// 1-based line number.
    pub line: usize,
    /// 1-based column number.
    pub column: usize,
    /// Human-readable error message.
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

impl From<Diagnostic> for DocsDiagnostic {
    fn from(d: Diagnostic) -> Self {
        Self {
            file: d.file,
            line: d.line,
            column: d.column,
            message: d.message,
        }
    }
}

/// Validates every `_meta.toml` manifest in `source` so non-separator, non-hidden, non-external
/// entries reference an existing sibling page (`.md`/`.mdx`) or subdirectory.
pub fn validate_meta_manifests(source: &SiteSource, out: &mut Vec<DocsDiagnostic>) {
    for (rel_path, content) in &source.files {
        if rel_path != "_meta.toml" && !rel_path.ends_with("/_meta.toml") {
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
