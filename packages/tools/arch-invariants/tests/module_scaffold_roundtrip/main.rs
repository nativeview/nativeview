//! `[INV:module-scaffold-roundtrip]`: `nv new module` output passes every repository guard out of
//! the box. The default test lays both module shapes (a table module with Rust leaves, and a
//! Direct-FFI module with every leaf) over the working tree ([`RepoIndex::overlaid`], package graph
//! included) and runs every registered guard ([`REPO_GUARDS`]) on it, so a new guard covers
//! scaffold output without touching this file; the `#[ignore]`d test (full `check-all`, Linux CI)
//! compiles, lints and runs the generated crates and runs `nv codegen abi` on them. Nothing
//! touches the real tree.

mod host_leaves;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Instant;

use nativeview_arch_invariants::guards::{run_repo_guards, GuardInputs, REPO_GUARDS};
use nativeview_arch_invariants::rust_modules::RustFileKind;
use nativeview_arch_invariants::{repo_index, repo_root, RepoIndex};
use nativeview_xtask::policy_registry::POLICIES;
use nativeview_arch_invariants::scene_facts_guard;
use nativeview_scaffold::{plan_module, plan_scene_fact, FactShape, Leaf, ModulePlan, ModuleRequest, SceneFactRequest};

/// The four shapes: a table module rendered by Rust leaves, a component module, a Direct-FFI
/// module with every leaf, and a spec-only Direct-FFI module (`direct_spec = true, leaves = []`,
/// `src/spec.rs` + per-crate `build.rs` calling `emit_spec_bindings()`).
fn probe_plans() -> Vec<ModulePlan> {
    let requests = [
        ModuleRequest::new("scaffold-probe-table", "Scaffold probe of a table module", vec![Leaf::Web, Leaf::Skia, Leaf::Tui], false),
        ModuleRequest::new("scaffold-probe-component", "Scaffold probe of a component module", vec![Leaf::Web, Leaf::Skia, Leaf::Tui], false)
            .with_component(true),
        ModuleRequest::new("scaffold-probe-direct", "Scaffold probe of a Direct-FFI module", Leaf::ALL.to_vec(), true),
        ModuleRequest::new("scaffold-probe-spec-only", "Scaffold probe of a spec-only Direct-FFI module", vec![], true),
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

fn module_files(plan: &ModulePlan) -> impl Iterator<Item = &nativeview_scaffold::PlannedFile> {
    plan.files.iter().filter(|f| !f.edits_existing)
}

fn guard_inputs() -> GuardInputs<'static> {
    GuardInputs { policies: POLICIES }
}

fn rendered((guard, v): &(&str, nativeview_arch_invariants::Violation)) -> String {
    format!("{guard}: {}:{}: {} [{}]", v.path, v.line, v.reason, v.snippet)
}

/// A violation's identity across trees: guard, path and message, never the line (an overlay
/// that shifts lines must not turn a known violation into a new one).
fn identity((guard, v): &(&str, nativeview_arch_invariants::Violation)) -> (String, String, String) {
    ((*guard).to_owned(), v.path.clone(), v.reason.clone())
}

/// Violations the live tree already has (each also fails its own invariant test): the overlay is
/// judged only on what it adds.
fn live_violations() -> &'static BTreeSet<(String, String, String)> {
    static LIVE: OnceLock<BTreeSet<(String, String, String)>> = OnceLock::new();
    LIVE.get_or_init(|| run_repo_guards(repo_index(), &guard_inputs()).iter().map(identity).collect())
}

/// The working tree with `files` laid over it.
fn overlay(name: &str, files: impl IntoIterator<Item = (String, String)>) -> RepoIndex {
    repo_index().overlaid(files, &probe_dir(&format!("overlay-{name}")))
}

fn plan_overlay(plan: &ModulePlan, name: &str) -> RepoIndex {
    overlay(name, plan.files.iter().map(|f| (f.rel.clone(), f.content.clone())))
}

/// What every registered guard reports on `idx` beyond the live tree.
fn added_violations(idx: &RepoIndex) -> Vec<String> {
    // Warm the shared content-addressed caches once on the live tree before running overlay passes
    // so parallel tests reuse warm caches instead of redoing cold parses concurrently.
    let live = live_violations();
    run_repo_guards(idx, &guard_inputs())
        .iter()
        .filter(|v| !live.contains(&identity(v)))
        .map(rendered)
        .collect()
}

/// The scaffold's own promises no repository guard states: it writes only inside its module,
/// renders every template, ships only parseable Rust and TOML, reaches every Rust file from a crate
/// root with the production / test split rustc compiles, and gives every crate an allocation guard.
fn scaffold_violations(plan: &ModulePlan, idx: &RepoIndex) -> Vec<String> {
    let mut v = Vec::new();
    let module = format!("packages/modules/{}", plan.name.kebab);
    let files: Vec<_> = module_files(plan).collect();
    for f in &files {
        if !f.rel.starts_with(&module) {
            v.push(format!("{}: written outside {module}", f.rel));
        }
        if f.content.contains("{{") {
            v.push(format!("{}: unrendered template syntax", f.rel));
        }
        if f.rel.ends_with(".rs")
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
    let kinds = idx.rust_file_kinds();
    for f in files.iter().filter(|f| f.rel.ends_with(".rs")) {
        if kinds.kind(&f.rel) == RustFileKind::Unreached {
            v.push(format!("{}: no crate root reaches it", f.rel));
        }
        if (f.rel.contains("/src/") || f.rel.ends_with("/build.rs")) != idx.is_production_source(&f.rel) {
            v.push(format!("{}: production iff under src/ or a build script", f.rel));
        }
    }
    for manifest in files.iter().filter(|f| f.rel.ends_with("/Cargo.toml")) {
        let crate_rel = manifest.rel.trim_end_matches("/Cargo.toml");
        let tests = format!("{crate_rel}/tests/");
        if !files.iter().any(|f| f.rel.starts_with(&tests) && f.content.contains("nativeview_test_support::install_counting_allocator!()")) {
            v.push(format!("{crate_rel}: no nativeview_test_support::install_counting_allocator!() guard"));
        }
    }
    v
}

/// Enforces [INV:module-scaffold-roundtrip]: both module shapes `nv new module` renders, laid over
/// the working tree, add no violation to any registered repository guard and keep the scaffold's
/// own promises; the shared-file edits keep the workspace sorted, and `--spec direct` declares its
/// Swift target.
#[test]
fn scaffolded_modules_pass_every_repository_guard() {
    let start = Instant::now();
    for plan in probe_plans() {
        let idx = plan_overlay(&plan, &plan.name.kebab);
        let crates = plan.crate_names();
        let in_graph = idx.graph.workspace().iter().filter(|p| crates.iter().any(|c| c == p.name())).count();
        assert_eq!(in_graph, crates.len(), "[INV:module-scaffold-roundtrip] the overlay package graph holds every probe crate");
        let mut violations = scaffold_violations(&plan, &idx);
        violations.extend(added_violations(&idx));
        assert!(violations.is_empty(), "[INV:module-scaffold-roundtrip] {}:\n  {}", plan.name.kebab, violations.join("\n  "));

        let manifest = plan.files.iter().find(|f| f.rel == "Cargo.toml").expect("root Cargo.toml edit");
        let root: toml::Table = manifest.content.parse().expect("edited root Cargo.toml parses");
        let members: Vec<&str> = root["workspace"]["members"].as_array().expect("members").iter().filter_map(|m| m.as_str()).collect();
        let modules: Vec<&str> = members.iter().copied().filter(|m| m.starts_with("packages/modules/")).collect();
        assert!(modules.windows(2).all(|w| w[0] < w[1]), "[INV:module-scaffold-roundtrip] module members must stay sorted: {modules:?}");
        let deps = root["workspace"]["dependencies"].as_table().expect("workspace dependencies");
        for name in &crates {
            let path = deps.get(name).and_then(|d| d.get("path")?.as_str());
            assert!(path.is_some(), "[INV:module-scaffold-roundtrip] {name} is no workspace path dependency");
            let path = path.unwrap_or_default();
            assert!(members.contains(&path), "[INV:module-scaffold-roundtrip] {name} ({path}) is no workspace member");
        }
        let progress_file = plan.files.iter().find(|f| f.rel == "docs/progress.json").expect("docs/progress.json edit");
        let progress = nativeview_progress_schema::parse_progress_json(&progress_file.content).expect("edited docs/progress.json parses");
        assert!(
            progress.areas.modules.windows(2).all(|w| w[0].id < w[1].id),
            "[INV:module-scaffold-roundtrip] docs/progress.json modules must stay sorted"
        );
        let entry = progress
            .areas
            .modules
            .iter()
            .find(|m| m.id == plan.name.kebab)
            .expect("[INV:module-scaffold-roundtrip] no docs/progress.json entry");
        assert_eq!(entry.level, nativeview_progress_schema::Level::L0);
        assert_eq!(entry.direct_spec, plan.request.direct_spec);

        let module_toml: toml::Table = plan.files.iter().find(|f| f.rel == format!("packages/modules/{}/Cargo.toml", plan.name.kebab)).expect("root crate").content.parse().expect("toml");
        let nv_meta = module_toml.get("package").and_then(|p| p.get("metadata")?.get("nativeview"));
        let swift_target = nv_meta.and_then(|n| n.get("swift_target")?.as_str());
        let expected = plan.request.direct_spec.then(|| format!("NativeView{}Apple", plan.name.pascal));
        assert_eq!(swift_target, expected.as_deref(), "[INV:module-scaffold-roundtrip] [package.metadata.nativeview] swift_target");
        if plan.request.has_table() {
            let tables: Vec<&str> = nv_meta
                .and_then(|n| n.get("tables")?.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
                .unwrap_or_default();
            assert_eq!(tables, vec![plan.name.pascal.as_str()], "[INV:module-scaffold-roundtrip] [package.metadata.nativeview] tables");
            let codegen_file = plan
                .files
                .iter()
                .find(|f| f.rel == "packages/tools/abi-codegen/Cargo.toml")
                .expect("abi-codegen Cargo.toml edit");
            let codegen_toml: toml::Table =
                codegen_file.content.parse().expect("edited abi-codegen Cargo.toml parses");
            let codegen_deps = codegen_toml["dependencies"].as_table().expect("abi-codegen dependencies");
            let root_pkg = format!("nativeview-{}", plan.name.kebab);
            assert!(
                codegen_deps.contains_key(&root_pkg),
                "[INV:module-scaffold-roundtrip] abi-codegen/Cargo.toml missing {root_pkg}"
            );
        }
        if plan.request.component {
            let opt = nv_meta
                .and_then(|n| n.get("component")?.get("optional")?.as_bool());
            assert_eq!(opt, Some(true), "[INV:module-scaffold-roundtrip] [package.metadata.nativeview.component] optional");
            let lib_rs = plan
                .files
                .iter()
                .find(|f| f.rel == format!("packages/modules/{}/src/lib.rs", plan.name.kebab))
                .expect("component src/lib.rs");
            assert!(
                lib_rs.content.contains("priority = 100)]"),
                "[INV:module-scaffold-roundtrip] --component must set #[nv_table(priority = 100)] in {}",
                lib_rs.rel
            );
            let ws = probe_dir(&format!("catalog-{}", plan.name.kebab));
            for f in module_files(&plan) {
                let p = ws.join(&f.rel);
                fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
                fs::write(p, &f.content).expect("write");
            }
            let catalog = nativeview_codegen::discover_module_catalog_in(&[ws.as_path(), &repo_root()])
                .expect("[INV:module-scaffold-roundtrip] discover catalog with scaffolded --component");
            let cmake = nativeview_codegen::generate_cmake_module_catalog(&catalog)
                .expect("[INV:module-scaffold-roundtrip] emit catalog with scaffolded --component");
            assert!(
                cmake.content.contains(&plan.name.snake),
                "[INV:module-scaffold-roundtrip] generated CMake catalog missing scaffolded component `{}`",
                plan.name.snake
            );
        }
        if plan.request.direct_spec && plan.request.leaves.is_empty() {
            let rels: Vec<&str> = module_files(&plan).map(|f| f.rel.as_str()).collect();
            let spec = format!("packages/modules/{}/src/spec.rs", plan.name.kebab);
            assert!(rels.contains(&spec.as_str()), "[INV:module-scaffold-roundtrip] spec-only probe missing {spec}");
            let build_rs = plan
                .files
                .iter()
                .find(|f| f.rel == format!("packages/modules/{}/build.rs", plan.name.kebab))
                .expect("[INV:module-scaffold-roundtrip] spec-only probe must emit per-crate build.rs");
            assert!(
                build_rs.content.contains("emit_spec_bindings"),
                "[INV:module-scaffold-roundtrip] spec-only build.rs must call emit_spec_bindings():\n{}",
                build_rs.content
            );
        }
    }
    eprintln!("[INV:module-scaffold-roundtrip] {} guards on all {} shapes: {:.2?}", REPO_GUARDS.len(), probe_plans().len(), start.elapsed());
}

/// Enforces [INV:module-scaffold-roundtrip] and [INV:scene-facts-registered] for
/// `nv new scene-fact`: both shapes, laid over the working tree, add no violation to any registered
/// guard (the scene-fact guard among them: one registry entry, one publisher arm), every edited or
/// created Rust file parses, the derivation stub is production code reached from `nativeview-layout`, and
/// a taken or malformed name is refused.
#[test]
fn scaffolded_scene_facts_pass_every_repository_guard() {
    let root = repo_root();
    for (name, shape) in [("scaffold_probe_root", FactShape::Scalar), ("scaffold_probe_kinds", FactShape::PerNode { max: 3 })] {
        let request = SceneFactRequest { name: name.into(), shape, doc: "Scaffold probe fact.".into() };
        let plan = plan_scene_fact(&root, &request).expect("[INV:scene-facts-registered] plan");
        let idx = overlay(name, plan.files.iter().map(|f| (f.rel.clone(), f.content.clone())));
        let mut violations = added_violations(&idx);
        for f in plan.files.iter().filter(|f| f.rel.ends_with(".rs")) {
            if let Err(e) = syn::parse_file(&f.content) {
                violations.push(format!("{}: does not parse: {e}", f.rel));
            }
        }
        if matches!(shape, FactShape::PerNode { .. }) {
            // A per-node fact is derived into the publisher's zero-filled, full-capacity buffer:
            // never an empty or short column (`scene_facts_published.rs` reads every fact back).
            let publisher = &plan.files.iter().find(|f| f.rel == scene_facts_guard::PUBLISHER).expect("publisher").content;
            for needle in [format!("FactSource::Derived(fill_{name})"), format!("fn fill_{name}("), "out.resize(capacity, 0);".into()] {
                if !publisher.contains(&needle) {
                    violations.push(format!("per-node publisher lacks `{needle}`"));
                }
            }
        }
        let stub = plan.files.iter().find(|f| !f.edits_existing).expect("derivation stub");
        if idx.rust_file_kinds().kind(&stub.rel) == RustFileKind::Unreached || !idx.is_production_source(&stub.rel) {
            violations.push(format!("{}: not production code reached from nativeview-layout", stub.rel));
        }
        let registry = idx.parse_rust(scene_facts_guard::REGISTRY).expect("overlaid registry");
        let entries = scene_facts_guard::registry_entries(&registry.ast).expect("entries");
        if entries.last().map(|e| (e.variant.as_str(), e.name.as_str())) != Some((plan.variant.as_str(), name)) {
            violations.push(format!("the registry does not end with {}: {entries:?}", plan.variant));
        }
        assert!(violations.is_empty(), "[INV:scene-facts-registered] {name}:\n  {}", violations.join("\n  "));
    }
    let taken = SceneFactRequest { name: "close_target".into(), shape: FactShape::Scalar, doc: "Taken.".into() };
    assert!(plan_scene_fact(&root, &taken).is_err(), "[INV:scene-facts-registered] a registered name is refused");
    for bad in ["CloseTarget", "_x", "x__y", "9x", ""] {
        let request = SceneFactRequest { name: bad.into(), shape: FactShape::Scalar, doc: "Bad.".into() };
        assert!(plan_scene_fact(&root, &request).is_err(), "`{bad}` is no snake_case fact name");
    }
}

/// [INV:scene-facts-registered] mutation: a scaffolded fact whose publisher arm is dropped fails the
/// scene-fact guard on the overlay.
#[test]
fn overlay_guards_catch_an_unpublished_scene_fact() {
    let request = SceneFactRequest { name: "scaffold_probe_lost".into(), shape: FactShape::Scalar, doc: "Lost.".into() };
    let plan = plan_scene_fact(&repo_root(), &request).expect("plan");
    let files = plan.files.iter().map(|f| {
        let content = if f.rel == scene_facts_guard::PUBLISHER {
            f.content.lines().filter(|l| !l.contains("ScaffoldProbeLost")).collect::<Vec<_>>().join("\n")
        } else {
            f.content.clone()
        };
        (f.rel.clone(), content)
    });
    let v = added_violations(&overlay("lost", files));
    assert!(
        v.iter().any(|x| x.starts_with("scene::facts_guard::check_scene_facts_registered") && x.contains("ScaffoldProbeLost")),
        "scene-fact guard: {v:#?}"
    );
}

/// [INV:module-scaffold-roundtrip] mutation: the registry really sees the overlay. A scaffold whose
/// README shrinks, whose library outgrows the production size limit, and whose crate loses its
/// benchmark fails the README, file-size and benchmark guards (the last one through the overlay's
/// package graph).
#[test]
fn overlay_guards_catch_a_broken_scaffold() {
    let plan = probe_plans().remove(0);
    let module = format!("packages/modules/{}", plan.name.kebab);
    let lib = format!("{module}/src/lib.rs");
    let oversized: String = (0..=nativeview_arch_invariants::hygiene::MAX_PROD_LINES).map(|i| format!("pub fn f{i}() {{}}\n")).collect();
    let files = plan
        .files
        .iter()
        .filter(|f| !f.rel.starts_with(&format!("{module}/benches/")) && f.rel != "docs/progress.json")
        .map(|f| {
            let content = match f.rel.as_str() {
                r if r == format!("{module}/README.md") => "# Too short\n".to_string(),
                r if r == lib => format!("{}{oversized}", f.content),
                r if r == format!("{module}/Cargo.toml") => f.content.split("[[bench]]").next().unwrap_or_default().to_string(),
                _ => f.content.clone(),
            };
            (f.rel.clone(), content)
        });
    let v = added_violations(&overlay("broken", files));
    let caught = |guard: &str, path: &str| v.iter().any(|x| x.starts_with(guard) && x.contains(path));
    assert!(caught("hygiene::check_crate_readmes_and_doctest_hooks", &format!("{module}/README.md")), "README guard: {v:#?}");
    assert!(caught("hygiene::check_production_file_sizes", &lib), "file-size guard: {v:#?}");
    assert!(caught("hygiene::bench::check_crate_benchmarks_and_alloc_guards", &format!("{module}/Cargo.toml")), "benchmark guard: {v:#?}");
    assert!(caught("guards::progress::check_progress_ssot_synced", "docs/progress.json"), "progress guard: {v:#?}");
}

/// `[INV:module-scaffold-roundtrip]` + `[INV:progress-ssot-synced]`: scaffolding a previously
/// deferred module removes it from `deferred_modules` so every repo guard stays green, and
/// corrupting `docs/progress-history.jsonl` is caught by `progress_guard`.
#[test]
fn scaffold_reintroducing_deferred_module_passes_and_corrupted_history_fails() {
    let root = repo_root();
    let probe_root = probe_dir("reintroduce-deferred-root");
    for rel in [
        "Cargo.toml",
        "packages/tools/abi-codegen/Cargo.toml",
        "packages/tools/cli/Cargo.toml",
        "docs/content/modules/_meta.toml",
        "docs/progress-history.jsonl",
    ] {
        let dst = probe_root.join(rel);
        fs::create_dir_all(dst.parent().expect("parent")).expect("mkdir");
        fs::copy(root.join(rel), &dst).expect("copy config file");
    }
    fs::create_dir_all(probe_root.join("packages/backends")).expect("mkdir backends");
    fs::create_dir_all(probe_root.join("packages/modules")).expect("mkdir modules");

    let mut base_doc = nativeview_progress_schema::parse_progress_json(
        &fs::read_to_string(root.join("docs/progress.json")).expect("read progress.json"),
    )
    .expect("parse progress.json");
    base_doc.deferred_modules.push(nativeview_progress_schema::DeferredModule {
        id: "scaffold-probe-deferred".into(),
        reason: "Synthetic deferred module probe for [INV:module-scaffold-roundtrip].".into(),
    });
    base_doc.canonicalize();
    fs::write(
        probe_root.join("docs/progress.json"),
        base_doc.to_canonical_json_pretty().expect("serialize progress.json"),
    )
    .expect("write probe progress.json");

    let req = ModuleRequest::new(
        "scaffold-probe-deferred",
        "Re-introduced deferred module probe",
        vec![Leaf::Web],
        false,
    );
    let plan = plan_module(&probe_root, &req).expect("plan synthetic deferred module");
    let progress_file = plan
        .files
        .iter()
        .find(|f| f.rel == "docs/progress.json")
        .expect("docs/progress.json edit");
    let doc = nativeview_progress_schema::parse_progress_json(&progress_file.content).expect("parse");
    assert!(
        !doc.deferred_modules.iter().any(|d| d.id == "scaffold-probe-deferred"),
        "scaffolding a deferred module must drop it from deferred_modules"
    );
    let idx = plan_overlay(&plan, "reintroduce-deferred");
    let violations = added_violations(&idx);
    assert!(
        violations.is_empty(),
        "re-introducing deferred module must pass every guard:\n  {}",
        violations.join("\n  ")
    );

    let bad_hist_idx = overlay(
        "corrupted-progress-history",
        [(
            "docs/progress-history.jsonl".to_owned(),
            "{\"date\":\"2026-+1-+2\",\"bogus\":true}\n".to_owned(),
        )],
    );
    let hist_v = added_violations(&bad_hist_idx);
    assert!(
        hist_v.iter().any(|x| {
            x.starts_with("guards::progress::check_progress_ssot_synced")
                && x.contains("docs/progress-history.jsonl")
        }),
        "corrupted progress-history.jsonl must be caught: {hist_v:#?}"
    );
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
/// tests, benches in test mode), and `nv codegen abi` discovers the Direct-FFI spec from its
/// `[package.metadata.nativeview]` without any registration edit and stays `--check`-clean.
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
        if plan.request.direct_spec || plan.request.component {
            for check in [false, true] {
                let mut cmd = Command::new(env!("CARGO"));
                cmd.current_dir(&root).args(["run", "--locked", "--offline", "-q", "-p", "nativeview-xtask", "--", "codegen", "abi", "--out"]).arg(&ws);
                if check {
                    cmd.arg("--check");
                }
                run(&format!("{} codegen abi{}", plan.name.kebab, if check { " --check" } else { "" }), &mut cmd);
            }
            if plan.request.direct_spec {
                let swift = ws.join(format!(
                    "packages/modules/{}/apple/Sources/NativeView{p}Apple/{p}HybridSpec.generated.swift",
                    plan.name.kebab,
                    p = plan.name.pascal
                ));
                assert!(swift.is_file(), "[INV:module-scaffold-roundtrip] codegen did not discover the scaffolded spec: no {}", swift.display());
                host_leaves::verify_host_leaves(&root, &ws, &plan);
            }
            if plan.request.component {
                let catalog_path = ws.join(nativeview_codegen::CMAKE_CATALOG_PATH);
                let catalog_txt = fs::read_to_string(&catalog_path)
                    .expect("[INV:module-scaffold-roundtrip] codegen did not emit NvModuleCatalog.generated.cmake");
                assert!(
                    catalog_txt.contains(&plan.name.snake),
                    "[INV:module-scaffold-roundtrip] codegen catalog missing scaffolded component `{}`",
                    plan.name.snake
                );
            }
        }
    }
}
