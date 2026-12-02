//! Architectural guards for `packages/modules/widgets/**`.
//!
//! Enforces:
//! - `widgets-no-static-init-registry`: bans `inventory`, `linkme`, `ctor`, and
//!   `#[used]` / `#[link_section(...)]` link-section registration anywhere inside
//!   `packages/modules/widgets/**`.
//! - `widgets-appex-lean-dag`: proves `nve-widgets` and `nve-widgets-dioxus` (default features)
//!   have zero direct or transitive normal dependencies on `skia-safe`, `taffy`, `subsecond`,
//!   `memmap2`, `libloading`, `tokio`, `hyper`, or `serde_json`, and that `gauge`, `progress`,
//!   `date-text`, and `toggle` (plus their `-web` and `-skia` leaves) have zero dependency on
//!   `nve-widgets`, `nve-widgets-dioxus`, or `nve-widgets-web`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::{DependencyDirection, PackageGraph};
use guppy::PackageId;
use syn::spanned::Spanned as _;
use syn::visit::{self, Visit};
use syn::{Attribute, Macro, UseTree};

use crate::dag::{platform_spec, rel_manifest, workspace_rel_dir};
use crate::examples_dag::target_agnostic_chains;
use crate::{RepoIndex, Violation};

const BANNED_CRATES: &[&str] = &["inventory", "linkme", "ctor"];

/// Heavy crates forbidden from widget extension targets (`widgets-appex-lean-dag`, iOS 30 MB Jetsam).
pub const APPEX_BANNED_NORMAL_DEPS: &[&str] = &[
    "skia-safe",
    "taffy",
    "subsecond",
    "memmap2",
    "libloading",
    "tokio",
    "hyper",
    "serde_json",
];

/// Workspace crates whose default-feature normal DAG must stay lean for `.appex` extensions.
const APPEX_LEAN_ROOTS: &[&str] = &["nve-widgets", "nve-widgets-dioxus"];

/// Target triples audited for the default-feature `.appex` DAG (including iOS + desktop + wasm).
const APPEX_TARGET_TRIPLES: &[&str] = &[
    "aarch64-apple-ios",
    "aarch64-apple-ios-sim",
    "aarch64-apple-darwin",
    "x86_64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "wasm32-unknown-unknown",
];

/// Standalone primitive crates (and their leaves) that must stay zero-dependency on widgets.
const PRIMITIVE_MODULE_CRATES: &[&str] = &[
    "nve-gauge",
    "nve-gauge-web",
    "nve-gauge-skia",
    "nve-progress",
    "nve-progress-web",
    "nve-progress-skia",
    "nve-date-text",
    "nve-date-text-web",
    "nve-date-text-skia",
    "nve-toggle",
    "nve-toggle-web",
    "nve-toggle-skia",
];

/// Directory prefixes of standalone primitive modules whose leaves must never depend on widgets.
const PRIMITIVE_MODULE_DIRS: &[&str] = &[
    "packages/modules/gauge",
    "packages/modules/progress",
    "packages/modules/date-text",
    "packages/modules/toggle",
];

/// Widget crates forbidden as dependencies of standalone primitive modules.
const FORBIDDEN_WIDGET_DEPS: &[&str] = &[
    "nve-widgets",
    "nve-widgets-dioxus",
    "nve-widgets-web",
    "nve-widgets-macros",
];

/// Scans every `Cargo.toml` and `.rs` file under `packages/modules/widgets` for static-init
/// registration crates (`inventory`, `linkme`, `ctor`) or `#[used]` / `#[link_section]` attributes.
pub fn check_widgets_no_static_init_registry(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let files = idx.files_under("packages/modules/widgets");

    for rel in files {
        let Some(src) = idx.read_text(&rel) else {
            continue;
        };
        if rel.ends_with("/Cargo.toml") || rel == "packages/modules/widgets/Cargo.toml" {
            check_manifest(&rel, &src, &mut violations);
        } else if rel.ends_with(".rs") {
            check_rust_source(&rel, &src, &mut violations);
        }
    }

    violations
}

fn check_manifest(rel: &str, src: &str, violations: &mut Vec<Violation>) {
    for (idx, line) in src.lines().enumerate() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        for &banned in BANNED_CRATES {
            let prefix_eq = format!("{banned} ");
            let prefix_tight = format!("{banned}=");
            if trimmed.starts_with(&prefix_eq)
                || trimmed.starts_with(&prefix_tight)
                || trimmed.contains(&format!("package = \"{banned}\""))
            {
                violations.push(Violation::new(
                    rel,
                    idx + 1,
                    trimmed,
                    format!(
                        "forbidden static-init registry dependency `{banned}` in widgets crate \
                         (use explicit WidgetActionRouter / WidgetRuntime::install)"
                    ),
                ));
            }
        }
    }
}

fn check_rust_source(rel: &str, src: &str, violations: &mut Vec<Violation>) {
    let Ok(file) = syn::parse_file(src) else {
        violations.push(Violation::new(
            rel,
            1,
            "<parse error>",
            "failed to parse Rust file under packages/modules/widgets/ during static-init guard",
        ));
        return;
    };
    let mut visitor = StaticInitVisitor { rel, violations };
    visitor.visit_file(&file);
}

struct StaticInitVisitor<'a> {
    rel: &'a str,
    violations: &'a mut Vec<Violation>,
}

impl StaticInitVisitor<'_> {
    fn check_path(&mut self, path: &syn::Path) {
        let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        if let Some(first) = segs.first()
            && BANNED_CRATES.contains(&first.as_str())
        {
            let joined = segs.join("::");
            self.violations.push(Violation::new(
                self.rel,
                path.span().start().line,
                &joined,
                format!("forbidden static-init registry path `{joined}` in packages/modules/widgets/"),
            ));
        }
    }
}

impl<'ast> Visit<'ast> for StaticInitVisitor<'_> {
    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        let segs: Vec<String> = attr
            .path()
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        let line = attr.span().start().line;
        if segs.len() == 1 && (segs[0] == "used" || segs[0] == "link_section") {
            let tag = format!("#[{}]", segs[0]);
            self.violations.push(Violation::new(
                self.rel,
                line,
                &tag,
                format!("forbidden `{tag}` link-section registration in packages/modules/widgets/"),
            ));
        } else if segs.first().is_some_and(|s| BANNED_CRATES.contains(&s.as_str()))
            || segs.last().is_some_and(|s| s == "distributed_slice")
        {
            let joined = segs.join("::");
            let tag = format!("#[{joined}]");
            self.violations.push(Violation::new(
                self.rel,
                line,
                &tag,
                format!("forbidden static-init attribute `{tag}` in packages/modules/widgets/"),
            ));
        }
        visit::visit_attribute(self, attr);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.check_path(&mac.path);
        visit::visit_macro(self, mac);
    }

    fn visit_use_tree(&mut self, tree: &'ast UseTree) {
        match tree {
            UseTree::Path(p) => {
                let ident = p.ident.to_string();
                if BANNED_CRATES.contains(&ident.as_str()) {
                    self.violations.push(Violation::new(
                        self.rel,
                        p.ident.span().start().line,
                        &ident,
                        format!(
                            "forbidden static-init registry import `{ident}` in packages/modules/widgets/"
                        ),
                    ));
                }
            }
            UseTree::Name(n) => {
                let ident = n.ident.to_string();
                if BANNED_CRATES.contains(&ident.as_str()) {
                    self.violations.push(Violation::new(
                        self.rel,
                        n.ident.span().start().line,
                        &ident,
                        format!(
                            "forbidden static-init registry import `{ident}` in packages/modules/widgets/"
                        ),
                    ));
                }
            }
            _ => {}
        }
        visit::visit_use_tree(self, tree);
    }
}

/// Enforces `widgets-appex-lean-dag`:
/// 1. `nve-widgets` and `nve-widgets-dioxus` (default features, normal dependencies) have zero
///    direct or transitive dependency on `skia-safe`, `taffy`, `subsecond`, `memmap2`,
///    `libloading`, `tokio`, `hyper`, or `serde_json` across iOS, macOS, Linux, Windows, and wasm.
/// 2. `nve-gauge`, `nve-progress`, `nve-date-text`, `nve-toggle` (and all their `-web` / `-skia`
///    or future leaves) have zero direct or transitive dependency on `nve-widgets`,
///    `nve-widgets-dioxus`, or `nve-widgets-web` (or any crate under `packages/modules/widgets`).
pub fn check_widgets_appex_lean_dag(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut found_appex_roots: BTreeSet<&str> = BTreeSet::new();
    let mut found_primitives: BTreeSet<&str> = BTreeSet::new();

    for pkg in graph.workspace().iter() {
        let name = pkg.name();
        if APPEX_LEAN_ROOTS.contains(&name) {
            found_appex_roots.insert(name);
            let chains = default_normal_transitive_chains(graph, pkg.id(), APPEX_TARGET_TRIPLES);
            for (dep_id, chain) in chains {
                let Ok(dep) = graph.metadata(dep_id) else {
                    continue;
                };
                if APPEX_BANNED_NORMAL_DEPS.contains(&dep.name()) {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        chain.join(" -> "),
                        format!(
                            "Crate `{name}` (default features) must have zero direct or transitive \
                             normal dependency on `{}` (`widgets-appex-lean-dag`)",
                            dep.name()
                        ),
                    ));
                }
            }
        }

        let dir = workspace_rel_dir(&pkg);
        let is_primitive = PRIMITIVE_MODULE_CRATES.contains(&name)
            || dir.as_deref().is_some_and(|d| {
                PRIMITIVE_MODULE_DIRS
                    .iter()
                    .any(|prefix| d == *prefix || d.starts_with(&format!("{prefix}/")))
            });
        if is_primitive {
            if PRIMITIVE_MODULE_CRATES.contains(&name) {
                found_primitives.insert(name);
            }
            for (dep_id, chain) in target_agnostic_chains(graph, pkg.id()) {
                let Ok(dep) = graph.metadata(dep_id) else {
                    continue;
                };
                let dep_under_widgets = workspace_rel_dir(&dep)
                    .is_some_and(|d| d == "packages/modules/widgets" || d.starts_with("packages/modules/widgets/"));
                if FORBIDDEN_WIDGET_DEPS.contains(&dep.name()) || dep_under_widgets {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        chain.join(" -> "),
                        format!(
                            "Primitive module crate `{name}` must have zero dependency on widget crate `{}` (`widgets-appex-lean-dag`)",
                            dep.name()
                        ),
                    ));
                }
            }
        }
    }

    for &required in APPEX_LEAN_ROOTS {
        if !found_appex_roots.contains(required) {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                required,
                format!("expected workspace crate `{required}` for `widgets-appex-lean-dag` check"),
            ));
        }
    }
    for &required in PRIMITIVE_MODULE_CRATES {
        if !found_primitives.contains(required) {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                required,
                format!(
                    "expected primitive module workspace crate `{required}` for `widgets-appex-lean-dag` check"
                ),
            ));
        }
    }

    violations
}

/// Shortest transitive normal dependency chains reachable from `root_id` with
/// `StandardFeatures::Default` and `include_dev = false` across every triple in `triples`.
fn default_normal_transitive_chains<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
    triples: &[&'static str],
) -> BTreeMap<&'g PackageId, Vec<String>> {
    let fg = graph.feature_graph();
    let Ok(root_pkg) = graph.metadata(root_id) else {
        return BTreeMap::new();
    };
    let Ok(root_set) = graph.resolve_ids([root_id]) else {
        return BTreeMap::new();
    };
    let initials = root_set.to_feature_set(StandardFeatures::Default);
    let features_only = fg.resolve_none();
    let host_linux = platform_spec("x86_64-unknown-linux-gnu");

    let mut active_ids: BTreeSet<&'g PackageId> = BTreeSet::new();
    active_ids.insert(root_pkg.id());

    for &triple in triples {
        let target = platform_spec(triple);
        let mut opts = CargoOptions::new();
        opts.set_include_dev(false)
            .set_initials_platform(InitialsPlatform::Standard)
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

    let mut visited: BTreeMap<&'g PackageId, Vec<String>> = BTreeMap::new();
    let mut queue: VecDeque<&'g PackageId> = VecDeque::new();
    visited.insert(root_pkg.id(), vec![root_pkg.name().to_owned()]);
    queue.push_back(root_pkg.id());

    while let Some(curr_id) = queue.pop_front() {
        let Some(curr_chain) = visited.get(curr_id).cloned() else {
            continue;
        };
        let Ok(curr_pkg) = graph.metadata(curr_id) else {
            continue;
        };
        for link in curr_pkg.direct_links() {
            if !link.normal().is_present() {
                continue;
            }
            let next = link.to();
            if active_ids.contains(next.id()) && !visited.contains_key(next.id()) {
                let mut next_chain = curr_chain.clone();
                next_chain.push(next.name().to_owned());
                visited.insert(next.id(), next_chain);
                queue.push_back(next.id());
            }
        }
    }

    visited.remove(root_id);
    visited
}

#[cfg(test)]
mod tests {
    use super::{check_manifest, check_rust_source};

    #[test]
    fn catches_banned_deps_and_attributes_but_ignores_comments() {
        let mut v = Vec::new();
        check_manifest(
            "packages/modules/widgets/Cargo.toml",
            "[dependencies]\ninventory = \"0.3\"\n# linkme = \"0.3\"\n",
            &mut v,
        );
        assert_eq!(v.len(), 1);

        let mut v2 = Vec::new();
        check_rust_source(
            "packages/modules/widgets/src/bad.rs",
            "/// Mentions inventory, linkme, ctor, and #[used] only in docs.\n\
             #[used]\n\
             #[link_section = \".init_array\"]\n\
             static REG: usize = 0;\n\
             use linkme::distributed_slice;\n\
             fn x() { inventory::submit!(1); }\n",
            &mut v2,
        );
        assert_eq!(v2.len(), 4, "got: {v2:?}");
    }
}
