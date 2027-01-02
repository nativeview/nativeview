//! Per-crate benchmark (`[[bench]]`) and heap-allocation guard coverage: every guarded crate
//! installs the one shared `nativeview_test_support::CountingAlloc`, and no other counting allocator
//! exists.

use std::collections::BTreeMap;

use guppy::graph::{BuildTargetId, BuildTargetKind};
use syn::visit::{self, Visit};

use crate::ast_layout::file_contains_ident;
use crate::{RepoIndex, Violation};

fn ast_file_calls_black_box(ast: &syn::File) -> bool {
    struct BlackBoxCallScan(bool);
    impl<'ast> Visit<'ast> for BlackBoxCallScan {
        fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
            if let syn::Expr::Path(ep) = &*node.func
                && ep.path.segments.last().is_some_and(|s| s.ident == "black_box")
            {
                self.0 = true;
            }
            visit::visit_expr_call(self, node);
        }
    }
    let mut scan = BlackBoxCallScan(false);
    scan.visit_file(ast);
    scan.0
}

fn file_has_runner(src: &str) -> bool {
    file_contains_ident(src, "criterion_main")
        || file_contains_ident(src, "criterion_group")
        || file_contains_ident(src, "Criterion")
        || file_contains_ident(src, "divan")
        || (file_contains_ident(src, "Instant") && file_contains_ident(src, "now"))
}

pub fn check_bench_group_not_stub(files: &[(&str, &str)]) -> Option<String> {
    let mut parsed = Vec::with_capacity(files.len());
    for &(path, src) in files {
        match syn::parse_file(src) {
            Ok(ast) => parsed.push((src, ast)),
            Err(err) => return Some(format!("Failed to parse benchmark file `{path}`: {err}")),
        }
    }
    let has_runner = parsed.iter().any(|(src, _)| file_has_runner(src));
    let has_black_box = parsed.iter().any(|(_, ast)| ast_file_calls_black_box(ast));
    match (has_runner, has_black_box) {
        (false, _) => Some("Benchmark stub detected: missing real benchmark runner".to_string()),
        (true, false) => Some(
            "Benchmark missing `black_box(...)` call: LLVM may optimize measured work away"
                .to_string(),
        ),
        (true, true) => None,
    }
}

pub fn check_bench_not_stub(src: &str) -> Option<String> {
    check_bench_group_not_stub(&[("<inline>", src)])
}

pub fn check_existing_benchmarks_not_stubs(idx: &RepoIndex) -> Vec<Violation> {
    let mut grouped: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for rel in idx.rs_files_under("packages") {
        let Some(pos) = rel.find("/benches/") else {
            continue;
        };
        let after = &rel[pos + "/benches/".len()..];
        let key = if let Some((dir, _)) = after.split_once('/') {
            format!("{}/benches/{dir}/main.rs", &rel[..pos])
        } else {
            rel.clone()
        };
        if let Some(src) = idx.read_text(&rel) {
            grouped.entry(key).or_default().push((rel, src));
        }
    }
    assert!(!grouped.is_empty(), "expected benchmark targets under packages/**/benches/");
    grouped
        .iter()
        .filter_map(|(target, files)| {
            let refs: Vec<(&str, &str)> = files
                .iter()
                .map(|(p, s)| (p.as_str(), s.as_str()))
                .collect();
            check_bench_group_not_stub(&refs)
                .map(|reason| Violation::new(target, 1, target, reason))
        })
        .collect()
}

/// The only file that may implement `GlobalAlloc`.
pub const COUNTING_ALLOC_HOME: &str = "packages/tools/test-support/src/alloc.rs";

/// `impl GlobalAlloc for ..` anywhere but [`COUNTING_ALLOC_HOME`], and `#[global_allocator]` in a
/// test or bench file (which must use `nativeview_test_support::install_counting_allocator!()`).
/// Production allocators (e.g. the web shell's `talc`) stay allowed.
/// Lines of `impl GlobalAlloc for ..` and of `#[global_allocator]` statics in `src`.
pub fn allocator_items(src: &str) -> Option<(Vec<usize>, Vec<usize>)> {
    #[derive(Default)]
    struct Scan {
        impls: Vec<usize>,
        installs: Vec<usize>,
    }
    impl<'ast> Visit<'ast> for Scan {
        fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
            if let Some((_, path, _)) = &node.trait_
                && path.segments.last().is_some_and(|s| s.ident == "GlobalAlloc")
            {
                self.impls.push(node.impl_token.span.start().line);
            }
            visit::visit_item_impl(self, node);
        }
        fn visit_item_static(&mut self, node: &'ast syn::ItemStatic) {
            if node.attrs.iter().any(|a| a.path().is_ident("global_allocator")) {
                self.installs.push(node.static_token.span.start().line);
            }
            visit::visit_item_static(self, node);
        }
    }
    let mut scan = Scan::default();
    scan.visit_file(&syn::parse_file(src).ok()?);
    Some((scan.impls, scan.installs))
}

/// `impl GlobalAlloc for ..` anywhere but [`COUNTING_ALLOC_HOME`], and `#[global_allocator]` in a
/// test or bench file (which must use `nativeview_test_support::install_counting_allocator!()`).
/// Production allocators (e.g. the web shell's `talc`) stay allowed.
pub fn check_single_counting_allocator(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in ["packages", "hosts", "examples"].into_iter().flat_map(|root| idx.rs_files_under(root)) {
        if rel == COUNTING_ALLOC_HOME {
            continue;
        }
        let Some(src) = idx.read_text_arc(&rel) else {
            continue;
        };
        if !src.contains("GlobalAlloc") && !src.contains("global_allocator") {
            continue;
        }
        let Some((impls, installs)) = allocator_items(&src) else {
            continue;
        };
        for line in impls {
            violations.push(Violation::new(&rel, line, "impl GlobalAlloc", "a second GlobalAlloc impl: use nativeview_test_support::install_counting_allocator!() and its measure_* helpers"));
        }
        if idx.is_test_tooling(&rel) {
            for line in installs {
                violations.push(Violation::new(&rel, line, "#[global_allocator]", "test and bench binaries install the shared allocator via nativeview_test_support::install_counting_allocator!()"));
            }
        }
    }
    violations
}

pub struct BenchAllocReport {
    pub active_nodestore: Vec<Violation>,
    pub core_backend_benches: Vec<Violation>,
    pub all_crate_benches: Vec<Violation>,
    pub alloc_guards: Vec<Violation>,
}

/// Publishable crates whose `CountingAlloc`-backed benchmarks live in `packages/tools/bench/benches/`
/// so the publishable crate stays free of `nativeview-test-support` in its `[[bench]]` targets.
const CENTRALIZED_CRATE_BENCHES: &[(&str, &str)] = &[
    ("packages/framework/http-wasip2", "packages/tools/bench/benches/http_wasip2.rs"),
    ("packages/modules/shader/skia", "packages/tools/bench/benches/skia/shader.rs"),
    ("packages/tools/cli", "packages/tools/bench/benches/live_edits.rs"),
];

pub fn check_crate_benchmarks_and_alloc_guards(idx: &RepoIndex) -> BenchAllocReport {
    let mut report = BenchAllocReport {
        active_nodestore: Vec::new(),
        core_backend_benches: Vec::new(),
        all_crate_benches: Vec::new(),
        alloc_guards: Vec::new(),
    };

    for pkg in idx.graph.workspace().iter() {
        let Some(dir) = pkg.source().workspace_path().map(|p| p.as_str().replace('\\', "/")) else {
            continue;
        };
        // A library with no `rlib` output (a cdylib re-export leaf such as `libnv_runtime`) cannot be
        // linked by a benchmark: its benchmarks live in the crate it re-exports.
        let linkable = pkg.build_target(&BuildTargetId::Library).is_none_or(|lib| {
            !matches!(lib.kind(), BuildTargetKind::LibraryOrExample(types)
                if types.iter().all(|t| t == "cdylib" || t == "staticlib"))
        });
        if pkg.is_proc_macro()
            || !linkable
            || dir == "packages/tools/bench"
            || dir == "packages/tools/arch-invariants"
            || dir == "packages/nativeview"
        {
            continue;
        }
        let is_core_or_backend =
            dir.starts_with("packages/core/") || dir.starts_with("packages/backends/");
        let in_bench_scope = is_core_or_backend
            || dir.starts_with("packages/framework/")
            || dir.starts_with("packages/modules/")
            || dir == "packages/tools/cli";
        let in_alloc_scope = is_core_or_backend || dir.starts_with("packages/framework/");
        if !in_bench_scope {
            continue;
        }
        let manifest = format!("{dir}/Cargo.toml");

        let has_bench_target = pkg
            .build_targets()
            .any(|t| matches!(t.id(), BuildTargetId::Benchmark(_)));
        let has_bench_file = idx.rs_files_under(&format!("{dir}/benches")).iter().any(|rel| {
            idx.read_text(rel)
                .is_some_and(|src| check_bench_not_stub(&src).is_none())
        });
        let has_centralized_bench = CENTRALIZED_CRATE_BENCHES
            .iter()
            .filter(|&&(crate_dir, _)| crate_dir == dir)
            .any(|&(_, bench_rel)| {
                idx.read_text(bench_rel)
                    .is_some_and(|src| check_bench_not_stub(&src).is_none())
            });
        if !(has_bench_target || has_bench_file || has_centralized_bench) {
            let v = Violation::new(
                &manifest,
                1,
                &dir,
                "Crate must ship at least one real colocated benchmark (`[[bench]]` or non-stub `benches/*.rs`)",
            );
            if matches!(
                dir.as_str(),
                "packages/core/store" | "packages/core/layout" | "packages/core/runtime"
            ) {
                report.active_nodestore.push(v.clone());
            }
            if is_core_or_backend {
                report.core_backend_benches.push(v.clone());
            }
            report.all_crate_benches.push(v);
        }

        if in_alloc_scope {
            let has_alloc = ["tests", "benches"].iter().any(|sub| {
                idx.rs_files_under(&format!("{dir}/{sub}")).iter().any(|rel| {
                    idx.read_text(rel)
                        .is_some_and(|src| file_contains_ident(&src, "install_counting_allocator"))
                })
            });
            if !has_alloc {
                let v = Violation::new(
                    &manifest,
                    1,
                    &dir,
                    "Crate under packages/{core,backends,framework}/* must ship an allocation guard (`nativeview_test_support::install_counting_allocator!()`)",
                );
                if matches!(
                    dir.as_str(),
                    "packages/core/store"
                        | "packages/core/layout"
                        | "packages/core/runtime"
                        | "packages/backends/headless"
                ) {
                    report.active_nodestore.push(v.clone());
                }
                report.alloc_guards.push(v);
            }
        }
    }
    report
}

#[cfg(test)]
mod single_allocator_tests {
    use super::allocator_items;

    #[test]
    fn finds_impls_and_installs_but_not_mentions() {
        let src = "// impl GlobalAlloc for Fake\nconst S: &str = \"#[global_allocator]\";\nstruct A;\nmod m {\n    unsafe impl std::alloc::GlobalAlloc for super::A {}\n}\n#[global_allocator]\nstatic G: A = A;\n";
        assert_eq!(allocator_items(src), Some((vec![5], vec![8])));
        assert_eq!(allocator_items("nativeview_test_support::install_counting_allocator!();"), Some((vec![], vec![])));
        assert_eq!(allocator_items("fn ("), None);
    }
}
