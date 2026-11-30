//! `[INV:module-scaffold-roundtrip]`: `nve new module` output passes every repository guard out of
//! the box. The default test renders both module shapes (a table module with Rust leaves, and a
//! Direct-FFI module with every leaf) into `target/tmp/scaffold-probe/` and checks them
//! structurally in about a second; the `#[ignore]`d test (full `check-all`) compiles, lints and
//! runs the generated crates and runs `nve codegen abi` on them. Nothing touches the real tree.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use nve_arch_invariants::bench::check_bench_not_stub;
use nve_arch_invariants::hygiene::{crate_readme_and_doctest_hook, detect_personal_endpoint_or_path};
use nve_arch_invariants::placement::backend_tree::scan_backend_tree;
use nve_arch_invariants::placement::capability_names::scan_backend_name_hits;
use nve_arch_invariants::placement::host_policy::{family_matches, POLICY_FAMILIES};
use nve_arch_invariants::placement::identifier_words;
use nve_arch_invariants::placement::policy_constants::constant_hits;
use nve_cli::policy_registry::POLICIES;
use nve_arch_invariants::rust_modules::{conventional_roots, RustFileKind, RustFileKinds};
use nve_arch_invariants::source_files::{code_ext, is_production_source, unknown_ext};
use nve_arch_invariants::source_lexer::{strip_path, Strip};
use nve_arch_invariants::{repo_index, repo_root};
use nve_scaffold::{plan_module, Leaf, ModulePlan, ModuleRequest};

const MAX_LINES: usize = 650;

/// The two shapes: a table module rendered by Rust leaves, and a Direct-FFI module with every leaf.
fn probe_plans() -> Vec<ModulePlan> {
    let requests = [
        ModuleRequest::new("scaffold-probe-table", "Scaffold probe of a table module", vec![Leaf::Web, Leaf::Skia], false),
        ModuleRequest::new("scaffold-probe-direct", "Scaffold probe of a Direct-FFI module", Leaf::ALL.to_vec(), true),
    ];
    requests
        .iter()
        .map(|r| plan_module(&repo_root(), r).map_err(|e| format!("[INV:module-scaffold-roundtrip] plan {}: {e}", r.cap)).expect("probe plan"))
        .collect()
}

/// A fresh directory under Cargo's per-target scratch space (`target/tmp/`).
fn probe_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("scaffold-probe").join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create probe dir");
    dir
}

fn module_files(plan: &ModulePlan) -> impl Iterator<Item = &nve_scaffold::PlannedFile> {
    plan.files.iter().filter(|f| !f.edits_existing)
}

/// Every structural guard a new module meets, on one plan. Returns the violations.
fn structural_violations(plan: &ModulePlan) -> Vec<String> {
    let mut v = Vec::new();
    let module = format!("packages/modules/{}", plan.name.kebab);
    let files: Vec<_> = module_files(plan).collect();
    let rels: BTreeSet<&str> = files.iter().map(|f| f.rel.as_str()).collect();

    for f in &files {
        if !f.rel.starts_with(&module) {
            v.push(format!("{}: written outside {module}", f.rel));
        }
        let lines = f.content.lines().count();
        if lines > MAX_LINES {
            v.push(format!("{}: {lines} lines > {MAX_LINES}", f.rel));
        }
        if f.content.contains("{{") {
            v.push(format!("{}: unrendered template syntax", f.rel));
        }
        if f.rel.contains(".generated.") {
            v.push(format!("{}: scaffolds must never write generated files", f.rel));
        }
        if let Some(ext) = unknown_ext(&f.rel) {
            v.push(format!("{}: extension `{ext}` is neither code nor a reviewed non-code kind", f.rel));
        }
        for (i, line) in f.content.lines().enumerate() {
            if let Some(why) = detect_personal_endpoint_or_path(line, false) {
                v.push(format!("{}:{}: {why}", f.rel, i + 1));
            }
        }
        if f.rel.ends_with(".nve.rs") {
            match nve_codegen::parse_hybrid_rust_spec(&f.content) {
                Ok(spec) => {
                    use nve_codegen::HybridTarget as T;
                    let all = [T::Rust, T::Cpp, T::Swift, T::Kotlin, T::Dart, T::TypeScript];
                    if let Err(e) = nve_codegen::generate_hybrid_all(&spec, &all) {
                        v.push(format!("{}: codegen rejects the spec: {e}", f.rel));
                    }
                }
                Err(e) => v.push(format!("{}: spec does not parse: {e}", f.rel)),
            }
        } else if f.rel.ends_with(".rs")
            && let Err(e) = syn::parse_file(&f.content)
        {
            v.push(format!("{}: does not parse: {e}", f.rel));
        }
        if f.rel.ends_with(".toml")
            && let Err(e) = f.content.parse::<toml::Table>()
        {
            v.push(format!("{}: invalid TOML: {e}", f.rel));
        }
    }

    // Module trees: every Rust file is reached from a crate root (no dead or hidden files), and
    // the production / test split is the one rustc compiles.
    let manifests: Vec<&str> = rels.iter().copied().filter(|r| r.ends_with("/Cargo.toml")).collect();
    let roots: Vec<_> = manifests
        .iter()
        .flat_map(|m| conventional_roots(m.trim_end_matches("/Cargo.toml"), rels.iter().copied()))
        .collect();
    let dir = probe_dir(&format!("structure-{}", plan.name.kebab));
    plan.write(&dir).expect("write probe module");
    let kinds = RustFileKinds::build(&dir, &roots);
    for rel in rels.iter().filter(|r| r.ends_with(".rs") && !r.ends_with(".nve.rs")) {
        if kinds.kind(rel) == RustFileKind::Unreached {
            v.push(format!("{rel}: no crate root reaches it"));
        }
        if (rel.contains("/src/") || rel.ends_with("/build.rs")) != is_production_source(&kinds, rel) {
            v.push(format!("{rel}: production iff under src/ or a build script"));
        }
    }

    // Per crate: README + doctest hook, a real benchmark target, and an allocation guard.
    for manifest in &manifests {
        let crate_rel = manifest.trim_end_matches("/Cargo.toml");
        let (readme, doctest) = crate_readme_and_doctest_hook(&dir, &dir.join(crate_rel), |r| fs::read_to_string(dir.join(r)).ok());
        v.extend(readme.into_iter().chain(doctest).map(|x| format!("{}: {}", x.path, x.reason)));
        let toml: toml::Table = files.iter().find(|f| f.rel == *manifest).and_then(|f| f.content.parse().ok()).unwrap_or_default();
        let bench_names: Vec<&str> =
            toml.get("bench").and_then(|b| b.as_array()).into_iter().flatten().filter_map(|b| b.get("name")?.as_str()).collect();
        if bench_names.is_empty() {
            v.push(format!("{manifest}: no [[bench]] target"));
        }
        for name in bench_names {
            let bench = format!("{crate_rel}/benches/{name}.rs");
            match files.iter().find(|f| f.rel == bench) {
                None => v.push(format!("{manifest}: bench `{name}` has no {bench}")),
                Some(f) => v.extend(check_bench_not_stub(&f.content).map(|why| format!("{bench}: {why}"))),
            }
        }
        let has_alloc_guard = files
            .iter()
            .any(|f| f.rel.starts_with(&format!("{crate_rel}/tests/")) && f.content.contains("nve_test_support::install_counting_allocator!()"));
        if !has_alloc_guard {
            v.push(format!("{crate_rel}: no nve_test_support::install_counting_allocator!() guard"));
        }
    }

    // Placement: the generated host-language sources copy no shared policy, and the name extends
    // the backend capability ban without hitting existing backend code.
    let sources: Vec<(String, String)> = files
        .iter()
        .filter(|f| code_ext(&f.rel).is_some() && is_production_source(&kinds, &f.rel))
        .filter_map(|f| Some((f.rel.clone(), strip_path(&f.rel, &f.content, Strip::CommentsAndStrings)?)))
        .collect();
    for ((family, rel), _) in family_matches(POLICY_FAMILIES, &sources) {
        v.push(format!("{rel}: hand copy of the `{family}` policy family"));
    }
    for (rel, text) in sources.iter().filter(|(r, _)| !r.ends_with(".rs")) {
        for (name, line) in constant_hits(POLICIES, text) {
            v.push(format!("{rel}:{line}: suspected copy of policy constant `{name}`"));
        }
    }
    let root = repo_root();
    let probe_tokens = vec![identifier_words(&plan.name.kebab)];
    for hit in scan_backend_name_hits(&root, &scan_backend_tree(&root, repo_index().rust_file_kinds()), &probe_tokens) {
        v.push(format!("{}: backend name `{}` would hold the new capability token", hit.path, hit.name));
    }
    v
}

/// Enforces [INV:module-scaffold-roundtrip]: both module shapes `nve new module` renders pass the
/// structural guards (parse, size, README/doctest, bench, alloc guard, module tree, placement),
/// the shared-file edits keep the workspace sorted, and `--spec direct` declares its Swift target.
#[test]
fn scaffolded_modules_pass_every_structural_guard() {
    let start = Instant::now();
    for plan in probe_plans() {
        let violations = structural_violations(&plan);
        assert!(violations.is_empty(), "[INV:module-scaffold-roundtrip] {}:\n  {}", plan.name.kebab, violations.join("\n  "));

        let manifest = plan.files.iter().find(|f| f.rel == "Cargo.toml").expect("root Cargo.toml edit");
        let root: toml::Table = manifest.content.parse().expect("edited root Cargo.toml parses");
        let members: Vec<&str> = root["workspace"]["members"].as_array().expect("members").iter().filter_map(|m| m.as_str()).collect();
        let modules: Vec<&str> = members.iter().copied().filter(|m| m.starts_with("packages/modules/")).collect();
        assert!(modules.windows(2).all(|w| w[0] < w[1]), "[INV:module-scaffold-roundtrip] module members must stay sorted: {modules:?}");
        let deps = root["workspace"]["dependencies"].as_table().expect("workspace dependencies");
        for name in plan.crate_names() {
            let path = deps.get(&name).and_then(|d| d.get("path")?.as_str());
            assert!(path.is_some(), "[INV:module-scaffold-roundtrip] {name} is no workspace path dependency");
            let path = path.unwrap_or_default();
            assert!(members.contains(&path), "[INV:module-scaffold-roundtrip] {name} ({path}) is no workspace member");
        }
        let audit = plan.files.iter().find(|f| f.rel == "docs/quality-audit.md").expect("quality-audit edit");
        assert!(audit.content.contains(&format!("| `packages/modules/{}`", plan.name.kebab)), "[INV:module-scaffold-roundtrip] no quality-audit row");

        let module_toml: toml::Table = plan.files.iter().find(|f| f.rel == format!("packages/modules/{}/Cargo.toml", plan.name.kebab)).expect("root crate").content.parse().expect("toml");
        let swift_target = module_toml.get("package").and_then(|p| p.get("metadata")?.get("nve")?.get("swift_target")?.as_str());
        let expected = plan.request.direct_spec.then(|| format!("Nve{}Apple", plan.name.pascal));
        assert_eq!(swift_target, expected.as_deref(), "[INV:module-scaffold-roundtrip] [package.metadata.nve] swift_target");
    }
    eprintln!("[INV:module-scaffold-roundtrip] structural roundtrip: {:.2?}", start.elapsed());
}

/// A workspace holding only the probe crates, whose `workspace.dependencies` point at the real
/// crates: the shared target directory then reuses every real crate's build.
fn probe_workspace(plan: &ModulePlan) -> PathBuf {
    let root = repo_root();
    let ws = probe_dir(&format!("ws-{}", plan.name.kebab));
    for f in module_files(plan) {
        let path = ws.join(&f.rel);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, &f.content).expect("write probe file");
    }
    let mut manifest: toml::Table = fs::read_to_string(root.join("Cargo.toml")).expect("root Cargo.toml").parse().expect("toml");
    let workspace = manifest["workspace"].as_table_mut().expect("[workspace]");
    let members: Vec<toml::Value> = module_files(plan)
        .filter_map(|f| f.rel.strip_suffix("/Cargo.toml").map(|d| toml::Value::String(d.to_string())))
        .collect();
    workspace.insert("members".into(), toml::Value::Array(members));
    let absolutize = |table: &mut toml::Table| {
        for (_, dep) in table.iter_mut() {
            if let Some(toml::Value::String(p)) = dep.as_table_mut().and_then(|d| d.get_mut("path")) {
                *p = root.join(p.as_str()).display().to_string();
            }
        }
    };
    absolutize(workspace["dependencies"].as_table_mut().expect("deps"));
    // The `[patch]`ed crates (Dioxus) are outside the probe crates' graph.
    manifest.remove("patch");
    let deps = manifest["workspace"]["dependencies"].as_table_mut().expect("deps");
    for f in module_files(plan).filter(|f| f.rel.ends_with("/Cargo.toml")) {
        let package: toml::Table = f.content.parse().expect("toml");
        let name = package["package"]["name"].as_str().expect("name").to_string();
        let mut dep = toml::Table::new();
        dep.insert("path".into(), toml::Value::String(f.rel.trim_end_matches("/Cargo.toml").to_string()));
        deps.insert(name, toml::Value::Table(dep));
    }
    fs::write(ws.join("Cargo.toml"), toml::to_string(&manifest).expect("serialize")).expect("write ws manifest");
    fs::copy(root.join("Cargo.lock"), ws.join("Cargo.lock")).expect("copy Cargo.lock");
    ws
}

fn run(what: &str, cmd: &mut Command) {
    let start = Instant::now();
    let status = cmd.env("RUSTC_WRAPPER", "").env("CARGO_INCREMENTAL", "0").status().map_err(|e| format!("{what}: {e}")).expect("spawn cargo");
    assert!(status.success(), "[INV:module-scaffold-roundtrip] {what} failed ({status})");
    eprintln!("[INV:module-scaffold-roundtrip] {what}: {:.1?}", start.elapsed());
}

/// Enforces [INV:module-scaffold-roundtrip] end to end (full `check-all`): the generated crates
/// pass Clippy `-D warnings` on all targets and their tests (zero-alloc guard, registration smoke
/// tests, benches in test mode), and `nve codegen abi` discovers the Direct-FFI spec from its
/// `[package.metadata.nve]` without any registration edit and stays `--check`-clean.
#[test]
#[ignore = "compiles the probe crates (minutes); run by full check-all"]
fn scaffolded_modules_build_lint_test_and_codegen() {
    let root = repo_root();
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    for plan in probe_plans() {
        let ws = probe_workspace(&plan);
        let packages: Vec<String> = plan.crate_names().into_iter().flat_map(|c| ["-p".to_string(), c]).collect();
        let cargo = |args: &[&str]| {
            let mut cmd = Command::new(env!("CARGO"));
            cmd.current_dir(&ws).env("CARGO_TARGET_DIR", &target).args(args).args(&packages);
            cmd
        };
        run(&format!("{} clippy", plan.name.kebab), cargo(&["clippy", "--offline", "--all-targets"]).args(["--", "-D", "warnings"]));
        run(&format!("{} test", plan.name.kebab), &mut cargo(&["test", "--offline", "--all-targets"]));
        if plan.request.direct_spec {
            for check in [false, true] {
                let mut cmd = Command::new(env!("CARGO"));
                cmd.current_dir(&root).args(["run", "--locked", "--offline", "-q", "-p", "nve-cli", "--", "codegen", "abi", "--out"]).arg(&ws);
                if check {
                    cmd.arg("--check");
                }
                run(&format!("{} codegen abi{}", plan.name.kebab, if check { " --check" } else { "" }), &mut cmd);
            }
            let swift = ws.join(format!(
                "packages/modules/{}/apple/Sources/Nve{p}Apple/{p}HybridSpec.generated.swift",
                plan.name.kebab,
                p = plan.name.pascal
            ));
            assert!(swift.is_file(), "[INV:module-scaffold-roundtrip] codegen did not discover the scaffolded spec: no {}", swift.display());
        }
    }
}
