//! A temp-dir backend crate run through the real scanners: test-named files declared as plain
//! modules at any depth are production, `#[path]` and `include!` files are followed, undeclared
//! files are orphans.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_arch_invariants::placement::backend_allowlist::{check_backend_submodules, BackendSubmodule, SubmoduleKind};
use nativeview_arch_invariants::placement::backend_tree::{scan_backend_tree, BackendKind};
use nativeview_arch_invariants::placement::capability_names::{capability_tokens, check_capability_names, scan_backend_name_hits};
use nativeview_arch_invariants::placement::loc_ratchet::{check_loc_ceilings, measure_units_in, units_in_files};
use nativeview_arch_invariants::rust_modules::{conventional_roots, declared_files, DeclaredFile, RustFileKind, RustFileKinds};
use nativeview_arch_invariants::{DiskTree, SourceTree};

use super::reasons;

pub struct Fixture(PathBuf);

impl Fixture {
    pub fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("nv-placement-{name}-{}", std::process::id()));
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
/// `scan_backend_tree`: a nested `pool_tests.rs` behind a plain `mod`, a `#[path]` module, and an
/// undeclared `mod x_tests;` file are all seen.
#[test]
fn fixture_tree_classifies_by_module_tree() {
    let fx = Fixture::new(
        "tree",
        &[
            ("packages/backends/fake/Cargo.toml", "[package]\nname = \"fake\"\n"),
            ("packages/backends/fake/src/lib.rs", "mod gpu;\nmod plain_tests;\nmod plain_dir_tests;\n#[cfg(test)]\nmod lib_tests;\n#[cfg(test)]\nmod tests;\n#[cfg(test)]\nmod unit_suite;\n"),
            ("packages/backends/fake/src/plain_tests.rs", "fn a() {}\n"),
            ("packages/backends/fake/src/plain_dir_tests/mod.rs", "fn prod_in_test_dir() {}\n"),
            ("packages/backends/fake/src/lib_tests.rs", "fn golden_check() {}\n"),
            ("packages/backends/fake/src/tests/mod.rs", "mod sub;\n"),
            ("packages/backends/fake/src/tests/sub.rs", "fn select_check() {}\n"),
            ("packages/backends/fake/src/unit_suite/mod.rs", "fn button_check() {}\n"),
            ("packages/backends/fake/src/x_tests.rs", "fn orphan() {}\n"),
            ("packages/backends/fake/src/gpu/mod.rs", "mod pool_tests;\n#[path = \"probe_impl.rs\"]\nmod probe;\n#[cfg(test)]\n#[path = \"t/check.rs\"]\nmod check;\n"),
            ("packages/backends/fake/src/gpu/pool_tests.rs", "// hidden logic\nfn image_cache_evict() {}\nfn more() {}\n"),
            ("packages/backends/fake/src/gpu/probe_impl.rs", "mod inner;\n"),
            ("packages/backends/fake/src/gpu/inner.rs", "fn x() {}\n"),
            ("packages/backends/fake/src/gpu/t/check.rs", "fn tv_check() {}\n"),
            ("packages/backends/fake/src/gpu/hidden.rs", "fn hidden() {}\n"),
        ],
    );
    let files = ["packages/backends/fake/src/lib.rs"];
    let kinds = RustFileKinds::build(&fx.tree(), &conventional_roots("packages/backends/fake", files.into_iter()));
    let tree = scan_backend_tree(&fx.tree(), &kinds);
    let kind = |f: &str| tree.files.get(&format!("{SRC}{f}")).map(|f| f.kind);
    assert_eq!(kind("plain_tests.rs"), Some(RustFileKind::Production));
    assert_eq!(kind("plain_dir_tests/mod.rs"), Some(RustFileKind::Production));
    assert_eq!(kind("lib_tests.rs"), Some(RustFileKind::Test));
    assert_eq!(kind("tests/mod.rs"), Some(RustFileKind::Test));
    assert_eq!(kind("tests/sub.rs"), Some(RustFileKind::Test));
    assert_eq!(kind("unit_suite/mod.rs"), Some(RustFileKind::Test));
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
    ];
    let v = check_backend_submodules(&table, &tree, &[]);
    let at = |f: &str, needle: &str| v.iter().any(|v| v.path == format!("{SRC}{f}") && v.reason.contains(needle));
    assert!(at("plain_tests.rs", "test-named backend file is production"), "{:?}", reasons(&v));
    assert!(at("plain_dir_tests/", "test-named backend file is production"), "{:?}", reasons(&v));
    assert!(!v.iter().any(|v| v.path.ends_with("lib_tests.rs")), "a cfg(test) file is exempt: {:?}", reasons(&v));
    assert!(!v.iter().any(|v| v.path.ends_with("/tests/")), "a cfg(test) tests/ directory is exempt: {:?}", reasons(&v));
    assert!(!v.iter().any(|v| v.path.ends_with("/unit_suite/")), "any cfg(test) directory is exempt: {:?}", reasons(&v));
    assert!(at("x_tests.rs", "no `mod` declaration reaches"), "{:?}", reasons(&v));
    assert!(at("gpu/hidden.rs", "no `mod` declaration reaches"), "{:?}", reasons(&v));

    let tokens = capability_tokens(&["tv".to_string()]);
    let hits = scan_backend_name_hits(&fx.tree(), &tree, &tokens);
    let names: Vec<&str> = hits.iter().map(|h| h.name.as_str()).collect();
    assert!(names.contains(&"image_cache_evict"), "production test-named files are name-checked: {names:?}");
    assert!(!names.contains(&"tv_check") && !names.contains(&"golden_check"), "test files are not: {names:?}");
    assert!(!check_capability_names(&hits, &[]).is_empty());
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

/// Multi-language `packages/backends/*`: `BackendKind::Rust` crates keep full `BACKEND_SUBMODULES`,
/// `rust_modules`, and `CAPABILITY_NAMES` enforcement, while `BackendKind::Native` toolkits
/// (Swift/ObjC++/Kotlin/Dart/C++, even when they contain `src/main/...` or `src/test/.../*.rs`
/// fixtures) never trip Rust module-tree errors and are tracked by multi-language `BACKEND_PROD_LOC`.
#[test]
fn backend_kind_distinguishes_rust_and_native_backends() {
    let fx = Fixture::new(
        "backend-kind",
        &[
            ("packages/backends/skia-desktop/Cargo.toml", "[package]\nname = \"nativeview-backend-skia-desktop\"\n"),
            ("packages/backends/skia-desktop/src/lib.rs", "mod window;\n"),
            ("packages/backends/skia-desktop/src/window.rs", "// comment\npub fn run() {}\n"),
            ("packages/backends/apple/Package.swift", "// swift-tools-version: 5.9\n"),
            ("packages/backends/apple/NativeViewAppleHost.mm", "// header\nvoid mount() {\n  int x = 1;\n}\n"),
            ("packages/backends/apple/tests/apple_test.mm", "void test() {}\n"),
            ("packages/backends/compose/build.gradle.kts", "plugins { id(\"com.android.library\") }\n"),
            ("packages/backends/compose/src/main/kotlin/NvSurface.kt", "// doc\nfun draw() {}\nfun measure() {}\n"),
            ("packages/backends/compose/src/test/kotlin/NvSurfaceTest.kt", "fun t() {}\n"),
            ("packages/backends/compose/src/test/resources/export-specs/counter_card.rs", "fn fixture() {}\n"),
            ("packages/backends/flutter/pubspec.yaml", "name: nativeview_flutter\n"),
            ("packages/backends/flutter/lib/src/scene.dart", "void paint() {}\n"),
            ("packages/backends/flutter/lib/src/abi.generated.dart", "const int v = 1;\n"),
            ("packages/backends/flutter/test/scene_test.dart", "void main() {}\n"),
        ],
    );
    let source = fx.tree();
    let all_files = source.files_under("");
    let roots = conventional_roots("packages/backends/skia-desktop", all_files.iter().map(String::as_str));
    let kinds = RustFileKinds::build(&source, &roots);
    let tree = scan_backend_tree(&source, &kinds);

    assert_eq!(tree.kind_of("skia-desktop"), Some(BackendKind::Rust));
    assert_eq!(tree.kind_of("apple"), Some(BackendKind::Native));
    assert_eq!(tree.kind_of("compose"), Some(BackendKind::Native));
    assert_eq!(tree.kind_of("flutter"), Some(BackendKind::Native));
    assert_eq!(tree.crates.iter().map(String::as_str).collect::<Vec<_>>(), ["skia-desktop"]);
    assert_eq!(tree.rust_backends().collect::<Vec<_>>(), ["skia-desktop"]);
    assert_eq!(tree.native_backends().collect::<Vec<_>>(), ["apple", "compose", "flutter"]);
    assert!(
        tree.entries.iter().all(|(krate, _)| krate == "skia-desktop"),
        "native backend `src/main/...` must never enter Rust allowlist entries: {:?}",
        tree.entries
    );
    assert!(
        tree.files.keys().all(|rel| rel.starts_with("packages/backends/skia-desktop/")),
        "native backend test fixture `.rs` must never enter Rust backend files: {:?}",
        tree.files
    );

    let table = [
        BackendSubmodule {
            krate: "skia-desktop",
            path: "lib.rs",
            kind: SubmoduleKind::ExtensionInfra,
            why: "crate root wiring the desktop window loop and renderer",
        },
        BackendSubmodule {
            krate: "skia-desktop",
            path: "window.rs",
            kind: SubmoduleKind::PlatformGlue,
            why: "platform window creation and frame scheduling glue",
        },
    ];
    let v = check_backend_submodules(&table, &tree, &[]);
    assert!(v.is_empty(), "native backends must not trip Rust submodule checks: {:?}", reasons(&v));

    // Adding a BACKEND_SUBMODULES entry for a native backend fails clearly.
    let mut bad_table = table.to_vec();
    bad_table.push(BackendSubmodule {
        krate: "apple",
        path: "lib.rs",
        kind: SubmoduleKind::PlatformGlue,
        why: "invalid entry targeting a native non-Rust backend",
    });
    let v_bad = check_backend_submodules(&bad_table, &tree, &[]);
    assert!(
        v_bad.iter().any(|v| v.reason.contains("Rust backends only")),
        "native backend entry in BACKEND_SUBMODULES must fail: {:?}",
        reasons(&v_bad)
    );

    // Multi-language BACKEND_PROD_LOC measures both Rust and Native backends accurately.
    let units = units_in_files(&all_files, "packages/backends", "");
    let measured = measure_units_in(&source, &kinds, &all_files, &units);
    assert_eq!(measured.get("packages/backends/skia-desktop"), Some(&2));
    assert_eq!(measured.get("packages/backends/apple"), Some(&3));
    assert_eq!(measured.get("packages/backends/compose"), Some(&2));
    assert_eq!(measured.get("packages/backends/flutter"), Some(&1));

    let ceilings = &[
        ("packages/backends/skia-desktop", 2),
        ("packages/backends/apple", 3),
        ("packages/backends/compose", 2),
        ("packages/backends/flutter", 1),
    ];
    assert!(check_loc_ceilings("BACKEND_PROD_LOC", ceilings, &measured).is_empty());
    let over = check_loc_ceilings("BACKEND_PROD_LOC", &[("packages/backends/apple", 2)], &measured);
    assert!(over.iter().any(|v| v.path == "packages/backends/apple" && v.reason.contains("grew past its ceiling")));
    assert!(over.iter().any(|v| v.path == "packages/backends/compose" && v.reason.contains("no BACKEND_PROD_LOC ceiling")));
}

/// `[INV:backend-submodule-allowlist]` A top-level `src/<dir>/` whose `.rs` files are all
/// `#[cfg(test)]` is NOT exempt when it also contains non-`.rs` assets (e.g., shaders or scripts).
#[test]
fn cfg_test_dir_with_non_rs_asset_is_not_exempt() {
    let fx = Fixture::new(
        "non-rs-asset-in-test-dir",
        &[
            ("packages/backends/fake/Cargo.toml", "[package]\nname = \"fake\"\n"),
            ("packages/backends/fake/src/lib.rs", "#[cfg(test)]\nmod tests;\n#[cfg(test)]\nmod pure_tests;\n"),
            ("packages/backends/fake/src/tests/mod.rs", "fn check() {}\n"),
            ("packages/backends/fake/src/tests/embed.wgsl", "@fragment fn main() {}\n"),
            ("packages/backends/fake/src/pure_tests/mod.rs", "fn pure() {}\n"),
        ],
    );
    let files = ["packages/backends/fake/src/lib.rs"];
    let kinds = RustFileKinds::build(&fx.tree(), &conventional_roots("packages/backends/fake", files.into_iter()));
    let tree = scan_backend_tree(&fx.tree(), &kinds);
    assert!(tree.non_rs_dirs.contains(&("fake".to_string(), "tests/".to_string())));
    assert!(!tree.non_rs_dirs.contains(&("fake".to_string(), "pure_tests/".to_string())));

    let table = [entry("lib.rs", SubmoduleKind::ExtensionInfra)];
    let v = check_backend_submodules(&table, &tree, &[]);
    assert!(
        v.iter().any(|v| v.path == format!("{SRC}tests/") && v.reason.contains("unknown backend submodule")),
        "cfg(test) dir with non-.rs asset must not be exempt: {:?}",
        reasons(&v)
    );
    assert!(
        !v.iter().any(|v| v.path == format!("{SRC}pure_tests/")),
        "pure cfg(test) dir without non-.rs assets remains exempt: {:?}",
        reasons(&v)
    );
}
