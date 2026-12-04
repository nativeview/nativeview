use std::fs;
use std::path::PathBuf;

use super::*;

#[test]
fn parses_cargo_lock_and_wasm_bindgen_versions() {
    let lock = r#"
[[package]]
name = "other"
version = "1.0.0"

[[package]]
name = "wasm-bindgen"
version = "0.2.130"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "wasm-bindgen-backend"
version = "0.2.130"
"#;
    assert_eq!(
        parse_cargo_lock_version(lock, "wasm-bindgen").as_deref(),
        Some("0.2.130")
    );
    assert_eq!(parse_cargo_lock_version(lock, "missing-crate"), None);
    assert_eq!(
        parse_wasm_bindgen_version("wasm-bindgen 0.2.130\n").as_deref(),
        Some("0.2.130")
    );
    assert_eq!(parse_wasm_bindgen_version("wasm-bindgen"), None);
}

#[test]
fn publish_staged_bundle_is_atomic_cleans_dropped_stages_and_prunes_stale_after_manifest() {
    let root = std::env::temp_dir().join(format!(
        "nv-cli-web-shell-stage-test-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    let stage1 = root.join(".dev.staging-1");
    let stage2 = root.join(".dev.staging-2");
    let stage_dropped = root.join(".dev.staging-dropped");
    for stage in [&stage1, &stage2, &stage_dropped] {
        fs::create_dir_all(stage.join("snippets/s1")).unwrap();
        fs::write(stage.join("nativeview_web_shell.js"), "export default 1;\n").unwrap();
        fs::write(stage.join("nativeview_web_shell_bg.wasm"), b"\0asm\x01\0\0\0").unwrap();
        fs::write(stage.join("snippets/s1/a.js"), "export const x = 2;\n").unwrap();
    }
    // Precompressed derivatives must not alter the bundle hash.
    fs::write(stage2.join("nativeview_web_shell_bg.wasm.br"), b"compressed").unwrap();
    fs::write(stage2.join("nativeview_web_shell_bg.wasm.gz"), b"gzipped").unwrap();

    let h1 = hash_staged_bundle_dir(&stage1).unwrap();
    let h2 = hash_staged_bundle_dir(&stage2).unwrap();
    assert_eq!(h1.len(), 16);
    assert_eq!(h1, h2);

    // Dropping an unpublished StagedWebShellBundle must clean up its staging directory.
    {
        let unpublished = StagedWebShellBundle::from_existing_stage_dir(stage_dropped.clone())
            .expect("stage dropped");
        assert_eq!(unpublished.hash(), h1);
        assert!(stage_dropped.is_dir());
    }
    assert!(
        !stage_dropped.exists(),
        "Drop guard must remove unpublished staging directory"
    );

    // Publish first bundle.
    let out_dir = root.join("pkg/dev");
    let staged1 = StagedWebShellBundle::from_existing_stage_dir(stage1.clone()).unwrap();
    let published1 = publish_staged_bundle(staged1, &out_dir).unwrap();
    assert_eq!(published1, out_dir.join(&h1));
    assert!(!stage1.exists(), "staging dir moved into out_dir/<hash>");
    assert!(published1.join("nativeview_web_shell.js").is_file());
    assert!(published1.join("nativeview_web_shell_bg.wasm").is_file());
    let manifest1: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest1["js"].as_str(),
        Some(format!("{h1}/nativeview_web_shell.js").as_str())
    );

    // Re-publishing an identical hash is idempotent and removes the duplicate stage dir.
    let staged_dup = StagedWebShellBundle::from_existing_stage_dir(stage2.clone()).unwrap();
    let published_dup = publish_staged_bundle(staged_dup, &out_dir).unwrap();
    assert_eq!(published_dup, out_dir.join(&h1));
    assert!(!stage2.exists(), "duplicate stage dir cleaned up");

    // Publishing a new hash atomically updates manifest.json and prunes the old hash dir.
    let stage3 = root.join(".dev.staging-3");
    fs::create_dir_all(stage3.join("snippets/s1")).unwrap();
    fs::write(stage3.join("nativeview_web_shell.js"), "export default 2;\n").unwrap();
    fs::write(stage3.join("nativeview_web_shell_bg.wasm"), b"\0asm\x01\0\0\0").unwrap();
    fs::write(stage3.join("snippets/s1/a.js"), "export const x = 3;\n").unwrap();
    let staged3 = StagedWebShellBundle::from_existing_stage_dir(stage3.clone()).unwrap();
    let h3 = staged3.hash().to_owned();
    assert_ne!(h1, h3);

    let published3 = publish_staged_bundle(staged3, &out_dir).unwrap();
    assert_eq!(published3, out_dir.join(&h3));
    assert!(published3.join("nativeview_web_shell.js").is_file());
    assert!(
        !out_dir.join(&h1).exists(),
        "stale hash dir must be pruned after manifest.json update"
    );
    let manifest3: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest3["wasm"].as_str(),
        Some(format!("{h3}/nativeview_web_shell_bg.wasm").as_str())
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn real_build_web_shell_dev_bundle_stages_and_publishes_into_temp_out_dir() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .canonicalize()
        .expect("canonicalize repo root");

    let toolchain = match prepare_web_shell_toolchain(&repo_root) {
        Ok(tc) => tc,
        Err(err) => {
            // Allow graceful skip only if `wasm-bindgen` is genuinely unavailable on a minimal CI host.
            assert!(
                err.contains("not found") || err.contains("version"),
                "unexpected toolchain preflight failure: {err}"
            );
            return;
        }
    };

    let meta = cargo_env::load_cargo_metadata(None).expect("load workspace metadata");
    let temp_root = std::env::temp_dir().join(format!(
        "nv-cli-real-web-shell-dev-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let out_dir = temp_root.join("pkg/dev");
    let stale_dir = out_dir.join("000000000000dead");
    fs::create_dir_all(&stale_dir).expect("seed stale hash dir");
    fs::write(stale_dir.join("old.js"), "// stale").expect("write stale marker");

    let staged = stage_web_shell_dev_bundle(&repo_root, &meta.target_directory, &out_dir, &toolchain, &[])
        .expect("real stage_web_shell_dev_bundle must succeed");
    let expected_hash = staged.hash().to_owned();
    assert_eq!(expected_hash.len(), 16);
    // Staging must never mutate out_dir before publish.
    assert!(
        stale_dir.is_dir(),
        "staging must not delete existing live directories before publish"
    );

    let published =
        publish_staged_bundle(staged, &out_dir).expect("publish_staged_bundle must succeed");
    assert_eq!(published, out_dir.join(&expected_hash));
    assert!(
        published.join("nativeview_web_shell.js").is_file(),
        "expected JS glue in {}",
        published.display()
    );
    let wasm_bytes = fs::read(published.join("nativeview_web_shell_bg.wasm"))
        .expect("read published nativeview_web_shell_bg.wasm");
    assert!(
        wasm_bytes.starts_with(b"\0asm"),
        "published WASM artifact must carry valid WebAssembly magic header"
    );

    let manifest_raw =
        fs::read_to_string(out_dir.join("manifest.json")).expect("read published manifest.json");
    let manifest: serde_json::Value =
        serde_json::from_str(&manifest_raw).expect("parse manifest.json");
    assert_eq!(
        manifest["js"].as_str(),
        Some(format!("{expected_hash}/nativeview_web_shell.js").as_str())
    );
    assert_eq!(
        manifest["wasm"].as_str(),
        Some(format!("{expected_hash}/nativeview_web_shell_bg.wasm").as_str())
    );
    assert!(
        !stale_dir.exists(),
        "stale hash dir must be pruned after manifest.json is live"
    );

    let _ = fs::remove_dir_all(&temp_root);
}
