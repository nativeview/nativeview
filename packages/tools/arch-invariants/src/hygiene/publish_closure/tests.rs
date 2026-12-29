use super::*;

#[test]
fn relative_path_escape_allows_in_crate_readme_and_rejects_parent_escape() {
    assert!(!relative_path_escapes_crate("src/lib.rs", "../README.md"));
    assert!(!relative_path_escapes_crate(
        "src/frontend/stack.rs",
        "../../tests/fixtures/realistic_hybrid.rs"
    ));
    assert!(relative_path_escapes_crate(
        "src/lib.rs",
        "../../modules/clipboard/src/spec.rs"
    ));
    assert!(relative_path_escapes_crate(
        "tests/e2e.rs",
        "../../../other/fixture.rs"
    ));
    assert!(relative_path_escapes_crate("src/lib.rs", "/etc/passwd"));
}

#[test]
fn detects_root_workspace_version_on_non_publishable_dep() {
    let toml = r#"
[workspace.dependencies]
nativeview-abi = { version = "0.1.0", path = "packages/core/abi" }
nativeview-test-support = { version = "0.1.0", path = "packages/tools/test-support" }
"#;
    let non_pub = BTreeSet::from(["nativeview-test-support".to_owned()]);
    let mut violations = Vec::new();
    check_root_workspace_dep_versions(toml, &non_pub, &mut violations);
    assert_eq!(violations.len(), 1);
    assert!(violations[0].snippet.contains("nativeview-test-support"));
}

#[test]
fn detects_build_rs_and_include_str_escapes() {
    let mut v_build = Vec::new();
    scan_build_rs_escapes(
        "packages/tools/cli/build.rs",
        r#"fn main() { let _ = std::path::Path::new("../../modules"); }"#,
        &mut v_build,
    );
    assert_eq!(v_build.len(), 1);

    let mut v_inc = Vec::new();
    scan_rust_include_and_path_escapes(
        "packages/core/codegen/tests/t.rs",
        "tests/t.rs",
        r#"
const OK: &str = include_str!("fixtures/spec.rs");
const BAD: &str = include_str!("../../../modules/clipboard/src/spec.rs");
#[path = "../../outside.rs"]
mod outside;
"#,
        &mut v_inc,
    );
    assert_eq!(v_inc.len(), 2);
}

#[test]
fn publish_closure_memo_partitions_by_rel_in_crate() {
    let src = r#"const F: &str = include_str!("../data.txt");"#;
    // Same `rel` and identical `src`, but different `rel_in_crate` depths:
    // depth 1 (`src/lib.rs` -> `../data.txt` stays at crate root) vs
    // depth 0 (`lib.rs` -> `../data.txt` escapes crate root).
    let ok = scan_rust_escapes_memoized("packages/demo/src/lib.rs", "src/lib.rs", src);
    assert!(ok.is_empty(), "expected in-crate relative include to pass, got {ok:?}");
    let escaped = scan_rust_escapes_memoized("packages/demo/src/lib.rs", "lib.rs", src);
    assert_eq!(escaped.len(), 1, "memo must not collide across distinct rel_in_crate values");
}
