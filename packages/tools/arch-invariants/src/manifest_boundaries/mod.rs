//! Multi-language `[INV:module-and-host-boundaries]` guard (strict mode since M3b-5).
//!
//! Scans manifests across Cargo (`Cargo.toml`), SwiftPM (`Package.swift`), CocoaPods
//! (`*.podspec`), Gradle (`build.gradle`, `build.gradle.kts`, `settings.gradle`,
//! `settings.gradle.kts`), Dart/Flutter (`pubspec.yaml`), and CMake (`CMakeLists.txt` + `*.cmake`)
//! to enforce three architectural boundaries:
//!
//! 1. **No `packages/**` -> `hosts/**`** dependency/path references in any language
//!    ([`baseline::PACKAGES_TO_HOSTS_BASELINE`] permanently locked empty).
//! 2. **No `packages/backends/**` -> `packages/modules/**`** dependency/path references in any
//!    language, allowing only the remaining M4-4 transitional `PRIVATE` `nv::svg_cxx` /
//!    `nv::canvas_cxx` CMake links in [`baseline::TRANSITIONAL_BACKEND_MODULE_DEPS`].
//! 3. **No SDK/library targets in `hosts/**`** outside approved thin shells
//!    ([`baseline::HOST_SDK_TARGETS_BASELINE`] permanently locked empty).
//!
//! All baseline and allowlist tables are registered as shrink-only in
//! [`crate::placement::growth::RATCHET_TABLES`], and any retired baseline row whose violation is
//! gone fails immediately as stale.

pub mod baseline;
pub mod cmake;
pub mod gradle;
pub mod packs;
pub mod parsers;
pub mod test_settings;

use std::collections::BTreeSet;

use crate::dag::APPROVED_HOST_CARGO_TOMLS;
use crate::placement::why_violations;
use crate::{RepoIndex, Violation};

use baseline::{
    BoundaryBaselineRow, APPROVED_HOST_CMAKE_TARGETS, APPROVED_HOST_KIT_TARGETS,
    HOST_SDK_TARGETS_BASELINE, PACKAGES_TO_HOSTS_BASELINE, TRANSITIONAL_ALLOWED_TARGETS,
    TRANSITIONAL_BACKEND_MODULE_DEPS,
};
use cmake::{
    extract_cmake_backend_module_refs, extract_cmake_declared_module_targets,
    extract_cmake_host_library_targets, extract_cmake_path_refs,
};
use gradle::{
    extract_gradle_library_targets, extract_gradle_refs, extract_gradle_root_project_name,
};
use parsers::{
    extract_cargo_path_refs, extract_podspec_path_refs, extract_pubspec_library_target,
    extract_pubspec_path_refs, extract_swift_library_targets, extract_swift_path_refs, ManifestRef,
};

/// Manifest filenames scanned across `hosts/**` and `packages/**` (in addition to `*.cmake` and
/// `*.podspec`).
pub const MANIFEST_FILENAMES: &[&str] = &[
    "Cargo.toml",
    "Package.swift",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "CMakeLists.txt",
    "pubspec.yaml",
];

fn basename(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

fn is_cmake_manifest(rel: &str) -> bool {
    basename(rel) == "CMakeLists.txt" || rel.ends_with(".cmake")
}

fn is_gradle_build(rel: &str) -> bool {
    matches!(basename(rel), "build.gradle" | "build.gradle.kts")
}

fn is_gradle_settings(rel: &str) -> bool {
    matches!(basename(rel), "settings.gradle" | "settings.gradle.kts")
}

fn is_scanned_manifest(rel: &str) -> bool {
    if rel.starts_with("cxx/cmake/") && rel.ends_with(".cmake") {
        return true;
    }
    (rel.starts_with("hosts/") || rel.starts_with("packages/"))
        && (MANIFEST_FILENAMES.contains(&basename(rel))
            || rel.ends_with(".cmake")
            || rel.ends_with(".podspec"))
}

struct ModuleCatalog {
    gradle_artifacts: BTreeSet<String>,
    module_caps: BTreeSet<String>,
    cmake_targets: BTreeSet<String>,
}

fn discover_module_catalog(files: &[String], read: &impl Fn(&str) -> Option<String>) -> ModuleCatalog {
    let mut gradle_artifacts = BTreeSet::new();
    let mut module_caps = BTreeSet::new();
    let mut cmake_targets = BTreeSet::new();

    for rel in files {
        let Some(after) = rel.strip_prefix("packages/modules/") else {
            continue;
        };
        if let Some(cap) = after.split('/').next().filter(|s| !s.is_empty())
            && module_caps.insert(cap.to_string())
        {
            gradle_artifacts.insert(format!("nativeview-{cap}-android"));
            gradle_artifacts.insert(format!("nativeview-module-{cap}-android"));
            gradle_artifacts.insert(format!("nativeview-{cap}"));
        }
        if is_gradle_settings(rel)
            && let Some(raw) = read(rel)
            && let Some(name) = extract_gradle_root_project_name(&raw)
        {
            gradle_artifacts.insert(name);
        }
        if is_cmake_manifest(rel)
            && let Some(raw) = read(rel)
        {
            cmake_targets.extend(extract_cmake_declared_module_targets(&raw));
        }
    }

    ModuleCatalog { gradle_artifacts, module_caps, cmake_targets }
}

fn extract_path_refs(rel: &str, raw: &str, catalog: &ModuleCatalog) -> Vec<ManifestRef> {
    if rel.ends_with(".podspec") {
        return extract_podspec_path_refs(rel, raw);
    }
    if is_cmake_manifest(rel) {
        return extract_cmake_path_refs(rel, raw);
    }
    match basename(rel) {
        "Cargo.toml" => extract_cargo_path_refs(rel, raw),
        "Package.swift" => extract_swift_path_refs(rel, raw),
        "build.gradle" | "build.gradle.kts" | "settings.gradle" | "settings.gradle.kts" => {
            extract_gradle_refs(rel, raw, &catalog.gradle_artifacts, &catalog.module_caps)
        }
        "pubspec.yaml" => extract_pubspec_path_refs(rel, raw),
        _ => Vec::new(),
    }
}

fn check_stale_and_why(
    table_name: &str,
    baseline: &[BoundaryBaselineRow],
    seen: &BTreeSet<(String, String)>,
    out: &mut Vec<Violation>,
) {
    let mut keys = BTreeSet::new();
    for row in baseline {
        let key = (row.manifest.to_string(), row.target.to_string());
        if !keys.insert(key.clone()) {
            out.push(Violation::new(
                row.manifest,
                0,
                row.target,
                format!("duplicate {table_name} entry"),
            ));
        }
        out.extend(why_violations(row.manifest, row.target, row.why, None));
        if !seen.contains(&key) {
            out.push(Violation::new(
                row.manifest,
                0,
                row.target,
                format!(
                    "stale {table_name} entry (retired by {}): violation is gone, delete this baseline row ([INV:module-and-host-boundaries])",
                    row.retired_by.label()
                ),
            ));
        }
    }
}

/// Pure multi-language boundary scanner over `files` and `read`, parameterized by the three
/// shrink-only baseline tables so unit and mutation tests can exercise every rule and stale-row
/// path directly.
pub fn check_manifest_boundaries(
    files: &[String],
    read: impl Fn(&str) -> Option<String>,
    pkg_to_hosts_baseline: &[BoundaryBaselineRow],
    host_sdk_baseline: &[BoundaryBaselineRow],
    transitional_backend_modules: &[BoundaryBaselineRow],
) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut seen_pkg_hosts: BTreeSet<(String, String)> = BTreeSet::new();
    let mut seen_host_sdks: BTreeSet<(String, String)> = BTreeSet::new();
    let mut seen_transitional: BTreeSet<(String, String)> = BTreeSet::new();
    let catalog = discover_module_catalog(files, &read);

    for row in transitional_backend_modules {
        if !TRANSITIONAL_ALLOWED_TARGETS.contains(&row.target) {
            out.push(Violation::new(
                row.manifest,
                0,
                row.target,
                format!(
                    "TRANSITIONAL_BACKEND_MODULE_DEPS may only list PRIVATE {:?} during M3b, not `{}` ([INV:module-and-host-boundaries])",
                    TRANSITIONAL_ALLOWED_TARGETS, row.target
                ),
            ));
        }
    }

    for rel in files.iter().filter(|f| is_scanned_manifest(f)) {
        let Some(raw) = read(rel) else { continue };
        let base = basename(rel);
        let is_pkg_or_shared_cmake = rel.starts_with("packages/") || rel.starts_with("cxx/cmake/");
        let path_refs = if is_pkg_or_shared_cmake {
            extract_path_refs(rel, &raw, &catalog)
        } else {
            Vec::new()
        };

        // Rule 1: Ban `packages/**` (and shared `cxx/cmake/**`) -> `hosts/**`.
        if is_pkg_or_shared_cmake {
            for r in &path_refs {
                let is_host_ref = r.target == "hosts"
                    || r.target.starts_with("hosts/")
                    || r.target.starts_with("io.github.nativeview:");
                if !is_host_ref {
                    continue;
                }
                let key = (rel.clone(), r.target.clone());
                if pkg_to_hosts_baseline
                    .iter()
                    .any(|b| b.manifest == rel && b.target == r.target)
                {
                    seen_pkg_hosts.insert(key);
                } else {
                    out.push(Violation::new(
                        rel,
                        r.line,
                        &r.snippet,
                        format!(
                            "`packages/**` must not depend on or reference `{}` in `hosts/` ([INV:module-and-host-boundaries])",
                            r.target
                        ),
                    ));
                }
            }
        }

        // Rule 2: Ban `packages/backends/**` -> `packages/modules/**` across all languages.
        if rel.starts_with("packages/backends/") {
            let refs = if is_cmake_manifest(rel) {
                extract_cmake_backend_module_refs(rel, &raw, &catalog.cmake_targets)
            } else {
                path_refs
                    .into_iter()
                    .filter(|r| r.target.starts_with("packages/modules/"))
                    .collect()
            };
            for r in refs {
                let allowed_transitional = r.is_private
                    && TRANSITIONAL_ALLOWED_TARGETS.contains(&r.target.as_str())
                    && transitional_backend_modules
                        .iter()
                        .any(|b| b.manifest == rel && b.target == r.target);
                if allowed_transitional {
                    seen_transitional.insert((rel.clone(), r.target.clone()));
                } else {
                    let extra = if !r.is_private
                        && TRANSITIONAL_ALLOWED_TARGETS.contains(&r.target.as_str())
                    {
                        " (transitional `svg_cxx`/`canvas_cxx` links must be `PRIVATE` and listed in TRANSITIONAL_BACKEND_MODULE_DEPS)"
                    } else {
                        ""
                    };
                    out.push(Violation::new(
                        rel,
                        r.line,
                        r.snippet,
                        format!(
                            "`packages/backends/**` must not depend on module `{}`{extra} ([INV:module-and-host-boundaries])",
                            r.target
                        ),
                    ));
                }
            }
        }

        // Rule 3: Ban library/SDK targets in `hosts/**` outside approved thin shells.
        if rel.starts_with("hosts/") {
            if base == "Cargo.toml" && !APPROVED_HOST_CARGO_TOMLS.contains(&rel.as_str()) {
                out.push(Violation::new(
                    rel,
                    1,
                    rel,
                    "hosts/ must not contain SDK library crates outside approved host shell entry points ([INV:module-and-host-boundaries])",
                ));
                continue;
            }
            let lib_targets = if base == "Package.swift" {
                extract_swift_library_targets(&raw)
                    .into_iter()
                    .filter(|t| {
                        !APPROVED_HOST_KIT_TARGETS.contains(&(rel.as_str(), t.name.as_str()))
                    })
                    .collect()
            } else if is_gradle_build(rel) {
                extract_gradle_library_targets(&raw)
                    .into_iter()
                    .filter(|t| {
                        !APPROVED_HOST_KIT_TARGETS.contains(&(rel.as_str(), t.name.as_str()))
                    })
                    .collect()
            } else if is_cmake_manifest(rel) {
                extract_cmake_host_library_targets(&raw)
                    .into_iter()
                    .filter(|t| {
                        !APPROVED_HOST_CMAKE_TARGETS.contains(&(rel.as_str(), t.name.as_str()))
                    })
                    .collect()
            } else if base == "pubspec.yaml" {
                let dir = rel.trim_end_matches("/pubspec.yaml");
                let lib_prefix = format!("{dir}/lib/");
                let main_dart = format!("{dir}/lib/main.dart");
                let has_non_main_lib_dart = files
                    .iter()
                    .any(|f| f.starts_with(&lib_prefix) && f.ends_with(".dart") && f != &main_dart);
                extract_pubspec_library_target(&raw, has_non_main_lib_dart).into_iter().collect()
            } else {
                Vec::new()
            };
            for target in lib_targets {
                let key = (rel.clone(), target.name.clone());
                if host_sdk_baseline
                    .iter()
                    .any(|b| b.manifest == rel && b.target == target.name)
                {
                    seen_host_sdks.insert(key);
                } else {
                    out.push(Violation::new(
                        rel,
                        target.line,
                        target.snippet,
                        format!(
                            "`hosts/` must not declare library/SDK target `{}` outside approved thin shells; reusable toolkits belong in `packages/backends/` ([INV:module-and-host-boundaries])",
                            target.name
                        ),
                    ));
                }
            }
        }
    }

    check_stale_and_why("PACKAGES_TO_HOSTS_BASELINE", pkg_to_hosts_baseline, &seen_pkg_hosts, &mut out);
    check_stale_and_why("HOST_SDK_TARGETS_BASELINE", host_sdk_baseline, &seen_host_sdks, &mut out);
    check_stale_and_why(
        "TRANSITIONAL_BACKEND_MODULE_DEPS",
        transitional_backend_modules,
        &seen_transitional,
        &mut out,
    );

    out
}

/// Live repository guard for multi-language `[INV:module-and-host-boundaries]`.
pub fn check_multi_language_module_and_host_boundaries(idx: &RepoIndex) -> Vec<Violation> {
    let files: Vec<String> = idx.live_files(&["hosts", "packages", "cxx/cmake"]).into_iter().collect();
    check_manifest_boundaries(
        &files,
        |rel| idx.read_text(rel),
        PACKAGES_TO_HOSTS_BASELINE,
        HOST_SDK_TARGETS_BASELINE,
        TRANSITIONAL_BACKEND_MODULE_DEPS,
    )
}
