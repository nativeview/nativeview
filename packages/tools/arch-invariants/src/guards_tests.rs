//! [`super::REPO_GUARDS`] is complete: every `pub fn check_*` that reads the repository is
//! registered under its full `module::fn` path, and none has a signature the registry cannot
//! call.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::is_cfg_test_attr;

use super::REPO_GUARDS;

/// The registry's three call shapes (`repo_guards!` `idx` / `graph` / `policies`).
const GUARD_SHAPES: &[&[&str]] = &[&["&RepoIndex"], &["&PackageGraph"], &["&RepoIndex", "&[&Policy]"]];

/// Every `pub fn check_*` reachable from `src/lib.rs` by full module path (`placement::live::
/// check_host_prod_loc`), plus `pub use` re-exports of them (module path → target path).
#[derive(Default)]
struct CheckFns {
    /// Full path → parameter types with paths stripped (`&RepoIndex`).
    defined: BTreeMap<String, Vec<String>>,
    reexports: BTreeMap<String, String>,
}

fn type_shape(ty: &syn::Type) -> String {
    let raw = quote::ToTokens::to_token_stream(ty).to_string().replace(' ', "");
    regex::Regex::new(r"(\w+::)+").expect("regex").replace_all(&raw, "").into_owned()
}

fn join(module: &str, name: &str) -> String {
    if module.is_empty() { name.to_owned() } else { format!("{module}::{name}") }
}

impl CheckFns {
    fn walk_file(&mut self, file: &Path, module: &str) {
        let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let ast = syn::parse_file(&text).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let dir = file.parent().expect("dir");
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let child_dir = if matches!(stem, "lib" | "mod") { dir.to_path_buf() } else { dir.join(stem) };
        self.walk_items(&ast.items, module, dir, &child_dir);
    }

    fn walk_items(&mut self, items: &[syn::Item], module: &str, dir: &Path, child_dir: &Path) {
        for item in items {
            match item {
                syn::Item::Mod(m) if !is_cfg_test_attr(&m.attrs) => {
                    let name = m.ident.to_string();
                    let path = join(module, &name);
                    if let Some((_, content)) = &m.content {
                        self.walk_items(content, &path, dir, &child_dir.join(&name));
                        continue;
                    }
                    let explicit = m.attrs.iter().find(|a| a.path().is_ident("path")).and_then(|a| match &a.meta {
                        syn::Meta::NameValue(nv) => match &nv.value {
                            syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) => Some(dir.join(s.value())),
                            _ => None,
                        },
                        _ => None,
                    });
                    let file = explicit.unwrap_or_else(|| {
                        let flat = child_dir.join(format!("{name}.rs"));
                        if flat.exists() { flat } else { child_dir.join(&name).join("mod.rs") }
                    });
                    self.walk_file(&file, &path);
                }
                syn::Item::Fn(f) if !is_cfg_test_attr(&f.attrs) && matches!(f.vis, syn::Visibility::Public(_)) => {
                    let name = f.sig.ident.to_string();
                    if name.starts_with("check_") {
                        let params = f
                            .sig
                            .inputs
                            .iter()
                            .map(|arg| match arg {
                                syn::FnArg::Typed(t) => type_shape(&t.ty),
                                syn::FnArg::Receiver(_) => "self".to_owned(),
                            })
                            .collect();
                        self.defined.insert(join(module, &name), params);
                    }
                }
                syn::Item::Use(u) if matches!(u.vis, syn::Visibility::Public(_)) => {
                    self.reexport(module, &mut Vec::new(), &u.tree);
                }
                _ => {}
            }
        }
    }

    fn reexport(&mut self, module: &str, prefix: &mut Vec<String>, tree: &syn::UseTree) {
        match tree {
            syn::UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                self.reexport(module, prefix, &p.tree);
                prefix.pop();
            }
            syn::UseTree::Name(n) => self.alias(module, prefix, &n.ident, &n.ident),
            syn::UseTree::Rename(r) => self.alias(module, prefix, &r.ident, &r.rename),
            syn::UseTree::Group(g) => g.items.iter().for_each(|t| self.reexport(module, prefix, t)),
            syn::UseTree::Glob(_) => {}
        }
    }

    fn alias(&mut self, module: &str, prefix: &[String], ident: &syn::Ident, local: &syn::Ident) {
        let mut target: Vec<String> = match prefix.first().map(String::as_str) {
            Some("crate") => prefix[1..].to_vec(),
            Some("self") => module.split("::").filter(|s| !s.is_empty()).map(str::to_owned).chain(prefix[1..].iter().cloned()).collect(),
            _ => module.split("::").filter(|s| !s.is_empty()).map(str::to_owned).chain(prefix.iter().cloned()).collect(),
        };
        target.push(ident.to_string());
        self.reexports.insert(join(module, &local.to_string()), target.join("::"));
    }
}

fn scan() -> CheckFns {
    let mut fns = CheckFns::default();
    let lib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs");
    fns.walk_file(&lib, "");
    fns
}

/// Every `pub fn check_*` taking a `&RepoIndex` or `&PackageGraph` is registered under its full
/// path (its own, or a `pub use` re-export of it), and no such guard has a signature outside
/// the registry's shapes (a helper a guard calls with more inputs is not named `check_*`);
/// every registered name resolves to a guard.
#[test]
fn every_repo_guard_is_registered() {
    let fns = scan();
    let repo_guards: BTreeMap<&String, &Vec<String>> =
        fns.defined.iter().filter(|(_, params)| params.iter().any(|p| p.contains("RepoIndex") || p.contains("PackageGraph"))).collect();
    let odd: Vec<String> = repo_guards
        .iter()
        .filter(|(_, params)| !GUARD_SHAPES.iter().any(|shape| params.iter().map(String::as_str).eq(shape.iter().copied())))
        .map(|(path, params)| format!("{path}({})", params.join(", ")))
        .collect();
    assert!(odd.is_empty(), "guards with a signature REPO_GUARDS cannot call (use one of {GUARD_SHAPES:?}): {odd:?}");

    let registered: BTreeSet<String> = REPO_GUARDS.iter().map(|g| g.name.split_whitespace().collect()).collect();
    let resolve = |name: &String| fns.reexports.get(name).cloned().unwrap_or_else(|| name.clone());
    let unknown: Vec<&String> = registered.iter().filter(|name| !repo_guards.contains_key(&resolve(name))).collect();
    assert!(unknown.is_empty(), "REPO_GUARDS names no guard at these paths: {unknown:?}");
    let covered: BTreeSet<String> = registered.iter().map(resolve).collect();
    let missing: Vec<&&String> = repo_guards.keys().filter(|path| !covered.contains(**path)).collect();
    assert!(missing.is_empty(), "register these guards in REPO_GUARDS (src/guards.rs): {missing:?}");
    assert!(repo_guards.len() >= 60, "guard scan found only {} guards: is the walk stale?", repo_guards.len());
}

/// Mutation test: a guard with an extra parameter is reported, a re-export resolves, and a
/// same-named guard in another module is a different path.
#[test]
fn guard_scan_mutations() {
    let dir = std::env::temp_dir().join(format!("nve-guard-scan-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("a")).expect("dir");
    let write = |rel: &str, text: &str| std::fs::write(dir.join(rel), text).expect("write");
    write("lib.rs", "pub mod a; pub mod b;");
    write("a.rs", "#[path = \"a/inner.rs\"] mod inner; pub use inner::check_x;");
    write("a/inner.rs", "pub fn check_x(idx: &RepoIndex) {} pub fn check_odd(idx: &crate::RepoIndex, n: usize) {}");
    write("b.rs", "pub fn check_x(g: &guppy::PackageGraph) {} pub fn check_helper(v: &[u8]) {} #[cfg(test)] pub fn check_t(i: &RepoIndex) {}");
    let mut fns = CheckFns::default();
    fns.walk_file(&dir.join("lib.rs"), "");
    std::fs::remove_dir_all(&dir).ok();
    let paths: Vec<&str> = fns.defined.keys().map(String::as_str).collect();
    assert_eq!(paths, ["a::inner::check_odd", "a::inner::check_x", "b::check_helper", "b::check_x"]);
    assert_eq!(fns.defined["a::inner::check_odd"], ["&RepoIndex", "usize"], "an extra parameter is visible");
    assert_eq!(fns.defined["b::check_x"], ["&PackageGraph"]);
    assert_eq!(fns.reexports.get("a::check_x").map(String::as_str), Some("a::inner::check_x"));
}
