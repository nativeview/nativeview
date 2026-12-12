use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use nativeview_guest_wasm::manifest::{
    parse_manifest_json, sha256_hex, verify_ed25519_signature,
};
use ring::signature::{Ed25519KeyPair, KeyPair};

use super::well_known::{
    DEFAULT_APP_ID, DEFAULT_APP_NAME, DEFAULT_SITE_URL, PLACEHOLDER_ANDROID_SHA256,
    PLACEHOLDER_APPLE_TEAM_ID, RouteStagingInput, WellKnownOptions, emit_well_known,
    parse_route_arg,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nv-xtask-well-known-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_fake_guest(
    dir: &Path,
    lib_name: &str,
    wasm_bytes: &[u8],
    br_bytes: Option<&[u8]>,
    table_hash: &str,
    required_modules: &[&str],
) {
    fs::create_dir_all(dir).expect("create staging dir");
    let wasm_name = format!("{lib_name}.wasm");
    fs::write(dir.join(&wasm_name), wasm_bytes).expect("write wasm");
    let wasm_br = br_bytes.map(|b| {
        let br_name = format!("{wasm_name}.br");
        fs::write(dir.join(&br_name), b).expect("write wasm.br");
        br_name
    });
    let sha = sha256_hex(wasm_bytes);
    let meta = serde_json::json!({
        "schema_version": 1,
        "guest_abi_version": 1,
        "table_schema_hash": table_hash,
        "app_id": format!("org.nativeview.{lib_name}"),
        "name": lib_name,
        "package": lib_name,
        "version": "0.1.0",
        "wasm": wasm_name,
        "sha256": sha,
        "size_bytes": wasm_bytes.len(),
        "wasm_br": wasm_br,
        "brotli_size_bytes": br_bytes.map(|b| b.len()),
        "profile": "release",
        "optimized": true,
        "required_modules": required_modules,
    });
    fs::write(
        dir.join("wasm-guest-meta.json"),
        serde_json::to_string_pretty(&meta).expect("serialize meta"),
    )
    .expect("write meta");
}

#[test]
fn emits_all_three_well_known_files_and_parses_with_guest_wasm_scanner() {
    let tmp = TempDir::new("e2e");
    let ks_stage = tmp.path().join("staging/kitchen-sink");
    let docs_stage = tmp.path().join("staging/docs-site");
    let out_dir = tmp.path().join("dist/docs");

    let ks_bytes = b"\0asm\x01\0\0\0kitchen-sink-payload";
    let ks_br = b"fake-br-ks";
    let docs_bytes = b"\0asm\x01\0\0\0docs-site-payload-longer";
    let docs_br = b"fake-br-docs";
    let table_hash = format!("0x{:016x}", nativeview_tables::tables::core_tables_schema_hash());

    write_fake_guest(
        &ks_stage,
        "nativeview_example_kitchen_sink",
        ks_bytes,
        Some(ks_br),
        &table_hash,
        &["haptics"],
    );
    write_fake_guest(
        &docs_stage,
        "nativeview_docs_site_cdylib",
        docs_bytes,
        Some(docs_br),
        &table_hash,
        &["camera", "charts"],
    );

    let summary = emit_well_known(&WellKnownOptions {
        out_dir: out_dir.clone(),
        site_url: DEFAULT_SITE_URL.to_owned(),
        app_id: DEFAULT_APP_ID.to_owned(),
        name: DEFAULT_APP_NAME.to_owned(),
        routes: vec![
            RouteStagingInput {
                prefix: "/examples/kitchen-sink".to_owned(),
                staging_dir: ks_stage,
                public_stem: Some("kitchen_sink".to_owned()),
            },
            RouteStagingInput {
                prefix: "/".to_owned(),
                staging_dir: docs_stage,
                public_stem: Some("docs_site".to_owned()),
            },
        ],
        apple_team_id: None,
        android_sha256: None,
        ed25519_signing_key: None,
    })
    .expect("emit well-known");

    assert_eq!(summary.routes_emitted, 2);
    assert!(!summary.signed);
    assert_eq!(summary.apple_team_id, PLACEHOLDER_APPLE_TEAM_ID);
    assert_eq!(summary.android_fingerprints, 1);

    // 1. Staged .wasm and .wasm.br artifacts match byte-for-byte.
    assert_eq!(fs::read(out_dir.join("companion/kitchen_sink.wasm")).unwrap(), ks_bytes);
    assert_eq!(fs::read(out_dir.join("companion/kitchen_sink.wasm.br")).unwrap(), ks_br);
    assert_eq!(fs::read(out_dir.join("companion/docs_site.wasm")).unwrap(), docs_bytes);
    assert_eq!(fs::read(out_dir.join("companion/docs_site.wasm.br")).unwrap(), docs_br);

    // 2. Generated nativeview.json parses cleanly through `nativeview-guest-wasm`'s `JsonScanner`.
    let manifest_bytes = fs::read(out_dir.join(".well-known/nativeview.json")).unwrap();
    let manifest = parse_manifest_json(&manifest_bytes).expect("parse_manifest_json");
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.app_id, "org.nativeview.docs");
    assert_eq!(manifest.guest_abi_version, 1);
    assert_eq!(
        manifest.table_schema_hash,
        Some(nativeview_tables::tables::core_tables_schema_hash())
    );
    assert_eq!(manifest.asset_base.as_deref(), Some("https://nativeview.org/"));
    assert_eq!(manifest.routes.len(), 2);

    let ks_route = manifest.match_route("/examples/kitchen-sink").expect("match kitchen-sink");
    assert_eq!(ks_route.wasm.url, "/companion/kitchen_sink.wasm");
    assert_eq!(ks_route.wasm.sha256, sha256_hex(ks_bytes));
    assert_eq!(ks_route.wasm.size_bytes, ks_bytes.len() as u64);
    assert_eq!(ks_route.wasm.ed25519_sig, None);

    let docs_route = manifest.match_route("/docs/modules/camera").expect("match docs fallback");
    assert_eq!(docs_route.prefix, "/");
    assert_eq!(docs_route.wasm.url, "/companion/docs_site.wasm");
    assert_eq!(docs_route.wasm.sha256, sha256_hex(docs_bytes));
    assert_eq!(docs_route.wasm.size_bytes, docs_bytes.len() as u64);

    assert!(manifest.required_modules.contains(&"camera".to_owned()));
    assert!(manifest.required_modules.contains(&"charts".to_owned()));
    assert!(manifest.optional_modules.contains(&"clipboard".to_owned()));
    assert_eq!(manifest.permissions.http_origins, vec!["https://nativeview.org"]);
    assert!(manifest.permissions.reasons.contains_key("camera"));

    // 3. Verify Apple AASA fallback placeholder & paths.
    let aasa: serde_json::Value = serde_json::from_slice(
        &fs::read(out_dir.join(".well-known/apple-app-site-association")).unwrap(),
    )
    .expect("parse AASA JSON");
    assert_eq!(
        aasa["applinks"]["details"][0]["appIDs"][0],
        format!("{PLACEHOLDER_APPLE_TEAM_ID}.org.nativeview.companion")
    );
    assert_eq!(
        aasa["applinks"]["details"][0]["paths"],
        serde_json::json!(["/docs/*", "/examples/*", "/open"])
    );

    // 4. Verify Android assetlinks.json fallback placeholder.
    let links: serde_json::Value = serde_json::from_slice(
        &fs::read(out_dir.join(".well-known/assetlinks.json")).unwrap(),
    )
    .expect("parse assetlinks JSON");
    assert_eq!(links[0]["target"]["package_name"], "org.nativeview.companion");
    assert_eq!(
        links[0]["target"]["sha256_cert_fingerprints"][0],
        PLACEHOLDER_ANDROID_SHA256
    );
}

#[test]
fn emits_signed_manifest_and_custom_apple_android_identifiers() {
    let tmp = TempDir::new("signed");
    let docs_stage = tmp.path().join("staging/docs");
    let out_dir = tmp.path().join("out");
    let wasm_bytes = b"\0asm\x01\0\0\0signed-docs";
    write_fake_guest(&docs_stage, "docs_guest", wasm_bytes, None, "0x0123456789abcdef", &[]);

    let seed = [0x42u8; 32];
    let keypair = Ed25519KeyPair::from_seed_unchecked(&seed).expect("ed25519 seed");
    let seed_b64 = base64::engine::general_purpose::STANDARD.encode(seed);
    let custom_fp =
        "aa:bb:cc:dd:ee:ff:00:11:22:33:44:55:66:77:88:99:aa:bb:cc:dd:ee:ff:00:11:22:33:44:55:66:77:88:99";

    let summary = emit_well_known(&WellKnownOptions {
        out_dir: out_dir.clone(),
        site_url: "https://nativeview.org/".to_owned(),
        app_id: DEFAULT_APP_ID.to_owned(),
        name: DEFAULT_APP_NAME.to_owned(),
        routes: vec![RouteStagingInput {
            prefix: "/".to_owned(),
            staging_dir: docs_stage,
            public_stem: Some("docs_site".to_owned()),
        }],
        apple_team_id: Some("ab12cd34ef".to_owned()),
        android_sha256: Some(custom_fp.to_owned()),
        ed25519_signing_key: Some(seed_b64),
    })
    .expect("signed emit");

    assert!(summary.signed);
    assert_eq!(summary.apple_team_id, "AB12CD34EF");

    let manifest =
        parse_manifest_json(&fs::read(out_dir.join(".well-known/nativeview.json")).unwrap())
            .expect("parse signed manifest");
    let sig = manifest.routes[0]
        .wasm
        .ed25519_sig
        .as_deref()
        .expect("ed25519_sig present");
    verify_ed25519_signature(
        keypair.public_key().as_ref(),
        sig,
        &manifest.app_id,
        "https://nativeview.org",
        "/",
        &manifest.routes[0].wasm.sha256,
    )
    .expect("signature verifies against public key");

    let aasa: serde_json::Value = serde_json::from_slice(
        &fs::read(out_dir.join(".well-known/apple-app-site-association")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        aasa["applinks"]["details"][0]["appIDs"][0],
        "AB12CD34EF.org.nativeview.companion"
    );

    let links: serde_json::Value = serde_json::from_slice(
        &fs::read(out_dir.join(".well-known/assetlinks.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        links[0]["target"]["sha256_cert_fingerprints"][0],
        custom_fp.to_ascii_uppercase()
    );
}

#[test]
fn rejects_sha_mismatch_and_invalid_route_args() {
    assert!(parse_route_arg("no-equals").is_err());
    assert!(parse_route_arg("relative=dist/a").is_err());
    assert!(parse_route_arg("/=dist/a:../escape").is_err());
    let parsed = parse_route_arg("/examples/kitchen-sink=dist/staging/ks:kitchen_sink")
        .expect("valid route arg");
    assert_eq!(parsed.prefix, "/examples/kitchen-sink");
    assert_eq!(parsed.staging_dir, PathBuf::from("dist/staging/ks"));
    assert_eq!(parsed.public_stem.as_deref(), Some("kitchen_sink"));

    let tmp = TempDir::new("tampered");
    let stage = tmp.path().join("stage");
    write_fake_guest(&stage, "app", b"\0asm\x01\0\0\0good", None, "0x1", &[]);
    // Tamper with wasm after metadata was generated.
    fs::write(stage.join("app.wasm"), b"\0asm\x01\0\0\0evil").unwrap();

    let err = emit_well_known(&WellKnownOptions {
        out_dir: tmp.path().join("out"),
        site_url: DEFAULT_SITE_URL.to_owned(),
        app_id: DEFAULT_APP_ID.to_owned(),
        name: DEFAULT_APP_NAME.to_owned(),
        routes: vec![RouteStagingInput {
            prefix: "/".to_owned(),
            staging_dir: stage,
            public_stem: None,
        }],
        apple_team_id: None,
        android_sha256: None,
        ed25519_signing_key: None,
    })
    .expect_err("tampered sha256 must fail");
    assert!(err.contains("sha256 mismatch"), "unexpected error: {err}");
}
