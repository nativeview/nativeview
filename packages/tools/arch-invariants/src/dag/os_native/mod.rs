//! Guards that EVERY OS-native capability module under `packages/modules/*` keeps its `native`
//! OS core feature strictly opt-in:
//! - Dynamically discovers every root module crate under `packages/modules/<cap>/` whose
//!   `build.rs` compiles an OS-native core (calls `nativeview_module_build::compile_*_core`, or uses
//!   `cc::Build` alongside `src/spec.rs`, excluding pure C++ algorithm/layout crates like
//!   `layout-yoga`).
//! - Each discovered module declares `native` and does NOT enable it in `default`.
//! - Each discovered module's `build.rs` reads `CARGO_FEATURE_NATIVE` via `env::var_os`/`env::var`
//!   and emits `cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE` (checked via `syn`, not comments).
//! - Approved native desktop host shells (`hosts/skia-shell`) enable `<mod>/native` across every
//!   native target triple (`TARGET_TRIPLES_NATIVE`) for every discovered OS-native module they
//!   depend on. Modules in `UNPROVEN_OS_NATIVE_MODULES` are the reverse: hosts must leave them off.
//! - No workspace crate outside `ALLOWED_OS_NATIVE_CONSUMERS` enables `<mod>/native` under any
//!   feature (`StandardFeatures::All`, target or host) across `TARGET_TRIPLES_ALL`.
//! - Every standalone example app under `packages/modules/*/example/Cargo.toml` never enables
//!   `native` on any discovered OS-native module in `[dependencies]`, `[target.*.dependencies]`,
//!   or `[features]` (parsed via `toml::Table`).

use std::collections::{BTreeMap, BTreeSet};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::{DependencyDirection, PackageGraph, PackageMetadata};
use guppy::platform::PlatformSpec;
use guppy::PackageId;

mod inspect;

pub use inspect::{
    check_os_native_build_script, check_os_native_example_manifest,
    is_os_native_module_build_script,
};
use crate::dag::{
    platform_spec, rel_manifest, workspace_rel_dir, TARGET_TRIPLES_ALL, TARGET_TRIPLES_NATIVE,
};
use crate::{RepoIndex, Violation};

const ALLOWED_OS_NATIVE_CONSUMERS: &[&str] = &["hosts/skia-shell"];
/// Modules whose native core has not run on its operating system yet, so no host may ship it.
/// Remove the entry once it has; the host then has to enable `<mod>/native`.
const UNPROVEN_OS_NATIVE_MODULES: &[&str] = &["packages/modules/http"];
const MIN_EXPECTED_OS_NATIVE_MODULES: usize = 9;
const MIN_EXPECTED_MODULE_EXAMPLES: usize = 3;

fn cargo_set_enables_native(cargo_set: &CargoSet<'_>, mod_id: &PackageId) -> bool {
    let target_hit = cargo_set
        .target_features()
        .features_for(mod_id)
        .ok()
        .flatten()
        .is_some_and(|feats| feats.named_features().any(|f| f == "native"));
    if target_hit {
        return true;
    }
    cargo_set
        .host_features()
        .features_for(mod_id)
        .ok()
        .flatten()
        .is_some_and(|feats| feats.named_features().any(|f| f == "native"))
}

fn resolve_cargo_set<'g>(
    graph: &'g PackageGraph,
    root_id: &PackageId,
    std_features: StandardFeatures,
    target: &PlatformSpec,
    host: &PlatformSpec,
) -> Option<CargoSet<'g>> {
    let fg = graph.feature_graph();
    let root_set = graph.resolve_ids([root_id]).ok()?;
    let initials = root_set.to_feature_set(std_features);
    let features_only = fg.resolve_none();
    let mut opts = CargoOptions::new();
    opts.set_include_dev(false)
        .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
        .set_target_platform(target.clone())
        .set_host_platform(host.clone());
    CargoSet::new(initials, features_only, &opts).ok()
}

/// Validates workspace feature-graph isolation for EVERY OS-native capability module plus each
/// module's `build.rs` and every standalone `packages/modules/*/example/Cargo.toml`.
pub fn check_os_native_features_opt_in(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    // 1. Dynamically discover every OS-native root module crate under `packages/modules/<cap>/`.
    let mut os_modules: Vec<(PackageMetadata<'_>, String, String)> = Vec::new();
    for pkg in idx.graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        if !dir.starts_with("packages/modules/") || dir.matches('/').count() != 2 {
            continue;
        }
        let build_rel = format!("{dir}/build.rs");
        let Some(build_rs) = idx.read_text(&build_rel) else {
            continue;
        };
        let has_spec_rs = idx.is_file(&format!("{dir}/src/spec.rs"));
        if is_os_native_module_build_script(&build_rs, has_spec_rs) {
            os_modules.push((pkg, dir, build_rs));
        }
    }
    os_modules.sort_by(|a, b| a.1.cmp(&b.1));

    if os_modules.len() < MIN_EXPECTED_OS_NATIVE_MODULES {
        violations.push(Violation::new(
            "packages/modules",
            1,
            format!("discovered {} OS-native modules", os_modules.len()),
            format!(
                "vacuous pass guard: expected at least {MIN_EXPECTED_OS_NATIVE_MODULES} OS-native capability modules under `packages/modules/*`"
            ),
        ));
        return violations;
    }

    for unproven in UNPROVEN_OS_NATIVE_MODULES {
        if !os_modules.iter().any(|(_, dir, _)| dir == unproven) {
            violations.push(Violation::new(
                *unproven,
                1,
                "UNPROVEN_OS_NATIVE_MODULES",
                format!("stale entry: `{unproven}` is not an OS-native capability module"),
            ));
        }
    }
    let unproven_ids: BTreeSet<&PackageId> = os_modules
        .iter()
        .filter(|(_, dir, _)| UNPROVEN_OS_NATIVE_MODULES.contains(&dir.as_str()))
        .map(|(pkg, _, _)| pkg.id())
        .collect();

    let mut os_mod_names = BTreeSet::new();
    let mut os_mod_by_cap = BTreeMap::new();
    for (pkg, dir, _) in &os_modules {
        os_mod_names.insert(pkg.name().to_string());
        if let Some(cap) = dir.strip_prefix("packages/modules/") {
            os_mod_by_cap.insert(cap.to_string(), pkg.name().to_string());
        }
    }

    let host_linux = platform_spec("x86_64-unknown-linux-gnu");
    let target_specs_all: Vec<PlatformSpec> = TARGET_TRIPLES_ALL
        .iter()
        .map(|&t| platform_spec(t))
        .collect();
    let target_specs_native: Vec<PlatformSpec> = TARGET_TRIPLES_NATIVE
        .iter()
        .map(|&t| platform_spec(t))
        .collect();

    // Map each workspace dependent crate to all OS-native modules it transitively reaches so
    // `CargoSet::new` runs once per `(dependent, triple)` instead of once per `(dependent, module, triple)`.
    let mut mods_by_dependent: BTreeMap<&PackageId, Vec<&PackageMetadata<'_>>> = BTreeMap::new();

    for (mod_pkg, dir, build_rs) in &os_modules {
        let mod_name = mod_pkg.name();
        let build_rel = format!("{dir}/build.rs");
        violations.extend(check_os_native_build_script(&build_rel, build_rs));

        if !mod_pkg.named_features().any(|f| f == "native") {
            violations.push(Violation::new(
                rel_manifest(mod_pkg),
                1,
                "[features]",
                format!(
                    "`{mod_name}` must declare an opt-in `native` feature so pure-spec app dylibs do not compile/link native OS cores"
                ),
            ));
            continue;
        }

        let default_enables_native = target_specs_all.iter().any(|target| {
            resolve_cargo_set(
                &idx.graph,
                mod_pkg.id(),
                StandardFeatures::Default,
                target,
                &host_linux,
            )
            .is_some_and(|cs| cargo_set_enables_native(&cs, mod_pkg.id()))
        });
        if default_enables_native {
            violations.push(Violation::new(
                rel_manifest(mod_pkg),
                1,
                "default -> native",
                format!(
                    "`{mod_name}` default features must NOT enable `native` (causes duplicate ObjC class warnings when app dylibs load inside `nativeview-skia-shell`)"
                ),
            ));
        }

        if let Ok(q) = idx.graph.query_reverse([mod_pkg.id()]) {
            for dep_id in q.resolve().package_ids(DependencyDirection::Reverse) {
                if dep_id != mod_pkg.id() {
                    mods_by_dependent.entry(dep_id).or_default().push(mod_pkg);
                }
            }
        }
    }

    let mut saw_allowed_host = false;
    let mut allowed_host_checked_mods = 0usize;

    for pkg in idx.graph.workspace().iter() {
        let Some(pkg_dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        let is_allowed = ALLOWED_OS_NATIVE_CONSUMERS.contains(&pkg_dir.as_str());
        if is_allowed {
            saw_allowed_host = true;
        }
        let Some(reached_mods) = mods_by_dependent.get(pkg.id()) else {
            continue;
        };

        if is_allowed {
            allowed_host_checked_mods += reached_mods.len();
            let cargo_sets: Vec<Option<CargoSet<'_>>> = target_specs_native
                .iter()
                .map(|target| {
                    resolve_cargo_set(
                        &idx.graph,
                        pkg.id(),
                        StandardFeatures::Default,
                        target,
                        &host_linux,
                    )
                })
                .collect();
            for mod_pkg in reached_mods {
                let mod_name = mod_pkg.name();
                let enables = |cs: &Option<CargoSet<'_>>| {
                    cs.as_ref()
                        .is_some_and(|set| cargo_set_enables_native(set, mod_pkg.id()))
                };
                if unproven_ids.contains(mod_pkg.id()) {
                    if cargo_sets.iter().any(enables) {
                        violations.push(Violation::new(
                            rel_manifest(&pkg),
                            1,
                            format!("{mod_name}/native"),
                            format!(
                                "native desktop host `{}` ({pkg_dir}) must NOT enable `{mod_name}/native`: it is listed in `UNPROVEN_OS_NATIVE_MODULES` because it has not run on its operating system yet",
                                pkg.name()
                            ),
                        ));
                    }
                } else if !cargo_sets.iter().all(enables) {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        format!("{mod_name}/native"),
                        format!(
                            "native desktop host `{}` ({pkg_dir}) depends on `{mod_name}` and must enable `{mod_name}/native` across every native target triple",
                            pkg.name()
                        ),
                    ));
                }
            }
        } else {
            let cargo_sets: Vec<Option<CargoSet<'_>>> = target_specs_all
                .iter()
                .map(|target| {
                    resolve_cargo_set(
                        &idx.graph,
                        pkg.id(),
                        StandardFeatures::All,
                        target,
                        &host_linux,
                    )
                })
                .collect();
            for mod_pkg in reached_mods {
                let mod_name = mod_pkg.name();
                let any_enabled = cargo_sets.iter().any(|cs| {
                    cs.as_ref()
                        .is_some_and(|set| cargo_set_enables_native(set, mod_pkg.id()))
                });
                if any_enabled {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        format!("{} -> {mod_name}/native", pkg.name()),
                        format!(
                            "pure-spec crate `{}` ({pkg_dir}) must NOT enable `{mod_name}/native` in normal or optional dependencies (prevents duplicate ObjC runtime classes in dlopen'd app dylibs)",
                            pkg.name()
                        ),
                    ));
                }
            }
        }
    }

    if !saw_allowed_host || allowed_host_checked_mods < MIN_EXPECTED_OS_NATIVE_MODULES {
        violations.push(Violation::new(
            "hosts/skia-shell/Cargo.toml",
            1,
            format!("checked {allowed_host_checked_mods} OS-native modules in hosts/skia-shell"),
            format!(
                "vacuous pass guard: `hosts/skia-shell` must be present and depend on at least {MIN_EXPECTED_OS_NATIVE_MODULES} OS-native capability modules"
            ),
        ));
    }

    // 2. Dynamically discover and validate every standalone `packages/modules/*/example/Cargo.toml`.
    let mut checked_examples = 0usize;
    for cap in idx.dirs_in("packages/modules") {
        let example_rel = format!("packages/modules/{cap}/example/Cargo.toml");
        if !idx.is_file(&example_rel) {
            continue;
        }
        checked_examples += 1;
        let example_toml = idx.read_text(&example_rel).unwrap_or_default();
        let required_self = os_mod_by_cap.get(&cap).map(String::as_str);
        violations.extend(check_os_native_example_manifest(
            &example_rel,
            &example_toml,
            &os_mod_names,
            required_self,
        ));
    }
    if checked_examples < MIN_EXPECTED_MODULE_EXAMPLES {
        violations.push(Violation::new(
            "packages/modules",
            1,
            format!("checked {checked_examples} module examples"),
            format!(
                "vacuous pass guard: expected at least {MIN_EXPECTED_MODULE_EXAMPLES} standalone `packages/modules/*/example/Cargo.toml` manifests"
            ),
        ));
    }

    violations
}
