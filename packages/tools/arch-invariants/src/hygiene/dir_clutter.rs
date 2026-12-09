//! `[INV:no-flat-dir-clutter]`: zero-exemption directory hygiene for Rust `src/**` and `tests/**`
//! trees under `packages/`, `hosts/`, and `examples/`.
//!
//! Enforces four structural rules (ignoring `target/`, `.git/`, `node_modules/`, `dist/`, and
//! `*.generated.rs`):
//! 1. No hybrid `<name>.rs` alongside a sibling `<name>/` directory in `src/**` (use `<name>/mod.rs`).
//! 2. No `<prefix>_*.rs` sibling alongside an existing `<prefix>/` directory in `src/**` (group into `<prefix>/`).
//! 3. No `>= 3` flat siblings sharing `<prefix>` in `src/**` (counting `<prefix>.rs` + `<prefix>_*.rs` under
//!    `<prefix>`, ignoring `mod.rs`/`lib.rs`/`main.rs`).
//! 4. At most `16` non-generated `.rs` files in any single `src/**` or `tests/**` directory.

use std::collections::{BTreeMap, BTreeSet};

use crate::{RepoIndex, SourceTree, Violation};

pub const MAX_RS_FILES_PER_DIR: usize = 16;
pub const MAX_PREFIX_GROUP_FILES: usize = 3;

const SCAN_ROOTS: &[&str] = &["packages", "hosts", "examples"];
const IGNORED_PATH_SEGMENTS: &[&str] = &["target", ".git", "node_modules", "dist"];
const IGNORED_ENTRY_FILES: &[&str] = &["mod.rs", "lib.rs", "main.rs"];

/// Enforces `[INV:no-flat-dir-clutter]` across `packages/`, `hosts/`, and `examples/` on `idx`.
pub fn check_no_flat_dir_clutter(idx: &RepoIndex) -> Vec<Violation> {
    scan_dir_clutter(idx)
}

/// Scans any [`SourceTree`] (live [`RepoIndex`], overlay, or synthetic [`crate::DiskTree`])
/// against all four `[INV:no-flat-dir-clutter]` rules.
pub fn scan_dir_clutter(tree: &dyn SourceTree) -> Vec<Violation> {
    let mut rs_by_dir: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for root in SCAN_ROOTS {
        for rel in tree.files_under(root) {
            if has_ignored_segment(&rel) || !rel.ends_with(".rs") || rel.ends_with(".generated.rs")
            {
                continue;
            }
            let Some((dir, file)) = rel.rsplit_once('/') else {
                continue;
            };
            if !dir.split('/').any(|seg| seg == "src" || seg == "tests") {
                continue;
            }
            rs_by_dir
                .entry(dir.to_owned())
                .or_default()
                .insert(file.to_owned());
        }
    }

    let mut violations = Vec::new();
    for (dir, rs_files) in &rs_by_dir {
        if dir.split('/').any(|seg| seg == "src") {
            let subdirs: BTreeSet<String> = tree
                .dirs_in(dir)
                .into_iter()
                .filter(|name| !IGNORED_PATH_SEGMENTS.contains(&name.as_str()))
                .collect();

            check_hybrid_and_prefix_subdirs(dir, rs_files, &subdirs, &mut violations);
            check_prefix_groups(dir, rs_files, &mut violations);
        }
        check_dir_file_limit(dir, rs_files, &mut violations);
    }

    violations
}

fn has_ignored_segment(rel: &str) -> bool {
    rel.split('/')
        .any(|seg| IGNORED_PATH_SEGMENTS.contains(&seg))
}

fn check_hybrid_and_prefix_subdirs(
    dir: &str,
    rs_files: &BTreeSet<String>,
    subdirs: &BTreeSet<String>,
    violations: &mut Vec<Violation>,
) {
    for file in rs_files {
        let Some(stem) = file.strip_suffix(".rs") else {
            continue;
        };
        if subdirs.contains(stem) {
            violations.push(Violation::new(
                format!("{dir}/{file}"),
                0,
                format!("{dir}/{file} alongside {dir}/{stem}/"),
                format!(
                    "Hybrid `{file}` alongside sibling `{stem}/` directory is forbidden ([INV:no-flat-dir-clutter]); use `{stem}/mod.rs`"
                ),
            ));
            continue;
        }
        for (idx, ch) in stem.char_indices() {
            if ch == '_' && idx > 0 {
                let prefix = &stem[..idx];
                if subdirs.contains(prefix) {
                    violations.push(Violation::new(
                        format!("{dir}/{file}"),
                        0,
                        format!("{dir}/{file} alongside {dir}/{prefix}/"),
                        format!(
                            "`{file}` sits beside existing `{prefix}/` directory ([INV:no-flat-dir-clutter]); move it inside `{prefix}/`"
                        ),
                    ));
                    break;
                }
            }
        }
    }
}

fn check_prefix_groups(
    dir: &str,
    rs_files: &BTreeSet<String>,
    violations: &mut Vec<Violation>,
) {
    let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for file in rs_files {
        if IGNORED_ENTRY_FILES.contains(&file.as_str()) {
            continue;
        }
        let Some(stem) = file.strip_suffix(".rs") else {
            continue;
        };
        let prefix = stem.split('_').next().unwrap_or("");
        if prefix.is_empty() {
            continue;
        }
        groups.entry(prefix).or_default().push(file.as_str());
    }

    for (prefix, files) in groups {
        if files.len() >= MAX_PREFIX_GROUP_FILES {
            let joined = files.join(", ");
            violations.push(Violation::new(
                dir,
                0,
                joined.clone(),
                format!(
                    "{} flat `{prefix}` siblings ({joined}) in `{dir}` ([INV:no-flat-dir-clutter]); group into `{dir}/{prefix}/`",
                    files.len()
                ),
            ));
        }
    }
}

fn check_dir_file_limit(
    dir: &str,
    rs_files: &BTreeSet<String>,
    violations: &mut Vec<Violation>,
) {
    if rs_files.len() > MAX_RS_FILES_PER_DIR {
        violations.push(Violation::new(
            dir,
            0,
            format!("{} non-generated .rs files (limit {MAX_RS_FILES_PER_DIR})", rs_files.len()),
            format!(
                "Directory `{dir}` has {} non-generated `.rs` files (limit {MAX_RS_FILES_PER_DIR}, [INV:no-flat-dir-clutter]); split into focused subdirectories",
                rs_files.len()
            ),
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::DiskTree;

    use super::scan_dir_clutter;

    struct TempTree {
        root: PathBuf,
    }

    impl TempTree {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "nv-dir-clutter-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("create temp root");
            Self { root }
        }

        fn touch(&self, rel: &str) {
            let path = self.root.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent dirs");
            }
            fs::write(path, "// fixture\n").expect("write fixture file");
        }

        fn mkdir(&self, rel: &str) {
            fs::create_dir_all(self.root.join(rel)).expect("create fixture dir");
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn clean_layout_and_ignored_paths_pass() {
        let tmp = TempTree::new("clean");
        // Clean src/ with 16 non-generated .rs files (exact limit), 2-file prefix pair (< 3),
        // mod/lib/main entrypoints alongside 2 prefixed siblings, plus generated files above 16.
        for name in [
            "lib.rs",
            "lib_a.rs",
            "lib_b.rs",
            "item.rs",
            "item_extra.rs",
            "alpha.rs",
            "beta.rs",
            "gamma.rs",
            "delta.rs",
            "epsilon.rs",
            "zeta.rs",
            "eta.rs",
            "theta.rs",
            "iota.rs",
            "kappa.rs",
            "lambda.rs",
            "extra_1.generated.rs",
            "extra_2.generated.rs",
            "extra_3.generated.rs",
        ] {
            tmp.touch(&format!("packages/demo/src/{name}"));
        }
        tmp.touch("packages/demo/src/nested/mod.rs");
        tmp.touch("packages/demo/src/nested/part.rs");

        // Clean tests/ui/ with 16 shared-prefix compile-fail fixtures + generated files passes
        // (prefix-group rules stay scoped to src/** while the <= 16 file limit covers tests/**).
        for i in 0..16 {
            tmp.touch(&format!("packages/demo/tests/ui/bad_case_{i}.rs"));
        }
        tmp.touch("packages/demo/tests/ui/extra.generated.rs");

        // Ignored directories and non-src/non-tests directories must not trigger.
        for ignored_dir in [
            "packages/demo/target/src",
            "packages/demo/node_modules/src",
            "packages/demo/dist/src",
            "packages/demo/.git/src",
            "packages/demo/benches",
        ] {
            for i in 0..20 {
                tmp.touch(&format!("{ignored_dir}/dup_{i}.rs"));
            }
        }

        let violations = scan_dir_clutter(&DiskTree(tmp.root.clone()));
        assert!(
            violations.is_empty(),
            "expected clean tree to pass, got: {violations:#?}"
        );
    }

    #[test]
    fn flags_hybrid_file_and_sibling_dir() {
        let tmp = TempTree::new("hybrid");
        tmp.touch("packages/demo/src/lib.rs");
        tmp.touch("packages/demo/src/widget.rs");
        tmp.touch("packages/demo/src/widget/render.rs");

        let violations = scan_dir_clutter(&DiskTree(tmp.root.clone()));
        assert_eq!(violations.len(), 1, "expected 1 violation: {violations:#?}");
        assert_eq!(violations[0].path, "packages/demo/src/widget.rs");
        assert!(violations[0].reason.contains("Hybrid `widget.rs`"));
    }

    #[test]
    fn flags_prefix_sibling_alongside_existing_dir() {
        let tmp = TempTree::new("prefix-dir");
        tmp.touch("hosts/shell/src/window/mod.rs");
        tmp.touch("hosts/shell/src/window_events.rs");
        tmp.mkdir("hosts/shell/src/gpu_cache");
        tmp.touch("hosts/shell/src/gpu_cache_stats.rs");

        let violations = scan_dir_clutter(&DiskTree(tmp.root.clone()));
        assert_eq!(violations.len(), 2, "expected 2 violations: {violations:#?}");
        assert!(violations.iter().any(|v| {
            v.path == "hosts/shell/src/window_events.rs" && v.reason.contains("existing `window/`")
        }));
        assert!(violations.iter().any(|v| {
            v.path == "hosts/shell/src/gpu_cache_stats.rs"
                && v.reason.contains("existing `gpu_cache/`")
        }));
    }

    #[test]
    fn flags_three_or_more_flat_prefix_siblings() {
        let tmp = TempTree::new("prefix-group");
        // Variant A: three `<prefix>_*.rs` files.
        tmp.touch("examples/app/src/render_a.rs");
        tmp.touch("examples/app/src/render_b.rs");
        tmp.touch("examples/app/src/render_c.rs");
        // Variant B: `<prefix>.rs` + two `<prefix>_*.rs` files.
        tmp.touch("examples/app/src/ui.rs");
        tmp.touch("examples/app/src/ui_header.rs");
        tmp.touch("examples/app/src/ui_footer.rs");
        // Entrypoint `main.rs` is ignored, so `main_a.rs` + `main_b.rs` = 2 (< 3) passes.
        tmp.touch("examples/app/src/main.rs");
        tmp.touch("examples/app/src/main_a.rs");
        tmp.touch("examples/app/src/main_b.rs");

        let violations = scan_dir_clutter(&DiskTree(tmp.root.clone()));
        assert_eq!(violations.len(), 2, "expected 2 violations: {violations:#?}");
        assert!(violations.iter().any(|v| v.reason.contains("flat `render` siblings")));
        assert!(violations.iter().any(|v| v.reason.contains("flat `ui` siblings")));
    }

    #[test]
    fn flags_more_than_16_non_generated_rs_files() {
        let tmp = TempTree::new("file-limit");
        for name in [
            "a.rs", "b.rs", "c.rs", "d.rs", "e.rs", "f.rs", "g.rs", "h.rs", "i.rs", "j.rs",
            "k.rs", "l.rs", "m.rs", "n.rs", "o.rs", "p.rs", "q.rs",
        ] {
            tmp.touch(&format!("packages/core/src/{name}"));
        }

        let violations = scan_dir_clutter(&DiskTree(tmp.root.clone()));
        assert_eq!(violations.len(), 1, "expected 1 violation: {violations:#?}");
        assert_eq!(violations[0].path, "packages/core/src");
        assert!(violations[0].reason.contains("17 non-generated `.rs` files"));
    }

    #[test]
    fn flags_more_than_16_non_generated_rs_files_in_tests_dirs() {
        let tmp = TempTree::new("tests-file-limit");
        for dir in [
            "packages/core/tests",
            "packages/core/tests/suite",
            "hosts/shell/tests/ui",
        ] {
            for i in 0..17 {
                tmp.touch(&format!("{dir}/case_{i}.rs"));
            }
        }
        // Exactly 16 non-generated + 2 generated files in a tests dir must pass.
        for i in 0..16 {
            tmp.touch(&format!("examples/app/tests/suite/ok_{i}.rs"));
        }
        tmp.touch("examples/app/tests/suite/gen_a.generated.rs");
        tmp.touch("examples/app/tests/suite/gen_b.generated.rs");

        let violations = scan_dir_clutter(&DiskTree(tmp.root.clone()));
        assert_eq!(violations.len(), 3, "expected 3 violations: {violations:#?}");
        for expected_dir in [
            "packages/core/tests",
            "packages/core/tests/suite",
            "hosts/shell/tests/ui",
        ] {
            assert!(
                violations.iter().any(|v| {
                    v.path == expected_dir && v.reason.contains("17 non-generated `.rs` files")
                }),
                "missing violation for {expected_dir}: {violations:#?}"
            );
        }
    }
}
