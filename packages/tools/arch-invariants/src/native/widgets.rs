//! Architectural guards for `packages/modules/widgets/**`.
//! Enforces `widgets-no-static-init-registry` (banning `inventory`/`linkme`/`ctor` and `#[used]` /
//! `#[link_section]` / Rust 2024 `#[unsafe(link_section)]` / nested `#[cfg_attr]`) and
//! `widgets-appex-lean-dag` (zero heavy normal deps in `.appex` targets, zero widget deps in
//! primitive modules).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::{DependencyDirection, PackageGraph};
use guppy::PackageId;
use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use syn::ext::IdentExt as _;
use syn::parse::{ParseStream, Parser as _};
use syn::spanned::Spanned as _;
use syn::visit::{self, Visit};
use syn::{Attribute, Ident, ItemExternCrate, ItemUse, Token, UseTree};

use crate::dag::{platform_spec, rel_manifest, workspace_rel_dir};
use crate::examples_dag::target_agnostic_chains;
use crate::{RepoIndex, Violation};

const BANNED_CRATES: &[&str] = &["inventory", "linkme", "ctor"];
const DEP_TABLES: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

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

/// Web-only crates forbidden from native `.appex` / desktop / mobile widget targets.
pub const APPEX_BANNED_NATIVE_ONLY_DEPS: &[&str] = &["web-sys", "wasm-bindgen", "js-sys"];

/// Workspace crates whose default-feature normal DAG must stay lean for `.appex` extensions.
const APPEX_LEAN_ROOTS: &[&str] = &[
    "nativeview-widgets",
    "nativeview-widgets-dioxus",
    "nativeview-widgets-view",
];

/// `(target, host)` pairs audited for the default-feature `.appex` DAG (iOS + Android + desktop + wasm).
const APPEX_TARGET_HOST_PAIRS: &[(&str, &str)] = &[
    ("aarch64-apple-ios", "aarch64-apple-darwin"),
    ("aarch64-apple-ios-sim", "aarch64-apple-darwin"),
    ("aarch64-apple-darwin", "aarch64-apple-darwin"),
    ("aarch64-linux-android", "x86_64-unknown-linux-gnu"),
    ("x86_64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"),
    ("x86_64-pc-windows-msvc", "x86_64-pc-windows-msvc"),
    ("wasm32-unknown-unknown", "x86_64-unknown-linux-gnu"),
];

/// Standalone primitive crates (and their leaves) that must stay zero-dependency on widgets.
const PRIMITIVE_MODULE_CRATES: &[&str] = &[
    "nativeview-svg",
    "nativeview-svg-web",
    "nativeview-svg-skia",
    "nativeview-gauge",
    "nativeview-gauge-web",
    "nativeview-gauge-skia",
    "nativeview-progress",
    "nativeview-progress-web",
    "nativeview-progress-skia",
    "nativeview-date-text",
    "nativeview-date-text-web",
    "nativeview-date-text-skia",
    "nativeview-toggle",
    "nativeview-toggle-web",
    "nativeview-toggle-skia",
];

/// Widget crates forbidden as dependencies of any non-widget capability module.
const FORBIDDEN_WIDGET_DEPS: &[&str] = &[
    "nativeview-widgets",
    "nativeview-widgets-dioxus",
    "nativeview-widgets-view",
    "nativeview-widgets-web",
    "nativeview-widgets-macros",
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
    let doc: toml::Value = match toml::from_str(src) {
        Ok(v) => v,
        Err(err) => {
            violations.push(Violation::new(
                rel,
                1,
                "<toml parse error>",
                format!("failed to parse Cargo.toml under packages/modules/widgets/: {err}"),
            ));
            return;
        }
    };
    let Some(root) = doc.as_table() else {
        return;
    };

    for &section in DEP_TABLES {
        if let Some(table) = root.get(section).and_then(toml::Value::as_table) {
            check_dep_table(rel, src, section, table, violations);
        }
    }
    if let Some(targets) = root.get("target").and_then(toml::Value::as_table) {
        for (target_cfg, target_val) in targets {
            let Some(target_tbl) = target_val.as_table() else {
                continue;
            };
            for &section in DEP_TABLES {
                if let Some(table) = target_tbl.get(section).and_then(toml::Value::as_table) {
                    let label = format!("target.{target_cfg}.{section}");
                    check_dep_table(rel, src, &label, table, violations);
                }
            }
        }
    }
}

fn check_dep_table(
    rel: &str,
    src: &str,
    section: &str,
    table: &toml::map::Map<String, toml::Value>,
    violations: &mut Vec<Violation>,
) {
    for (dep_key, dep_val) in table {
        let renamed_pkg = dep_val
            .as_table()
            .and_then(|t| t.get("package"))
            .and_then(toml::Value::as_str);
        let matched = if BANNED_CRATES.contains(&dep_key.as_str()) {
            Some(dep_key.as_str())
        } else {
            renamed_pkg.filter(|pkg| BANNED_CRATES.contains(pkg))
        };
        if let Some(banned) = matched {
            let line = find_manifest_line(src, dep_key, banned);
            violations.push(Violation::new(
                rel,
                line,
                format!("[{section}] {dep_key}"),
                format!(
                    "forbidden static-init registry dependency `{banned}` in widgets crate \
                     (use explicit WidgetActionRouter / WidgetRuntime::install)"
                ),
            ));
        }
    }
}

fn find_manifest_line(src: &str, dep_key: &str, banned: &str) -> usize {
    for (idx, line) in src.lines().enumerate() {
        let code = line.split('#').next().unwrap_or("");
        if code.contains(banned) || code.contains(dep_key) {
            return idx + 1;
        }
    }
    1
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
    fn check_banned_crate_path(&mut self, path: &syn::Path) {
        let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        let qualifies = segs.len() >= 2 || path.leading_colon.is_some();
        if qualifies
            && let Some(first) = segs.first()
            && BANNED_CRATES.contains(&first.as_str())
        {
            let joined = segs.join("::");
            self.violations.push(Violation::new(
                self.rel,
                path.span().start().line,
                &joined,
                format!(
                    "forbidden static-init registry path `{joined}` in packages/modules/widgets/"
                ),
            ));
        }
    }

    fn inspect_attr_path_and_group(
        &mut self,
        segs: &[String],
        line: usize,
        nested_group: Option<TokenStream>,
    ) {
        if segs.len() == 1 && (segs[0] == "used" || segs[0] == "link_section") {
            let tag = format!("#[{}]", segs[0]);
            self.violations.push(Violation::new(
                self.rel,
                line,
                &tag,
                format!("forbidden `{tag}` link-section registration in packages/modules/widgets/"),
            ));
            return;
        }
        if segs.len() == 1 && segs[0] == "unsafe" {
            if let Some(tokens) = nested_group {
                self.inspect_nested_meta_list(tokens, false);
            }
            return;
        }
        if segs.len() == 1 && segs[0] == "cfg_attr" {
            if let Some(tokens) = nested_group {
                self.inspect_nested_meta_list(tokens, true);
            }
            return;
        }
        if segs.first().is_some_and(|s| BANNED_CRATES.contains(&s.as_str()))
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
    }

    /// Recursively parses comma-separated attribute metas inside `#[unsafe(...)]` or
    /// `#[cfg_attr(pred, ...)]`, supporting Rust 2024 `unsafe(...)` keyword wrappers.
    fn inspect_nested_meta_list(&mut self, tokens: TokenStream, skip_first: bool) {
        let parser = |input: ParseStream<'_>| -> syn::Result<()> {
            let mut item_index = 0usize;
            while !input.is_empty() {
                let (segs, line, group) = parse_one_attr_meta(input)?;
                if !skip_first || item_index > 0 {
                    self.inspect_attr_path_and_group(&segs, line, group);
                }
                item_index += 1;
                if input.peek(Token![,]) {
                    let _: Token![,] = input.parse()?;
                } else if !input.is_empty() {
                    // Consume any unexpected trailing tokens up to next comma so we keep scanning.
                    while !input.is_empty() && !input.peek(Token![,]) {
                        let _: TokenTree = input.parse()?;
                    }
                    if input.peek(Token![,]) {
                        let _: Token![,] = input.parse()?;
                    }
                }
            }
            Ok(())
        };
        let _ = parser.parse2(tokens);
    }

    fn check_root_use_tree(&mut self, tree: &UseTree) {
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
            UseTree::Rename(r) => {
                let ident = r.ident.to_string();
                if BANNED_CRATES.contains(&ident.as_str()) {
                    self.violations.push(Violation::new(
                        self.rel,
                        r.ident.span().start().line,
                        &ident,
                        format!(
                            "forbidden static-init registry import `{ident}` in packages/modules/widgets/"
                        ),
                    ));
                }
            }
            UseTree::Group(g) => {
                for item in &g.items {
                    self.check_root_use_tree(item);
                }
            }
            UseTree::Glob(_) => {}
        }
    }
}

/// Parses one attribute meta item (`path`, `path = expr`, or `path(...)`) using `Ident::parse_any`
/// so Rust 2024 `unsafe(...)` wrappers parse cleanly inside `#[cfg_attr(...)]`.
fn parse_one_attr_meta(input: ParseStream<'_>) -> syn::Result<(Vec<String>, usize, Option<TokenStream>)> {
    let _ = input.parse::<Option<Token![::]>>()?;
    let first = Ident::parse_any(input)?;
    let line = first.span().start().line;
    let mut segs = vec![first.to_string()];
    while input.peek(Token![::]) {
        let _: Token![::] = input.parse()?;
        let seg = Ident::parse_any(input)?;
        segs.push(seg.to_string());
    }
    let mut nested_group = None;
    if input.peek(Token![=]) {
        let _: Token![=] = input.parse()?;
        while !input.is_empty() && !input.peek(Token![,]) {
            let _: TokenTree = input.parse()?;
        }
    } else if input.peek(syn::token::Paren) {
        let group: Group = input.parse()?;
        if group.delimiter() == Delimiter::Parenthesis {
            nested_group = Some(group.stream());
        }
    }
    Ok((segs, line, nested_group))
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
        let nested_group = match &attr.meta {
            syn::Meta::List(list) => Some(list.tokens.clone()),
            _ => None,
        };
        self.inspect_attr_path_and_group(&segs, line, nested_group);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.check_banned_crate_path(path);
        visit::visit_path(self, path);
    }

    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        self.check_root_use_tree(&item.tree);
        visit::visit_item_use(self, item);
    }

    fn visit_item_extern_crate(&mut self, item: &'ast ItemExternCrate) {
        let ident = item.ident.to_string();
        if BANNED_CRATES.contains(&ident.as_str()) {
            self.violations.push(Violation::new(
                self.rel,
                item.ident.span().start().line,
                &ident,
                format!(
                    "forbidden static-init registry `extern crate {ident}` in packages/modules/widgets/"
                ),
            ));
        }
        visit::visit_item_extern_crate(self, item);
    }
}

/// Enforces `widgets-appex-lean-dag`:
/// 1. `nativeview-widgets` and `nativeview-widgets-dioxus` (default features, normal dependencies) have zero
///    direct or transitive dependency on `skia-safe`, `taffy`, `subsecond`, `memmap2`,
///    `libloading`, `tokio`, `hyper`, or `serde_json` across iOS, macOS, Linux, Windows, and wasm.
/// 2. `nativeview-gauge`, `nativeview-progress`, `nativeview-date-text`, `nativeview-toggle` (and all their `-web` / `-skia`
///    or future leaves) have zero direct or transitive dependency on `nativeview-widgets`,
///    `nativeview-widgets-dioxus`, or `nativeview-widgets-web` (or any crate under `packages/modules/widgets`).
pub fn check_widgets_appex_lean_dag(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut found_appex_roots: BTreeSet<&str> = BTreeSet::new();
    let mut found_primitives: BTreeSet<&str> = BTreeSet::new();

    for pkg in graph.workspace().iter() {
        let name = pkg.name();
        let dir = workspace_rel_dir(&pkg);
        let is_non_web_widget = dir.as_deref().is_some_and(|d| {
            (d == "packages/modules/widgets" || d.starts_with("packages/modules/widgets/"))
                && d != "packages/modules/widgets/web"
                && !d.starts_with("packages/modules/widgets/web/")
                && d != "packages/modules/widgets/macros"
        });
        if APPEX_LEAN_ROOTS.contains(&name) || is_non_web_widget {
            if APPEX_LEAN_ROOTS.contains(&name) {
                found_appex_roots.insert(name);
            }
            let chains = default_normal_transitive_chains(
                graph,
                pkg.id(),
                APPEX_TARGET_HOST_PAIRS,
                &mut violations,
            );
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
            // Native `.appex` targets must also pull zero wasm/web-sys crates.
            let native_pairs: Vec<(&'static str, &'static str)> = APPEX_TARGET_HOST_PAIRS
                .iter()
                .copied()
                .filter(|(t, _)| !t.starts_with("wasm32-"))
                .collect();
            for (dep_id, chain) in
                default_normal_transitive_chains(graph, pkg.id(), &native_pairs, &mut violations)
            {
                let Ok(dep) = graph.metadata(dep_id) else {
                    continue;
                };
                if APPEX_BANNED_NATIVE_ONLY_DEPS.contains(&dep.name()) {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        chain.join(" -> "),
                        format!(
                            "Native `.appex` crate `{name}` must have zero normal dependency on \
                             web-only crate `{}` (`widgets-appex-lean-dag`)",
                            dep.name()
                        ),
                    ));
                }
            }
        }

        let is_non_widget_module = PRIMITIVE_MODULE_CRATES.contains(&name)
            || dir.as_deref().is_some_and(|d| {
                d.starts_with("packages/modules/")
                    && d != "packages/modules/widgets"
                    && !d.starts_with("packages/modules/widgets/")
            });
        if is_non_widget_module {
            if PRIMITIVE_MODULE_CRATES.contains(&name) {
                found_primitives.insert(name);
            }
            for (dep_id, chain) in target_agnostic_chains(graph, pkg.id()) {
                let Ok(dep) = graph.metadata(dep_id) else {
                    continue;
                };
                let dep_under_widgets = workspace_rel_dir(&dep).is_some_and(|d| {
                    d == "packages/modules/widgets" || d.starts_with("packages/modules/widgets/")
                });
                if FORBIDDEN_WIDGET_DEPS.contains(&dep.name()) || dep_under_widgets {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        chain.join(" -> "),
                        format!(
                            "Capability module crate `{name}` must have zero dependency on widget crate `{}` (`widgets-appex-lean-dag`)",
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
/// `StandardFeatures::Default` and `include_dev = false` across every `(target, host)` pair.
fn default_normal_transitive_chains<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
    pairs: &[(&'static str, &'static str)],
    violations: &mut Vec<Violation>,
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

    let mut active_ids: BTreeSet<&'g PackageId> = BTreeSet::new();
    active_ids.insert(root_pkg.id());

    for &(target_triple, host_triple) in pairs {
        let mut opts = CargoOptions::new();
        opts.set_include_dev(false)
            .set_initials_platform(InitialsPlatform::Standard)
            .set_target_platform(platform_spec(target_triple))
            .set_host_platform(platform_spec(host_triple));
        let cargo_set = match CargoSet::new(initials.clone(), features_only.clone(), &opts) {
            Ok(set) => set,
            Err(e) => {
                violations.push(Violation::new(
                    rel_manifest(&root_pkg),
                    1,
                    format!("{target_triple} / {host_triple}"),
                    format!(
                        "guppy CargoSet resolution failed for `{}` on ({target_triple}, {host_triple}): {e}",
                        root_pkg.name()
                    ),
                ));
                continue;
            }
        };
        for pid in cargo_set
            .target_features()
            .to_package_set()
            .package_ids(DependencyDirection::Forward)
        {
            active_ids.insert(pid);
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

/// Exposed for integration unit tests verifying manifest/source static-init detection.
pub fn check_manifest_for_test(rel: &str, text: &str) -> Vec<Violation> {
    let mut out = Vec::new();
    check_manifest(rel, text, &mut out);
    out
}

/// Exposed for integration unit tests verifying Rust source static-init detection.
pub fn check_rust_source_for_test(rel: &str, text: &str) -> Vec<Violation> {
    let mut out = Vec::new();
    check_rust_source(rel, text, &mut out);
    out
}
