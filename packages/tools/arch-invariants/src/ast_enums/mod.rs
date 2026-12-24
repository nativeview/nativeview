//! Cross-file Rust AST checks for:
//! 1. Structural same-file & cross-file duplicated enum match/assignment dispatch tables
//!    (same-direction AND mirrored, enforced unconditionally at zero tolerance).
//! 2. Duplicate `pub enum` definitions (by name and by identical unit-variant set across workspace),
//!    redundant internal NV->NV enum/discriminant converters (by signature AND match body),
//!    compact discriminant matches, and core enum<->str keyword tables (`Stage::Post1B1D`).

mod converters;
mod extract;
mod fingerprint;
mod free_vars;
mod inspect;
mod legacy_tables;
mod normalize;
mod patterns;
mod repr;
mod scope;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;

use crate::{
    is_cfg_test_attr, is_self_invariant_file, ParsedRustFile,
    RepoIndex, Violation,
};

pub use converters::scan_duplicate_enums_and_converters;
pub use fingerprint::{
    scan_duplicate_enum_match_arms, scan_duplicate_enum_match_arms_with_crates, DuplicateKind,
    MatchDuplicate, MIN_DUPLICATE_ARMS,
};
pub use legacy_tables::scan_match_tables;
pub use repr::{
    scan_manual_repr_enum_converters, scan_manual_repr_enum_converters_with_crates,
};

use extract::MatchSite;
use fingerprint::find_duplicate_match_sites;

pub struct WorkspaceProdFile {
    pub rel: String,
    pub crate_name: Option<String>,
    pub parsed: ParsedRustFile,
}

static WORKSPACE_PROD_INDEX: OnceLock<Vec<(String, Option<String>)>> = OnceLock::new();
static WORKSPACE_MATCH_SITES: OnceLock<Vec<MatchSite>> = OnceLock::new();

/// True if `rel` is a production Rust source file eligible for cross-file AST enum checks
/// (excluding test tooling by the module tree, `arch-invariants`, and generated files).
pub fn is_workspace_prod_rs_path(idx: &RepoIndex, rel: &str) -> bool {
    rel.ends_with(".rs") && idx.is_production_source(rel) && !is_self_invariant_file(rel)
}

fn workspace_prod_paths(idx: &RepoIndex) -> &'static [(String, Option<String>)] {
    WORKSPACE_PROD_INDEX.get_or_init(|| {
        let mut pkg_prefixes: Vec<(String, String)> = idx
            .graph
            .workspace()
            .iter()
            .filter_map(|pkg| {
                let dir = pkg.source().workspace_path()?.as_str().replace('\\', "/");
                let prefix = format!("{}/", dir.trim_end_matches('/'));
                let crate_ident = pkg.name().replace('-', "_");
                Some((prefix, crate_ident))
            })
            .collect();
        // Longest directory prefix first so nested crates (e.g. `packages/modules/tv/web/`) win over parents.
        pkg_prefixes.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));

        let mut paths = idx.rs_files_under("packages");
        paths.extend(idx.rs_files_under("hosts"));
        paths.extend(idx.rs_files_under("examples"));
        paths.sort();
        paths.dedup();

        paths
            .into_iter()
            .filter(|rel| is_workspace_prod_rs_path(idx, rel))
            .map(|rel| {
                let crate_name = pkg_prefixes
                    .iter()
                    .find(|(prefix, _)| rel.starts_with(prefix.as_str()))
                    .map(|(_, name)| name.clone());
                (rel, crate_name)
            })
            .collect()
    })
}

/// Parses all production `.rs` files across `packages/`, `hosts/`, and `examples/`
/// (skipping tests, benches, generated files, `arch-invariants`, and `#![cfg(test)]` files),
/// reusing `RepoIndex::text_cache` for zero duplicate disk I/O.
pub fn collect_workspace_prod_rs(idx: &RepoIndex) -> Vec<WorkspaceProdFile> {
    let mut parsed = Vec::new();
    for (rel, crate_name) in workspace_prod_paths(idx) {
        if let Some(pf) = idx.parse_rust(rel)
            && !is_cfg_test_attr(&pf.ast.attrs)
        {
            parsed.push(WorkspaceProdFile {
                rel: rel.clone(),
                crate_name: crate_name.clone(),
                parsed: pf,
            });
        }
    }
    parsed
}

fn workspace_match_sites(idx: &RepoIndex) -> &'static [MatchSite] {
    WORKSPACE_MATCH_SITES.get_or_init(|| {
        let mut sites = Vec::new();
        let mut opaque_seed = 0usize;
        for (rel, crate_name) in workspace_prod_paths(idx) {
            let Some(raw) = idx.read_text(rel) else {
                continue;
            };
            if !raw.contains("match") && !raw.contains("if") {
                continue;
            }
            let Some(pf) = idx.parse_rust(rel) else {
                continue;
            };
            if is_cfg_test_attr(&pf.ast.attrs) {
                continue;
            }
            extract::extract_match_sites_with_crate(
                rel,
                &pf.raw,
                &pf.ast,
                crate_name.as_deref(),
                &mut opaque_seed,
                &mut sites,
            );
        }
        sites
    })
}

/// Formats every detected duplicate enum match/assignment site as a zero-tolerance violation.
pub fn format_duplicate_violations(duplicates: &[MatchDuplicate]) -> Vec<Violation> {
    duplicates
        .iter()
        .map(|dup| {
            let reason = match dup.kind {
                DuplicateKind::SameDirection => format!(
                    "Duplicated enum match/assignment dispatch on `{}` ({} identical arms, {} distinct bodies) between `{}` ({}:{}) and `{}` ({}:{}) — extract one shared helper/table",
                    dup.enum_name,
                    dup.overlap_arms,
                    dup.distinct_bodies,
                    dup.symbol_a,
                    dup.file_a,
                    dup.line_a,
                    dup.symbol_b,
                    dup.file_b,
                    dup.line_b,
                ),
                DuplicateKind::Mirrored => format!(
                    "Duplicated bidirectional/mirrored enum mapping on `{}` ({} mirrored arms) between `{}` ({}:{}) and `{}` ({}:{}) — generate from one source of truth",
                    dup.enum_name,
                    dup.overlap_arms,
                    dup.symbol_a,
                    dup.file_a,
                    dup.line_a,
                    dup.symbol_b,
                    dup.file_b,
                    dup.line_b,
                ),
            };
            Violation::new(&dup.file_a, dup.line_a, &dup.snippet_a, reason)
        })
        .collect()
}

/// Runs the workspace-wide duplicate enum match/assignment fingerprinter at zero tolerance.
pub fn check_duplicate_enum_match_arms(idx: &RepoIndex) -> Vec<Violation> {
    let sites = workspace_match_sites(idx);
    format_duplicate_violations(&find_duplicate_match_sites(sites))
}
