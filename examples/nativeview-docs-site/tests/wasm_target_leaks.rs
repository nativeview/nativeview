//! Mechanical guard ensuring build-only / compile-time crates and features (`limn-hl`,
//! `serde_json`, `flate2` direct dep, and `compile`/`highlight-*` features of `nativeview-mdx`,
//! `nativeview-markdown`, and `nativeview-docs`) never silently leak into the `wasm32` hydration
//! bundle of `nativeview-docs-site`.
#![cfg(test)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical repo root")
}

fn cargo_tree_wasm32(extra_args: &[&str]) -> String {
    let output = Command::new("cargo")
        .current_dir(repo_root())
        .args([
            "tree",
            "--locked",
            "-p",
            "nativeview-docs-site",
            "--target",
            "wasm32-unknown-unknown",
            "--no-default-features",
            "--features",
            "web",
            "--edges",
            "normal",
            "-e",
            "features",
        ])
        .args(extra_args)
        .output()
        .expect("invoke cargo tree for wasm32 target-leak guard");
    assert!(
        output.status.success(),
        "cargo tree failed (status {}):\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("cargo tree stdout is UTF-8")
}

#[test]
fn wasm32_bundle_has_zero_build_only_crates_or_compile_features() {
    let tree = cargo_tree_wasm32(&[]);

    // Build-only crates must never appear in normal wasm32 dependencies.
    for forbidden_crate in ["limn-hl v", "serde_json v", "tree-sitter v"] {
        assert!(
            !tree.contains(forbidden_crate),
            "build-only crate `{forbidden_crate}` leaked into wasm32 normal dependencies of nativeview-docs-site!\n\
             Run `cargo tree -p nativeview-docs-site --target wasm32-unknown-unknown --no-default-features --features web --edges normal -i <crate>` to trace."
        );
    }

    // Compile-time parser/highlighter features must stay disabled on wasm32.
    for forbidden_feature in [
        "nativeview-mdx feature \"compile\"",
        "nativeview-mdx feature \"highlight-core\"",
        "nativeview-mdx feature \"highlight-full\"",
        "nativeview-markdown feature \"compile\"",
        "nativeview-markdown feature \"highlight-core\"",
        "nativeview-markdown feature \"highlight-full\"",
        "nativeview-docs feature \"compile\"",
        "nativeview-docs feature \"highlight-core\"",
        "nativeview-docs feature \"highlight-full\"",
    ] {
        assert!(
            !tree.contains(forbidden_feature),
            "compile-time feature `{forbidden_feature}` leaked into wasm32 normal dependencies of nativeview-docs-site!"
        );
    }

    // Direct dependencies of nativeview-docs-site on wasm32 must not include flate2.
    let direct = cargo_tree_wasm32(&["--depth", "1"]);
    assert!(
        !direct.contains("flate2 v"),
        "nativeview-docs-site must not directly depend on `flate2` on wasm32:\n{direct}"
    );
}

#[test]
fn mdx_compile_only_modules_and_code_refs_resolver_stay_gated() {
    let root = repo_root();

    let mdx_lib = fs::read_to_string(root.join("packages/framework/mdx/src/lib.rs"))
        .expect("read packages/framework/mdx/src/lib.rs");
    for module_decl in [
        "pub mod parser;",
        "pub mod frontmatter;",
        "pub mod stream;",
        "pub mod codegen;",
        "pub mod to_markdown;",
    ] {
        let needle = format!("#[cfg(feature = \"compile\")]\n{module_decl}");
        assert!(
            mdx_lib.contains(&needle),
            "expected `{module_decl}` in packages/framework/mdx/src/lib.rs to be gated behind `#[cfg(feature = \"compile\")]`"
        );
    }

    let code_refs = fs::read_to_string(root.join("packages/framework/mdx/src/api/code_refs/mod.rs"))
        .expect("read packages/framework/mdx/src/api/code_refs/mod.rs");
    assert!(
        code_refs.contains("#[cfg(all(feature = \"compile\", not(target_arch = \"wasm32\")))]\nmod ts_engine;"),
        "expected `ts_engine` in packages/framework/mdx/src/api/code_refs/mod.rs to be gated behind `compile` + non-wasm32"
    );
}

#[test]
fn companion_wasm_guest_has_zero_wasm_bindgen_or_js_sys() {
    let output = Command::new("cargo")
        .current_dir(repo_root())
        .args([
            "tree",
            "--locked",
            "-p",
            "nativeview-docs-site-cdylib",
            "--target",
            "wasm32-unknown-unknown",
            "--no-default-features",
            "--features",
            "wasm-guest",
            "--edges",
            "normal",
        ])
        .output()
        .expect("invoke cargo tree for companion wasm-guest leak guard");
    assert!(
        output.status.success(),
        "cargo tree failed (status {}):\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let tree = String::from_utf8(output.stdout).expect("cargo tree stdout is UTF-8");
    for forbidden in ["wasm-bindgen v", "js-sys v", "web-sys v", "nativeview-backend-web v"] {
        assert!(
            !tree.contains(forbidden),
            "browser crate `{forbidden}` leaked into Companion wasm-guest dependencies of nativeview-docs-site-cdylib!\n\
             Run `cargo tree -p nativeview-docs-site-cdylib --target wasm32-unknown-unknown --no-default-features --features wasm-guest -i <crate>` to trace."
        );
    }
}
