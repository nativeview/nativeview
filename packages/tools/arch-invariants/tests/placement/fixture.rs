//! A temp-dir backend crate run through the real scanners: test-named files declared as plain
//! modules at any depth are production, `#[path]` and `include!` files are followed, undeclared
//! files are orphans.

use std::fs;
use std::path::{Path, PathBuf};

use nve_arch_invariants::placement::backend_allowlist::{check_backend_submodules, BackendSubmodule, SubmoduleKind};
use nve_arch_invariants::placement::backend_tree::scan_backend_tree;
use nve_arch_invariants::placement::capability_names::{capability_tokens, check_capability_names, scan_backend_name_hits};
use nve_arch_invariants::placement::Slice;
use nve_arch_invariants::rust_modules::{conventional_roots, declared_files, DeclaredFile, RustFileKind, RustFileKinds};
use nve_arch_invariants::DiskTree;

use super::reasons;

pub struct Fixture(PathBuf);

impl Fixture {
    pub fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("nve-placement-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create fixture root");
        for (rel, text) in files {
            let path = dir.join(rel);
            fs::create_dir_all(path.parent().expect("file has a parent")).expect("create fixture dir");
            fs::write(&path, text).expect("write fixture file");
        }
        Self(dir)
    }

    pub fn root(&self) -> &Path {
        &self.0
    }

    pub fn tree(&self) -> DiskTree {
        DiskTree(self.0.clone())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const SRC: &str = "packages/backends/fake/src/";

fn entry(path: &'static str, kind: SubmoduleKind) -> BackendSubmodule {
    BackendSubmodule { krate: "fake", path, kind, why: "fixture entry with a long enough reason" }
}

/// [INV:backend-submodule-allowlist] [INV:backend-no-capability-names] mutation through
/// `scan_backend_tree`: a nested `pool_tests.rs` behind a plain `mod`, a `#[path]` module, an
/// undeclared `mod x_tests;` file and a growing Pending directory are all seen.
#[test]
fn fixture_tree_classifies_by_module_tree() {
    let fx = Fixture::new(
        "tree",
        &[
            ("packages/backends/fake/Cargo.toml", "[package]\nname = \"fake\"\n"),
            ("packages/backends/fake/src/lib.rs", "mod gpu;\nmod plain_tests;\n#[cfg(test)]\nmod lib_tests;\nmod pending;\n"),
            ("packages/backends/fake/src/plain_tests.rs", "fn a() {}\n"),
            ("packages/backends/fake/src/lib_tests.rs", "fn golden_check() {}\n"),
            ("packages/backends/fake/src/x_tests.rs", "fn orphan() {}\n"),
            ("packages/backends/fake/src/gpu/mod.rs", "mod pool_tests;\n#[path = \"probe_impl.rs\"]\nmod probe;\n#[cfg(test)]\n#[path = \"t/check.rs\"]\nmod check;\n"),
            ("packages/backends/fake/src/gpu/pool_tests.rs", "// hidden logic\nfn image_cache_evict() {}\nfn more() {}\n"),
            ("packages/backends/fake/src/gpu/probe_impl.rs", "mod inner;\n"),
            ("packages/backends/fake/src/gpu/inner.rs", "fn x() {}\n"),
            ("packages/backends/fake/src/gpu/t/check.rs", "fn tv_check() {}\n"),
            ("packages/backends/fake/src/gpu/hidden.rs", "fn hidden() {}\n"),
            ("packages/backends/fake/src/pending/mod.rs", "mod a;\n"),
            ("packages/backends/fake/src/pending/a.rs", "fn a() {}\nfn b() {}\n"),
        ],
    );
    let files = ["packages/backends/fake/src/lib.rs"];
    let kinds = RustFileKinds::build(&fx.tree(), &conventional_roots("packages/backends/fake", files.into_iter()));
    let tree = scan_backend_tree(&fx.tree(), &kinds);
    let kind = |f: &str| tree.files.get(&format!("{SRC}{f}")).map(|f| f.kind);
    assert_eq!(kind("plain_tests.rs"), Some(RustFileKind::Production));
    assert_eq!(kind("lib_tests.rs"), Some(RustFileKind::Test));
    assert_eq!(kind("gpu/pool_tests.rs"), Some(RustFileKind::Production), "a nested test-named file behind a plain mod is production");
    assert_eq!(kind("gpu/probe_impl.rs"), Some(RustFileKind::Production));
    assert_eq!(kind("gpu/inner.rs"), Some(RustFileKind::Production), "a #[path] file is mod-rs: its children sit beside it");
    assert_eq!(kind("gpu/t/check.rs"), Some(RustFileKind::Test));
    assert_eq!(kind("gpu/hidden.rs"), Some(RustFileKind::Unreached));
    assert_eq!(kind("x_tests.rs"), Some(RustFileKind::Unreached));
    assert_eq!(tree.files[&format!("{SRC}gpu/pool_tests.rs")].loc, 2, "comments are no LOC");

    let table = [
        entry("gpu/", SubmoduleKind::Rendering),
        entry("lib.rs", SubmoduleKind::ExtensionInfra),
        entry("pending/", SubmoduleKind::Pending { slice: Slice::S1, target: "nowhere", loc: 1 }),
    ];
    let v = check_backend_submodules(&table, &tree, &[]);
    let at = |f: &str, needle: &str| v.iter().any(|v| v.path == format!("{SRC}{f}") && v.reason.contains(needle));
    assert!(at("plain_tests.rs", "test-named backend file is production"), "{:?}", reasons(&v));
    assert!(!v.iter().any(|v| v.path.ends_with("lib_tests.rs")), "a cfg(test) file is exempt: {:?}", reasons(&v));
    assert!(at("x_tests.rs", "no `mod` declaration reaches"), "{:?}", reasons(&v));
    assert!(at("gpu/hidden.rs", "no `mod` declaration reaches"), "{:?}", reasons(&v));
    assert!(at("pending/", "grew past its ceiling"), "a Pending directory cannot grow: {:?}", reasons(&v));

    let tokens = capability_tokens(&["tv".to_string()]);
    let hits = scan_backend_name_hits(&fx.tree(), &tree, &tokens);
    let names: Vec<&str> = hits.iter().map(|h| h.name.as_str()).collect();
    assert!(names.contains(&"image_cache_evict"), "production test-named files are name-checked: {names:?}");
    assert!(!names.contains(&"tv_check") && !names.contains(&"golden_check"), "test files are not: {names:?}");
    assert!(!check_capability_names(&hits, &table, &[]).is_empty());
}

#[test]
fn declared_files_follow_rustc_resolution() {
    let ast: syn::File = syn::parse_quote! {
        mod flat;
        mod nested;
        #[path = "../shared/x.rs"] mod x;
        mod inline { mod deep; #[path = "p.rs"] mod p; }
        #[cfg(test)] mod t { mod helper; }
        include!("gen.rs");
    };
    let exists = |p: &str| p == "src/a/nested/mod.rs";
    let got = declared_files("src/a.rs", false, &ast.items, &exists);
    let file = |rel: &str, test: bool, mod_rs: bool| DeclaredFile { rel: rel.into(), test, mod_rs };
    assert_eq!(
        got,
        [
            file("src/a/flat.rs", false, false),
            file("src/a/nested/mod.rs", false, true),
            file("shared/x.rs", false, true),
            file("src/a/inline/deep.rs", false, false),
            file("src/a/inline/p.rs", false, true),
            file("src/a/t/helper.rs", true, false),
            file("src/gen.rs", false, true),
        ]
    );
    let lib: syn::File = syn::parse_quote! { mod a; };
    let root = declared_files("src/lib.rs", true, &lib.items, &|_| false);
    assert_eq!(root, [file("src/a.rs", false, false)]);
}
