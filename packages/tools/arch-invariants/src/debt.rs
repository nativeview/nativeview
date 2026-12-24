//! The structural rules `main` does not meet yet: their findings are counted and may only shrink
//! ([`growth`]), while every other rule must hold. `examples/debt.rs` prints them against a base
//! checkout for the `arch-debt` suite; the rules and their own limits stay as they are.

use std::collections::BTreeMap;

use nativeview_abi::policy::Policy;

use crate::placement::live::check_host_policy_constants;
use crate::{ast_enums, ast_layout, dup_functions, hygiene, RepoIndex, Violation};

/// One rule with open findings.
pub struct Debt {
    /// The `[INV:…]` id.
    pub rule: &'static str,
    /// The test that enforces it, left out of the `arch` suite.
    pub test: &'static str,
    pub findings: Vec<Violation>,
}

/// Every rule with open findings, measured on `idx`.
pub fn open_debt(idx: &RepoIndex, policies: &[&Policy]) -> Vec<Debt> {
    vec![
        Debt {
            rule: "typed-domain-handles",
            test: "crate_dag::bare_primitive_domain_fields_in_core_and_module_roots",
            findings: bare_primitives(idx).core_and_modules,
        },
        Debt {
            rule: "no-manual-repr-enum-converters",
            test: "crate_dag::cross_file_enums_converters_and_match_tables",
            findings: duplicate_enum_tables(idx),
        },
        Debt {
            rule: "no-duplicate-functions",
            test: "crate_dag::no_duplicate_functions_workspace_wide",
            findings: dup_functions::check_duplicate_functions(idx).violations,
        },
        Debt {
            rule: "host-policy-single-source",
            test: "placement::host_policy_constants_single_source",
            findings: check_host_policy_constants(idx, policies),
        },
        Debt {
            rule: "no-stutter-names",
            test: "hygiene::no_stutter_names_repo_wide",
            findings: hygiene::stutter_names::check_no_stutter_names(idx),
        },
    ]
}

/// A rule with more findings than the base checkout has.
pub struct Growth<'a> {
    pub rule: &'static str,
    pub before: usize,
    pub after: usize,
    /// The findings the base does not have. The same code on another line of a file is not new.
    pub new: Vec<&'a Violation>,
}

/// The rules with more findings in `now` than in `base`.
pub fn growth<'a>(base: &[Debt], now: &'a [Debt]) -> Vec<Growth<'a>> {
    now.iter()
        .filter_map(|debt| {
            let known = base.iter().find(|b| b.rule == debt.rule).map_or(&[][..], |b| &b.findings);
            if debt.findings.len() <= known.len() {
                return None;
            }
            let mut left: BTreeMap<(&str, &str), usize> = BTreeMap::new();
            for finding in known {
                *left.entry((&finding.path, &finding.snippet)).or_default() += 1;
            }
            let new = debt.findings.iter().filter(|finding| {
                match left.get_mut(&(finding.path.as_str(), finding.snippet.as_str())) {
                    Some(n) if *n > 0 => {
                        *n -= 1;
                        false
                    }
                    _ => true,
                }
            });
            Some(Growth { rule: debt.rule, before: known.len(), after: debt.findings.len(), new: new.collect() })
        })
        .collect()
}

/// The `limit` files with the most findings, most first.
pub fn top_files(findings: &[Violation], limit: usize) -> Vec<(&str, usize)> {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for finding in findings {
        *count.entry(&finding.path).or_default() += 1;
    }
    let mut files: Vec<_> = count.into_iter().collect();
    files.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    files.truncate(limit);
    files
}

/// Duplicate enums, redundant converters and match tables across the production sources.
pub fn duplicate_enum_tables(idx: &RepoIndex) -> Vec<Violation> {
    let files = ast_enums::collect_workspace_prod_rs(idx);
    assert!(!files.is_empty(), "the scan must see the workspace's sources");
    let mut found = Vec::new();
    for f in files.iter().filter(|f| f.rel.starts_with("packages/")) {
        ast_enums::scan_match_tables(&f.rel, &f.parsed.raw, &f.parsed.ast, &mut found);
    }
    let refs: Vec<_> = files.iter().map(|f| (f.rel.clone(), f.parsed.raw.as_str(), &f.parsed.ast)).collect();
    ast_enums::scan_duplicate_enums_and_converters(&refs, &mut found);
    found
}

/// Findings of [`bare_primitives`].
#[derive(Default)]
pub struct BarePrimitives {
    /// Fields in `packages/core/store`, where none are allowed.
    pub store: Vec<Violation>,
    /// Fields in the other core crates and the module roots.
    pub core_and_modules: Vec<Violation>,
    /// Bare handle parameters of core APIs.
    pub handle_params: Vec<Violation>,
}

/// Ids, units and handles spelled as bare numbers in core crates and module roots.
pub fn bare_primitives(idx: &RepoIndex) -> BarePrimitives {
    let mut out = BarePrimitives::default();
    let mut core_files = 0usize;
    for pkg in idx.graph.workspace().iter() {
        let Some(dir) = pkg.source().workspace_path().map(|p| p.as_str().replace('\\', "/")) else {
            continue;
        };
        let core = dir.starts_with("packages/core/");
        if !core && !(dir.starts_with("packages/modules/") && dir.matches('/').count() == 2) {
            continue;
        }
        for rel in idx.rs_files_under(&format!("{dir}/src")) {
            if idx.is_test_tooling(&rel) {
                continue;
            }
            let Some(parsed) = idx.parse_rust(&rel) else { continue };
            let fields = if dir == "packages/core/store" && rel != "packages/core/store/src/events.rs" {
                &mut out.store
            } else {
                &mut out.core_and_modules
            };
            ast_layout::scan_bare_primitive_domain_fields(&rel, &parsed.raw, &parsed.ast, fields);
            if core {
                core_files += 1;
                ast_layout::scan_bare_handle_params(&rel, &parsed.raw, &parsed.ast, &mut out.handle_params);
            }
        }
    }
    assert!(core_files > 0, "the scan must see packages/core sources");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn debt(rule: &'static str, paths: &[&str]) -> Debt {
        Debt { rule, test: "", findings: paths.iter().map(|p| Violation::new(*p, 1, "", "")).collect() }
    }

    #[test]
    fn only_growth_is_reported() {
        let base = [debt("a", &["x", "y"]), debt("b", &["x"]), debt("c", &["x"])];
        let now = [debt("a", &["x"]), debt("b", &["z"]), debt("c", &["x", "y"]), debt("new", &["x"])];
        let grown: Vec<_> = growth(&base, &now).iter().map(|g| (g.rule, g.before, g.after)).collect();
        assert_eq!(grown, [("c", 1, 2), ("new", 0, 1)]);
        assert!(growth(&base, &base).is_empty());
    }

    #[test]
    fn growth_names_the_findings_the_base_does_not_have() {
        let findings = |list: &[(&str, usize, &str)]| {
            let findings = list.iter().map(|&(path, line, code)| Violation::new(path, line, code, "")).collect();
            [Debt { rule: "a", test: "", findings }]
        };
        let base = findings(&[("x", 1, "one"), ("x", 2, "gone")]);
        let now = findings(&[("x", 7, "one"), ("x", 8, "one"), ("y", 1, "one")]);
        let grown = growth(&base, &now);
        let new: Vec<_> = grown[0].new.iter().map(|v| (v.path.as_str(), v.line)).collect();
        assert_eq!(new, [("x", 8), ("y", 1)]);
    }

    #[test]
    fn the_files_with_most_findings_come_first() {
        let d = debt("a", &["b", "a", "b", "c", "a", "b"]);
        assert_eq!(top_files(&d.findings, 2), [("b", 3), ("a", 2)]);
        assert!(top_files(&[], 3).is_empty());
    }
}
