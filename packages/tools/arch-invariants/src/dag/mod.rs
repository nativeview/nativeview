//! Workspace dependency DAG and module-boundary checks powered by `guppy` `FeatureGraph` /
//! `CargoSet` + `target-spec` across Linux, macOS, Windows, and `wasm32-unknown-unknown`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::{BuildTargetId, DependencyDirection, PackageGraph, PackageMetadata};
use guppy::platform::{EnabledTernary, Platform, PlatformSpec, TargetFeatures};
use guppy::PackageId;

use crate::Violation;

pub mod app_export;
pub mod examples;
mod os_native;
pub mod rpc;
pub mod style_syntax;
pub mod wasm_guest;
pub mod web;
mod zero_dioxus;

pub use os_native::{
    check_os_native_build_script, check_os_native_example_manifest,
    check_os_native_features_opt_in, is_os_native_module_build_script,
};
pub use style_syntax::{
    check_zero_runtime_class_parsing, ALLOWED_STYLE_SYNTAX_CONSUMERS,
    FORBIDDEN_STYLE_SYNTAX_RUNTIME_CRATES, STYLE_SYNTAX_CRATE,
};
pub use wasm_guest::{
    check_wasm_guest_zero_web_sys, BANNED_WASM_GUEST_CRATES, WASM_GUEST_CLEAN_CRATES,
};
pub use web::backend::{scan_web_backend_ast, check_web_backend_new_auto_reg};
pub use web::no_taffy::{check_web_no_taffy, WEB_NO_TAFFY_CRATES};
pub use web::slim::{
    check_core_view_minimal_deps, check_ui_minimal_deps, check_web_client_no_ssr,
    ALLOWED_SSR_WEB_MODULE_LEAVES, CORE_VIEW_BANNED_DEPS, CORE_VIEW_MINIMAL_CRATES,
    MARKDOWN_DEFAULT_BANNED_DEPS, PRIMITIVES_NO_DEFAULT_BANNED_DEPS, UI_DEFAULT_BANNED_DEPS,
    UI_MINIMAL_CRATES, UI_NO_DEFAULT_BANNED_DEPS, WEB_CLIENT_NO_SSR_CRATES,
    WEB_ZERO_BASE64_AND_SSR_CRATES,
};
pub use zero_dioxus::{check_zero_dioxus, BANNED_DIOXUS_PACKAGE_PREFIXES};

pub const BANNED_PLATFORM_CRATES: &[&str] = &["web-sys", "js-sys", "wasm-bindgen", "skia-safe"];

/// Banned GTK3 / `muda` / `tray-icon` / `libappindicator` crates (`[INV:desktop-zero-gtk3-muda-tray-icon]`).
pub const BANNED_DESKTOP_MENU_CRATES: &[&str] = &[
    "gtk",
    "gtk-sys",
    "gdk",
    "muda",
    "tray-icon",
    "libappindicator",
    "libappindicator-sys",
];

pub const APPROVED_HOST_CARGO_TOMLS: &[&str] = &[
    "hosts/skia-shell/Cargo.toml",
    "hosts/tui-shell/Cargo.toml",
    "hosts/web-shell/Cargo.toml",
];

pub(crate) const TARGET_TRIPLES_ALL: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
    "wasm32-unknown-unknown",
];

pub(crate) const TARGET_TRIPLES_NATIVE: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
];

pub(crate) fn platform_spec(triple: &'static str) -> PlatformSpec {
    PlatformSpec::from(
        Platform::new(triple, TargetFeatures::Unknown).expect("valid target triple"),
    )
}

pub(crate) fn workspace_rel_dir(pkg: &PackageMetadata<'_>) -> Option<String> {
    pkg.source()
        .workspace_path()
        .map(|p| p.as_str().replace('\\', "/"))
}

pub(crate) fn rel_manifest(pkg: &PackageMetadata<'_>) -> String {
    match workspace_rel_dir(pkg) {
        Some(dir) if !dir.is_empty() => format!("{dir}/Cargo.toml"),
        _ => "Cargo.toml".to_string(),
    }
}

/// Shortest transitive dependency chains reachable from `root_id` using `guppy`'s `CargoSet`
/// feature-graph resolver (`InitialsPlatform::ProcMacrosOnTarget` + `StandardFeatures::All`)
/// across every platform in `triples`, PLUS iterative expansion of workspace `[build-dependencies]`
/// and workspace proc-macro dependencies across native targets (still excluding third-party
/// build-script dependencies like `skia-bindings -> serde_json`).
pub(crate) fn transitive_chains<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
    include_dev: bool,
    triples: &[&'static str],
) -> BTreeMap<&'g PackageId, Vec<String>> {
    let fg = graph.feature_graph();
    let Ok(root_pkg) = graph.metadata(root_id) else {
        return BTreeMap::new();
    };
    let Ok(root_set) = graph.resolve_ids([root_id]) else {
        return BTreeMap::new();
    };
    let initials = root_set.to_feature_set(StandardFeatures::All);
    let features_only = fg.resolve_none();
    let host_linux = platform_spec("x86_64-unknown-linux-gnu");

    let mut active_ids: BTreeSet<&'g PackageId> = BTreeSet::new();
    active_ids.insert(root_pkg.id());

    for &triple in triples {
        let target = platform_spec(triple);
        let mut opts = CargoOptions::new();
        opts.set_include_dev(include_dev)
            .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
            .set_target_platform(target)
            .set_host_platform(host_linux.clone());
        if let Ok(cargo_set) = CargoSet::new(initials.clone(), features_only.clone(), &opts) {
            for pid in cargo_set
                .target_features()
                .to_package_set()
                .package_ids(DependencyDirection::Forward)
            {
                active_ids.insert(pid);
            }
        }
    }

    // Iteratively expand workspace `[build-dependencies]` and workspace edges targeting
    // `proc-macro = true` crates across native platforms (while excluding third-party build
    // scripts like `skia-bindings -> serde_json`).
    let mut expanded_ws_host_roots: BTreeSet<&'g PackageId> = BTreeSet::new();
    loop {
        let mut next_roots: Vec<&'g PackageId> = Vec::new();
        for &pid in &active_ids {
            let Ok(pkg) = graph.metadata(pid) else {
                continue;
            };
            if !pkg.in_workspace() {
                continue;
            }
            for link in pkg.direct_links() {
                let is_ws_build = link.build().is_present();
                let is_ws_proc_macro = link.to().is_proc_macro()
                    && (if pid == root_id {
                        include_dev || !link.dev_only()
                    } else {
                        !link.dev_only()
                    });
                if (is_ws_build || is_ws_proc_macro)
                    && expanded_ws_host_roots.insert(link.to().id())
                {
                    next_roots.push(link.to().id());
                }
            }
        }
        if next_roots.is_empty() {
            break;
        }
        let Ok(bset) = graph.resolve_ids(next_roots) else {
            break;
        };
        let b_initials = bset.to_feature_set(StandardFeatures::All);
        for &triple in TARGET_TRIPLES_NATIVE {
            let target = platform_spec(triple);
            let mut opts = CargoOptions::new();
            opts.set_include_dev(false)
                .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
                .set_target_platform(target)
                .set_host_platform(host_linux.clone());
            if let Ok(cargo_set) = CargoSet::new(b_initials.clone(), features_only.clone(), &opts) {
                for pid in cargo_set
                    .target_features()
                    .to_package_set()
                    .package_ids(DependencyDirection::Forward)
                {
                    active_ids.insert(pid);
                }
            }
        }
    }

    // Reconstruct shortest readable dependency chains restricted to `active_ids`.
    let mut visited: BTreeMap<&'g PackageId, Vec<String>> = BTreeMap::new();
    let mut queue: VecDeque<&'g PackageId> = VecDeque::new();
    visited.insert(root_pkg.id(), vec![root_pkg.name().to_string()]);
    queue.push_back(root_pkg.id());

    while let Some(curr_id) = queue.pop_front() {
        let Some(curr_chain) = visited.get(curr_id).cloned() else {
            continue;
        };
        let Ok(curr_pkg) = graph.metadata(curr_id) else {
            continue;
        };
        for link in curr_pkg.direct_links() {
            let allow_edge = if curr_id == root_id {
                include_dev || !link.dev_only()
            } else if curr_pkg.in_workspace() {
                !link.dev_only()
            } else {
                link.normal().is_present()
            };
            if !allow_edge {
                continue;
            }
            let next = link.to();
            if active_ids.contains(next.id()) && !visited.contains_key(next.id()) {
                let mut next_chain = curr_chain.clone();
                next_chain.push(next.name().to_string());
                visited.insert(next.id(), next_chain);
                queue.push_back(next.id());
            }
        }
    }

    visited.remove(root_id);
    visited
}

pub fn check_packages_to_hosts_deps(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();

    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        if dir == "hosts/skia-shell"
            && pkg
                .build_targets()
                .any(|t| matches!(t.id(), BuildTargetId::Library))
        {
            violations.push(Violation::new(
                rel_manifest(&pkg),
                1,
                "[lib]",
                "`hosts/skia-shell` must be binary-only (no `[lib]` target); spawn `nativeview-skia-shell` as a subprocess",
            ));
        }
        if !dir.starts_with("packages/") {
            continue;
        }
        for (dep_id, chain) in transitive_chains(graph, pkg.id(), true, TARGET_TRIPLES_ALL) {
            let Ok(dep) = graph.metadata(dep_id) else {
                continue;
            };
            let Some(dep_dir) = workspace_rel_dir(&dep) else {
                continue;
            };
            if dep_dir.starts_with("hosts/") {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    format!(
                        "Crate `{}` under packages/ must not depend on host shell `{}` ({dep_dir})",
                        pkg.name(),
                        dep.name()
                    ),
                ));
            }
        }
    }
    violations
}

/// Enforces zero direct `memmap2` dependencies across the entire workspace and zero transitive
/// non-dev `memmap2` dependencies in framework-agnostic `packages/core/*` and
/// `packages/backends/{headless,web}`.
pub fn check_no_memmap2_dep(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        scanned += 1;
        for link in pkg.direct_links() {
            if link.to().name() == "memmap2" {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    format!("{} -> memmap2", pkg.name()),
                    "Direct `memmap2` dependency is permanently banned workspace-wide ([INV:no-reloc-mmap-snapshot]); use plain file I/O (`Frame0File` + `StateFile`)",
                ));
            }
        }
        let ban_transitive = dir.starts_with("packages/core/")
            || dir == "packages/backends/headless"
            || dir == "packages/backends/web";
        if ban_transitive {
            for (dep_id, chain) in transitive_chains(graph, pkg.id(), false, TARGET_TRIPLES_ALL) {
                if let Ok(dep) = graph.metadata(dep_id)
                    && dep.name() == "memmap2"
                {
                    // `nativeview-text` (`packages/core/text`) uses `cosmic-text` -> `fontdb`'s
                    // read-only OS font file mmap (`Source::SharedFile`) for zero-copy font loading;
                    // no other `packages/core/*` crate may pull `memmap2` transitively.
                    if dir == "packages/core/text"
                        && chain.windows(2).any(|w| w == ["fontdb", "memmap2"])
                    {
                        continue;
                    }
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        chain.join(" -> "),
                        "Core, headless, and web crates must have zero transitive `memmap2` dependency ([INV:no-reloc-mmap-snapshot])",
                    ));
                }
            }
        }
    }
    assert!(scanned > 0, "expected workspace crates for memmap2 check");
    violations
}

/// Enforces zero direct or transitive dependencies on `gtk`, `gtk-sys`, `gdk`, `muda`, `tray-icon`,
/// `libappindicator`, or `libappindicator-sys` across all workspace crates & hosts
/// (`[INV:desktop-zero-gtk3-muda-tray-icon]`).
pub fn check_desktop_zero_gtk3_muda_tray_icon(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for pkg in graph.workspace().iter() {
        let Some(_dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        scanned += 1;
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for link in pkg.direct_links() {
            let name = link.to().name();
            if BANNED_DESKTOP_MENU_CRATES.contains(&name) {
                let snippet = format!("{} -> {name}", pkg.name());
                if seen.insert(snippet.clone()) {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        snippet,
                        format!(
                            "Direct dependency on `{name}` is permanently banned ([INV:desktop-zero-gtk3-muda-tray-icon]); use `nativeview-desktop-menu` direct OS leaves (AppKit / Win32 / GTK4 / Qt 6)"
                        ),
                    ));
                }
            }
        }
        for (dep_id, chain) in transitive_chains(graph, pkg.id(), true, TARGET_TRIPLES_ALL) {
            if let Ok(dep) = graph.metadata(dep_id)
                && BANNED_DESKTOP_MENU_CRATES.contains(&dep.name())
            {
                let snippet = chain.join(" -> ");
                if seen.insert(snippet.clone()) {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        snippet,
                        format!(
                            "Transitive dependency on `{}` is permanently banned ([INV:desktop-zero-gtk3-muda-tray-icon]); zero GTK3 / muda / tray-icon / libappindicator",
                            dep.name()
                        ),
                    ));
                }
            }
        }
    }
    assert!(
        scanned > 0,
        "expected workspace crates for [INV:desktop-zero-gtk3-muda-tray-icon] check"
    );
    violations
}

pub fn check_core_zero_platform_crates(graph: &PackageGraph) -> Vec<Violation> {
    let wasm32 = platform_spec("wasm32-unknown-unknown");
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        if !dir.starts_with("packages/core/") {
            continue;
        }
        scanned += 1;
        // 1. Any banned platform crate reachable on Linux/macOS/Windows (even via third-party) fails.
        let native_chains = transitive_chains(graph, pkg.id(), false, TARGET_TRIPLES_NATIVE);
        let mut seen_snippets: BTreeSet<String> = BTreeSet::new();
        for (dep_id, chain) in &native_chains {
            if let Ok(dep) = graph.metadata(dep_id)
                && BANNED_PLATFORM_CRATES.contains(&dep.name())
            {
                let snippet = chain.join(" -> ");
                if seen_snippets.insert(snippet.clone()) {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        snippet,
                        "packages/core/* must not depend on platform crates (`web-sys`, `js-sys`, `wasm-bindgen`, `skia-safe`)",
                    ));
                }
            }
        }
        // 2. Across all targets (including `wasm32`), any workspace crate reachable from `pkg`
        // (including `pkg` itself) that directly links a banned platform crate fails, catching
        // `core -> workspace -> web-sys` behind `cfg(wasm32)` while skipping third-party wasm shims.
        let all_chains = transitive_chains(graph, pkg.id(), false, TARGET_TRIPLES_ALL);
        let ws_reachable = std::iter::once((pkg.id(), vec![pkg.name().to_string()])).chain(
            all_chains
                .into_iter()
                .filter(|(id, _)| graph.metadata(id).is_ok_and(|m| m.in_workspace())),
        );
        for (ws_id, prefix_chain) in ws_reachable {
            let Ok(ws_pkg) = graph.metadata(ws_id) else {
                continue;
            };
            for link in ws_pkg.direct_links() {
                if link.dev_only() || !BANNED_PLATFORM_CRATES.contains(&link.to().name()) {
                    continue;
                }
                let enabled_wasm = link.normal().status().enabled_on(&wasm32) != EnabledTernary::Disabled
                    || link.build().status().enabled_on(&wasm32) != EnabledTernary::Disabled;
                if enabled_wasm {
                    let mut chain = prefix_chain.clone();
                    chain.push(link.to().name().to_string());
                    let snippet = chain.join(" -> ");
                    if seen_snippets.insert(snippet.clone()) {
                        violations.push(Violation::new(
                            rel_manifest(&pkg),
                            1,
                            snippet,
                            "packages/core/* must not depend on platform crates (`web-sys`, `js-sys`, `wasm-bindgen`, `skia-safe`)",
                        ));
                    }
                }
            }
        }
    }
    assert!(scanned > 0, "expected core crates under packages/core/");
    violations
}

pub fn check_zero_serde_json(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();

    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        let in_scope = dir.starts_with("packages/core/")
            || dir.starts_with("packages/backends/")
            || dir.starts_with("packages/modules/")
            || dir == "packages/framework/guest-wasm"
            || dir == "packages/framework/companion"
            || dir.starts_with("packages/framework/companion/");
        if !in_scope {
            continue;
        }
        for (dep_id, chain) in transitive_chains(graph, pkg.id(), false, TARGET_TRIPLES_ALL) {
            if let Ok(dep) = graph.metadata(dep_id)
                && dep.name() == "serde_json"
            {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    "Runtime/build `serde_json` dependency is banned in packages/{core,backends,modules}/*, guest-wasm, and companion",
                ));
            }
        }
    }

    violations
}

pub fn check_core_backend_module_deps(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();
    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        let is_core = dir.starts_with("packages/core/");
        if !is_core && !dir.starts_with("packages/backends/") {
            continue;
        }
        for (dep_id, chain) in transitive_chains(graph, pkg.id(), false, TARGET_TRIPLES_ALL) {
            let Some(dep_dir) = graph.metadata(dep_id).ok().and_then(|d| workspace_rel_dir(&d))
            else {
                continue;
            };
            let reason = if dep_dir.starts_with("packages/modules/") {
                "Core crates and backends must have zero dependencies on optional packages/modules/*"
            } else if is_core && dep_dir.starts_with("packages/backends/") {
                "Core crates (packages/core/*) must have zero dependencies on backends (packages/backends/*)"
            } else {
                continue;
            };
            violations.push(Violation::new(rel_manifest(&pkg), 1, chain.join(" -> "), reason));
        }
    }
    violations
}

pub fn check_module_root_spec_and_wasm32_dev_deps(graph: &PackageGraph) -> Vec<Violation> {
    let wasm32 = platform_spec("wasm32-unknown-unknown");
    let mut violations = Vec::new();

    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        if dir.starts_with("packages/modules/") {
            let is_root_spec = dir.matches('/').count() == 2;
            if is_root_spec {
                for (dep_id, chain) in transitive_chains(graph, pkg.id(), false, TARGET_TRIPLES_ALL)
                {
                    if let Ok(dep) = graph.metadata(dep_id)
                        && (dep.name().starts_with("nativeview-backend-")
                            || BANNED_PLATFORM_CRATES.contains(&dep.name()))
                    {
                        violations.push(Violation::new(
                            rel_manifest(&pkg),
                            1,
                            chain.join(" -> "),
                            "Root spec crate packages/modules/<cap>/ must not depend on backends or platform crates",
                        ));
                    }
                }
            }
            let feats: BTreeSet<&str> = pkg.named_features().collect();
            if feats.contains("web") && feats.contains("skia") {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    "features: both `web` and `skia` declared",
                    "Module crate must not mix `web` and `skia` features; split into leaf `{web,skia}/` sub-crates",
                ));
            }
        }

        let in_wasm_layer = dir.starts_with("packages/core/")
            || dir.starts_with("packages/backends/")
            || dir.starts_with("packages/framework/")
            || dir.starts_with("packages/modules/");
        if in_wasm_layer {
            for link in pkg.direct_links() {
                let dep_name = link.to().name();
                if matches!(dep_name, "skia-safe" | "nativeview-backend-skia" | "criterion")
                    && link.dev().status().enabled_on(&wasm32) != EnabledTernary::Disabled
                {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        format!("[dev-dependencies] {dep_name}"),
                        format!(
                            "`{dep_name}` dev-dependency is enabled on `wasm32-unknown-unknown`; gate under `[target.'cfg(not(target_arch = \"wasm32\"))'.dev-dependencies]`"
                        ),
                    ));
                }
            }
        }
    }
    violations
}

/// Enforces `[INV:companion-runtime-zero-wasm]`: `packages/core/runtime` (and its `cdylib` leaf)
/// must never depend directly or transitively on `wasmi`, `wasmtime`, `nativeview-guest-wasm`,
/// or `nativeview-companion`.
pub fn check_companion_runtime_zero_wasm(graph: &PackageGraph) -> Vec<Violation> {
    const BANNED: &[&str] = &[
        "wasmi",
        "wasmtime",
        "nativeview-guest-wasm",
        "nativeview-companion",
        "nativeview-companion-runtime",
    ];
    let mut violations = Vec::new();
    let mut checked_runtime = false;

    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        if dir != "packages/core/runtime" && dir != "packages/core/runtime/cdylib" {
            continue;
        }
        checked_runtime = true;
        for (dep_id, chain) in transitive_chains(graph, pkg.id(), false, TARGET_TRIPLES_ALL) {
            if let Ok(dep) = graph.metadata(dep_id)
                && BANNED.contains(&dep.name())
            {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    format!(
                        "`{dir}` must never depend on `{}` ([INV:companion-runtime-zero-wasm])",
                        dep.name()
                    ),
                ));
            }
        }
    }
    assert!(
        checked_runtime,
        "expected packages/core/runtime in workspace ([INV:companion-runtime-zero-wasm])"
    );
    violations
}
