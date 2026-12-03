//! Guards that `nve-camera`'s `native` OS camera core feature remains strictly opt-in:
//! - `nve-camera` declares `native` and does NOT enable it in `default`.
//! - No workspace crate outside approved native desktop host shells (`hosts/skia-shell`) enables
//!   `nve-camera/native` in its non-dev default feature graph.
//! - `packages/modules/camera/build.rs` gates native C/ObjC compilation on `CARGO_FEATURE_NATIVE`.
//! - Standalone pure-spec app `packages/modules/camera/example/Cargo.toml` does not enable
//!   `nve-camera/native`.

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::PackageGraph;
use guppy::PackageId;

use crate::dag::{platform_spec, rel_manifest, workspace_rel_dir, TARGET_TRIPLES_ALL};
use crate::{RepoIndex, Violation};

const ALLOWED_CAMERA_NATIVE_CONSUMERS: &[&str] = &["hosts/skia-shell"];

fn enables_camera_native(
    graph: &PackageGraph,
    root_id: &PackageId,
    camera_id: &PackageId,
) -> bool {
    let fg = graph.feature_graph();
    let Ok(root_set) = graph.resolve_ids([root_id]) else {
        return false;
    };
    let initials = root_set.to_feature_set(StandardFeatures::Default);
    let features_only = fg.resolve_none();
    let host_linux = platform_spec("x86_64-unknown-linux-gnu");

    for &triple in TARGET_TRIPLES_ALL {
        let target = platform_spec(triple);
        let mut opts = CargoOptions::new();
        opts.set_include_dev(false)
            .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
            .set_target_platform(target)
            .set_host_platform(host_linux.clone());
        let Ok(cargo_set) = CargoSet::new(initials.clone(), features_only.clone(), &opts) else {
            continue;
        };
        if let Ok(Some(feats)) = cargo_set.target_features().features_for(camera_id)
            && feats.named_features().any(|f| f == "native")
        {
            return true;
        }
    }
    false
}

/// Validates workspace feature-graph isolation for `nve-camera/native` plus `build.rs` and
/// standalone `packages/modules/camera/example/Cargo.toml` opt-in discipline.
pub fn check_camera_native_feature_opt_in(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    let Some(camera_pkg) = idx
        .graph
        .workspace()
        .iter()
        .find(|pkg| pkg.name() == "nve-camera")
    else {
        violations.push(Violation::new(
            "packages/modules/camera/Cargo.toml",
            1,
            "nve-camera",
            "vacuous pass guard: workspace crate `nve-camera` not found",
        ));
        return violations;
    };

    if !camera_pkg.named_features().any(|f| f == "native") {
        violations.push(Violation::new(
            rel_manifest(&camera_pkg),
            1,
            "[features]",
            "`nve-camera` must declare an opt-in `native` feature so pure-spec app dylibs do not compile/link native OS camera cores",
        ));
        return violations;
    }

    if enables_camera_native(&idx.graph, camera_pkg.id(), camera_pkg.id()) {
        violations.push(Violation::new(
            rel_manifest(&camera_pkg),
            1,
            "default -> native",
            "`nve-camera` default features must NOT enable `native` (causes duplicate ObjC class warnings when app dylibs load inside `nve-skia-shell`)",
        ));
    }

    let mut saw_allowed_host = false;
    for pkg in idx.graph.workspace().iter() {
        if pkg.id() == camera_pkg.id() {
            continue;
        }
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        let is_allowed = ALLOWED_CAMERA_NATIVE_CONSUMERS.contains(&dir.as_str());
        let enabled = enables_camera_native(&idx.graph, pkg.id(), camera_pkg.id());
        if is_allowed {
            saw_allowed_host = true;
            if !enabled {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    "nve-camera/native",
                    format!(
                        "native desktop host `{}` ({dir}) must enable `nve-camera` feature `native`",
                        pkg.name()
                    ),
                ));
            }
        } else if enabled {
            violations.push(Violation::new(
                rel_manifest(&pkg),
                1,
                format!("{} -> nve-camera/native", pkg.name()),
                format!(
                    "pure-spec crate `{}` ({dir}) must NOT enable `nve-camera/native` in normal default dependencies (prevents duplicate ObjC runtime classes in dlopen'd app dylibs)",
                    pkg.name()
                ),
            ));
        }
    }

    if !saw_allowed_host {
        violations.push(Violation::new(
            "hosts/skia-shell/Cargo.toml",
            1,
            "nve-skia-shell",
            "vacuous pass guard: `hosts/skia-shell` not found in workspace graph",
        ));
    }

    let build_rel = "packages/modules/camera/build.rs";
    let example_rel = "packages/modules/camera/example/Cargo.toml";
    let build_rs = idx.read_text(build_rel).unwrap_or_default();
    let example_toml = idx.read_text(example_rel).unwrap_or_default();
    violations.extend(check_camera_native_manifest_and_build(
        build_rel,
        &build_rs,
        example_rel,
        &example_toml,
    ));

    violations
}

/// Pure text check for `packages/modules/camera/build.rs` and standalone
/// `packages/modules/camera/example/Cargo.toml` (unit-testable with synthetic fixtures).
pub fn check_camera_native_manifest_and_build(
    build_rel: &str,
    build_rs: &str,
    example_rel: &str,
    example_toml: &str,
) -> Vec<Violation> {
    let mut violations = Vec::new();

    if !build_rs.contains("CARGO_FEATURE_NATIVE") {
        violations.push(Violation::new(
            build_rel,
            1,
            "CARGO_FEATURE_NATIVE",
            "`packages/modules/camera/build.rs` must gate native OS camera core compilation on `CARGO_FEATURE_NATIVE`",
        ));
    }
    if !build_rs.contains("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE") {
        violations.push(Violation::new(
            build_rel,
            1,
            "cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE",
            "`packages/modules/camera/build.rs` must emit `cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE`",
        ));
    }

    if example_toml.trim().is_empty() {
        violations.push(Violation::new(
            example_rel,
            1,
            "nve-camera",
            format!("vacuous pass guard: `{example_rel}` is missing or empty"),
        ));
        return violations;
    }

    let mut saw_nve_camera_dep = false;
    let mut in_nve_camera_table = false;
    for (idx, raw_line) in example_toml.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_nve_camera_table = line.ends_with(".nve-camera]");
            if in_nve_camera_table {
                saw_nve_camera_dep = true;
            }
            continue;
        }
        if line.starts_with("nve-camera")
            && line["nve-camera".len()..]
                .trim_start()
                .starts_with('=')
        {
            saw_nve_camera_dep = true;
            if line.contains("\"native\"") {
                violations.push(Violation::new(
                    example_rel,
                    idx + 1,
                    line,
                    "pure-spec app crate `packages/modules/camera/example` must NOT enable `nve-camera` feature `native`",
                ));
            }
        } else if (in_nve_camera_table && line.contains("\"native\""))
            || line.contains("nve-camera/native")
        {
            violations.push(Violation::new(
                example_rel,
                idx + 1,
                line,
                "pure-spec app crate `packages/modules/camera/example` must NOT enable `nve-camera/native`",
            ));
        }
    }

    if !saw_nve_camera_dep {
        violations.push(Violation::new(
            example_rel,
            1,
            "nve-camera",
            format!("vacuous pass guard: `{example_rel}` does not declare a `nve-camera` dependency"),
        ));
    }

    violations
}
