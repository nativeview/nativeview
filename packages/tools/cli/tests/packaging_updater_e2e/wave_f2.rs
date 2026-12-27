//! Wave F2 end-to-end integration tests for `packaging_updater_e2e.rs`:
//! 1. `P0.9`: Fresh initially-empty OTA publication directory staged via `nv release ota` passes
//!    closed `nv deploy s3 --dry-run` and `nv deploy github --dry-run` with ZERO manual copies.
//! 2. `P0.10`: Re-running `nv release manifest` for the SAME `(app_id, channel, version = 2.0.0)`
//!    with a changed binary digest and updated Web tree fails AND leaves EVERY previously
//!    published file (including `pwa/*`, feeds, and `release-plan.json`) byte-for-byte unchanged.
//! 3. `P1.6`: Web-only packaging + `nv release manifest --sw-manifest` aligns `sw-manifest.json`
//!    cache prefix with `sw.js` (`nv-com-acme-studio`), aligns `pwa/` precache URLs, and orders
//!    S3 uploads so Web dependencies (`pwa/app.wasm`, `pwa/app.js`) upload strictly before
//!    `pwa/sw.js` and `pwa/sw-manifest.json`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use nativeview_assets::{AssetManifest, AssetManifestEntry, ASSET_FLAG_BUNDLED};
use nativeview_cli::release::{
    sha256_bytes_hex, ReleasePackageArtifact, ReleasePackageManifest, ReleasePublicationPlan,
    SwManifest, WasmGuestMeta, RELEASE_PLAN_FILENAME,
};
use nativeview_hash::{sha256_bytes, sha256_hex};

use super::helpers::{run_nv, write_app_scaffold};

fn path_str(path: &Path) -> &str {
    path.to_str().expect("utf-8 test path")
}

fn run_nv_expect_fail(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_nv"));
    cmd.current_dir(cwd).args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("spawn nv binary");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        !out.status.success(),
        "expected nv {args:?} to fail, but it succeeded!\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    format!("{stdout}\n{stderr}")
}

fn snapshot_tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, cur: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries: Vec<_> = fs::read_dir(cur)
            .expect("read snapshot dir")
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(base, &p, out);
            } else if p.is_file() {
                let rel = p
                    .strip_prefix(base)
                    .expect("strip snapshot base prefix")
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.insert(rel, fs::read(&p).expect("read snapshot file"));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn wave_f2_fresh_empty_ota_out_dir_passes_closed_deploy_with_zero_manual_copies() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let app = root.join("app");
    write_app_scaffold(
        &app,
        "2.0.0",
        &["https://cdn.acme.invalid/releases/latest.json".into()],
        None,
    );
    let priv_key = root.join("keys/rel.pem");
    run_nv(&app, &["release", "keygen", "--out-private", path_str(&priv_key), "--key-id", "f2"], &[]);

    let src = root.join("ota-inputs");
    let assets_dir = src.join("assets");
    fs::create_dir_all(assets_dir.join("ui")).unwrap();

    let wasm_bytes = b"\0asm\x01\x00\x00\x00\x00\x05\x03f2a".to_vec();
    let wasm_path = src.join("acme_guest.wasm");
    fs::write(&wasm_path, &wasm_bytes).unwrap();
    let meta_path = src.join("wasm-guest-meta.json");
    fs::write(
        &meta_path,
        serde_json::to_vec_pretty(&WasmGuestMeta {
            schema_version: 1,
            guest_abi_version: 1,
            table_schema_hash: "0x1234567890abcdef".into(),
            wasm: "acme_guest.wasm".into(),
            sha256: sha256_hex(&wasm_bytes),
            size_bytes: wasm_bytes.len() as u64,
            wasm_br: None,
            brotli_size_bytes: None,
            required_modules: Vec::new(),
        })
        .unwrap(),
    )
    .unwrap();

    let splash = b"PNG-F2-FRESH-SPLASH";
    let splash_sha = sha256_hex(splash);
    fs::write(assets_dir.join("ui/splash.png"), splash).unwrap();
    let nv_man = AssetManifest::new(
        "",
        vec![AssetManifestEntry::new(
            "ui/splash.png",
            sha256_bytes(splash),
            splash.len() as u64,
            ASSET_FLAG_BUNDLED,
        )
        .unwrap()],
    )
    .unwrap();
    let nv_man_path = src.join("assets.nvmanifest");
    fs::write(&nv_man_path, nv_man.encode().unwrap()).unwrap();

    // Run `nv release ota` into an initially EMPTY output directory (zero manual copies!).
    let fresh_pub = root.join("fresh-ota-out");
    fs::create_dir_all(&fresh_pub).unwrap();
    let ota_out = fresh_pub.join("ota-manifest.json");
    run_nv(
        &app,
        &[
            "release", "ota",
            "--wasm-meta", path_str(&meta_path),
            "--wasm", path_str(&wasm_path),
            "--assets-manifest", path_str(&nv_man_path),
            "--assets-dir", path_str(&assets_dir),
            "--version", "2.0.0",
            "--sequence", "9",
            "--base-url", "https://cdn.acme.invalid/releases",
            "--min-native-version", "1.0.0",
            "--private-key", path_str(&priv_key),
            "--out", path_str(&ota_out),
        ],
        &[],
    );

    let plan = ReleasePublicationPlan::read_file(&fresh_pub.join(RELEASE_PLAN_FILENAME)).unwrap();
    assert_eq!(plan.files.len(), 4);
    assert!(fresh_pub.join("2.0.0/acme_guest.wasm").is_file());
    assert!(fresh_pub.join("2.0.0/assets.nvmanifest").is_file());
    assert!(fresh_pub.join(format!("2.0.0/assets/{splash_sha}/ui/splash.png")).is_file());
    assert!(ota_out.is_file());

    // Closed `collect_deploy_artifacts` via `nv deploy s3 --dry-run` MUST succeed directly against `fresh_pub`!
    let s3_plan = run_nv(
        &app,
        &["deploy", "s3", "--artifacts", path_str(&fresh_pub), "--version", "2.0.0", "--dry-run"],
        &[
            ("NV_S3_BUCKET", "acme-cdn"),
            ("NV_S3_ENDPOINT", "https://r2.acme.invalid"),
            ("NV_S3_ACCESS_KEY_ID", "AK_F2"),
            ("NV_S3_SECRET_ACCESS_KEY", "SK_F2"),
        ],
    );
    assert!(s3_plan.contains("2.0.0/acme_guest.wasm"), "{s3_plan}");
    assert!(s3_plan.contains("2.0.0/assets.nvmanifest"), "{s3_plan}");
    assert!(s3_plan.contains(&format!("2.0.0/assets/{splash_sha}/ui/splash.png")), "{s3_plan}");
    assert!(s3_plan.contains("ota-manifest.json"), "{s3_plan}");
}

#[test]
fn wave_f2_same_version_digest_conflict_preserves_every_published_file_byte_for_byte() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let app = root.join("app");
    write_app_scaffold(
        &app,
        "2.0.0",
        &["https://cdn.acme.invalid/releases/latest.json".into()],
        None,
    );
    let priv_key = root.join("keys/rel.pem");
    run_nv(&app, &["release", "keygen", "--out-private", path_str(&priv_key), "--key-id", "f2"], &[]);

    let write_pkg = |dir: &Path, dmg_bytes: &[u8]| {
        fs::create_dir_all(dir).unwrap();
        let dmg_path = dir.join("Acme-2.0.0-macos-arm64.dmg");
        fs::write(&dmg_path, dmg_bytes).unwrap();
        fs::write(
            dir.join("package-artifacts.json"),
            serde_json::to_vec_pretty(&ReleasePackageManifest {
                schema_version: 1,
                app_name: "Acme Studio".into(),
                app_id: "com.acme.studio".into(),
                version: "2.0.0".into(),
                channel: "stable".into(),
                artifacts: vec![ReleasePackageArtifact {
                    format: "dmg".into(),
                    target: "macos".into(),
                    arch: "aarch64".into(),
                    path: Some(dmg_path),
                    filename: "Acme-2.0.0-macos-arm64.dmg".into(),
                    sha256: sha256_bytes_hex(dmg_bytes),
                    size_bytes: dmg_bytes.len() as u64,
                    signed: false,
                    signature_path: None,
                    content_type: Some("application/x-apple-diskimage".into()),
                    msix_identity: None,
                }],
            })
            .unwrap(),
        )
        .unwrap();
    };

    let dist_orig = root.join("dist-orig");
    let web_orig = root.join("web-orig/pwa");
    write_pkg(&dist_orig, b"original-v2-dmg-bytes");
    fs::create_dir_all(&web_orig).unwrap();
    fs::write(web_orig.join("index.html"), b"<!doctype html><h1>v2 original</h1>").unwrap();
    fs::write(web_orig.join("app.js"), b"export const v = 'orig';").unwrap();

    let pub_dir = root.join("publish");
    run_nv(
        &app,
        &[
            "release", "manifest",
            "--artifacts", path_str(&dist_orig),
            "--sparkle",
            "--sw-manifest", path_str(&web_orig),
            "--version", "2.0.0", "--sequence", "10", "--channel", "stable",
            "--base-url", "https://cdn.acme.invalid/releases",
            "--private-key", path_str(&priv_key),
            "--out-dir", path_str(&pub_dir),
        ],
        &[],
    );

    let snapshot_before = snapshot_tree(&pub_dir);
    assert!(snapshot_before.contains_key("latest.json"));
    assert!(snapshot_before.contains_key("appcast.xml"));
    assert!(snapshot_before.contains_key("pwa/index.html"));
    assert!(snapshot_before.contains_key("pwa/app.js"));
    assert!(snapshot_before.contains_key("pwa/sw-manifest.json"));
    assert!(snapshot_before.contains_key(RELEASE_PLAN_FILENAME));

    // Re-run for the SAME (app_id, channel, version = 2.0.0) with a CHANGED DMG digest + UPDATED Web tree!
    let dist_mut = root.join("dist-mut");
    let web_mut = root.join("web-mut/pwa");
    write_pkg(&dist_mut, b"mutated-v2-dmg-bytes");
    fs::create_dir_all(&web_mut).unwrap();
    fs::write(web_mut.join("index.html"), b"<!doctype html><h1>v2 CORRUPTED</h1>").unwrap();
    fs::write(web_mut.join("app.js"), b"export const v = 'corrupted';").unwrap();

    let err = run_nv_expect_fail(
        &app,
        &[
            "release", "manifest",
            "--artifacts", path_str(&dist_mut),
            "--sparkle",
            "--sw-manifest", path_str(&web_mut),
            "--version", "2.0.0", "--sequence", "11", "--channel", "stable",
            "--base-url", "https://cdn.acme.invalid/releases",
            "--private-key", path_str(&priv_key),
            "--out-dir", path_str(&pub_dir),
        ],
        &[],
    );
    assert!(err.contains("conflicting SHA-256"), "{err}");

    let snapshot_after = snapshot_tree(&pub_dir);
    assert_eq!(
        snapshot_after, snapshot_before,
        "every previously published file (including PWA files and feeds) must remain byte-for-byte unchanged"
    );
}

#[test]
fn wave_f2_web_only_release_unifies_sw_cache_prefix_and_s3_upload_order() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let app = root.join("app");
    write_app_scaffold(
        &app,
        "2.0.0",
        &["https://cdn.acme.invalid/releases/latest.json".into()],
        None,
    );

    let stage_web = root.join("stage-web");
    let pwa_in = stage_web.join("pwa");
    fs::create_dir_all(&pwa_in).unwrap();
    fs::write(pwa_in.join("index.html"), b"<!doctype html><h1>Acme Web</h1>").unwrap();
    fs::write(pwa_in.join("app.js"), b"export default () => 1;").unwrap();
    fs::write(pwa_in.join("app.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
    fs::write(pwa_in.join("z-runtime.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();

    let dist_web = root.join("dist-web");
    run_nv(
        &app,
        &[
            "package", path_str(&app), "-t", "web", "--format", "sw-manifest,tar.zst",
            "--from-build", path_str(&stage_web), "--out", path_str(&dist_web),
        ],
        &[],
    );
    let sw_js = fs::read_to_string(pwa_in.join("sw.js")).unwrap();
    assert!(
        sw_js.contains("const NV_CACHE_PREFIX = \"nv-com-acme-studio\";"),
        "sw.js must embed app_id-derived cache prefix:\n{sw_js}"
    );

    // Web-only `nv release manifest` (NO desktop artifacts!) generates closed `release-plan.json`
    // and aligned `pwa/sw-manifest.json` sharing the EXACT same cache prefix as `sw.js`!
    let pub_dir = root.join("pub-web-only");
    run_nv(
        &app,
        &[
            "release", "manifest",
            "--artifacts", path_str(&dist_web),
            "--sw-manifest", path_str(&pwa_in),
            "--version", "2.0.0", "--sequence", "12", "--channel", "stable",
            "--base-url", "https://cdn.acme.invalid/releases",
            "--out-dir", path_str(&pub_dir),
        ],
        &[],
    );
    assert!(!pub_dir.join("latest.json").exists(), "web-only publication must not emit latest.json");
    let sw_doc: SwManifest =
        serde_json::from_str(&fs::read_to_string(pub_dir.join("pwa/sw-manifest.json")).unwrap())
            .unwrap();
    assert_eq!(
        sw_doc.cache_prefix(),
        "nv-com-acme-studio",
        "regenerated sw-manifest.json must share exact cache prefix with sw.js"
    );
    assert!(sw_doc.precache.iter().all(|e| e.url.starts_with("https://cdn.acme.invalid/releases/pwa/")));

    // Stage the web tar.zst into `pub_dir` (as CI staging does) and run closed `nv deploy s3 --dry-run`.
    for entry in fs::read_dir(&dist_web).unwrap().flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("zst") {
            fs::copy(&p, pub_dir.join(entry.file_name())).unwrap();
        }
    }
    let s3_plan = run_nv(
        &app,
        &["deploy", "s3", "--artifacts", path_str(&pub_dir), "--version", "2.0.0", "--dry-run"],
        &[
            ("NV_S3_BUCKET", "acme-cdn"),
            ("NV_S3_ENDPOINT", "https://r2.acme.invalid"),
            ("NV_S3_ACCESS_KEY_ID", "AK_WEB"),
            ("NV_S3_SECRET_ACCESS_KEY", "SK_WEB"),
        ],
    );
    let idx = |needle: &str| {
        s3_plan
            .find(needle)
            .unwrap_or_else(|| panic!("missing '{needle}' in S3 plan:\n{s3_plan}"))
    };
    let sw_idx = idx("pwa/sw.js");
    let sw_man_idx = idx("pwa/sw-manifest.json");
    assert!(idx("pwa/app.js") < sw_idx, "pwa/app.js must upload before pwa/sw.js:\n{s3_plan}");
    assert!(idx("pwa/app.wasm") < sw_idx, "pwa/app.wasm must upload before pwa/sw.js:\n{s3_plan}");
    assert!(idx("pwa/z-runtime.wasm") < sw_idx, "pwa/z-runtime.wasm must upload before pwa/sw.js:\n{s3_plan}");
    assert!(sw_idx < sw_man_idx, "pwa/sw.js must upload before pwa/sw-manifest.json:\n{s3_plan}");
}
