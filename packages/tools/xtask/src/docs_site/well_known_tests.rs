use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use nativeview_abi::MAX_GUEST_WASM_BYTES;
use nativeview_guest_wasm::manifest::{
    parse_manifest_json, sha256_hex, verify_ed25519_signature,
};
use ring::rand::SystemRandom;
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

fn wasm_fixture(name: &str) -> Vec<u8> {
    let len = u8::try_from(name.len()).unwrap();
    assert!(len < 127);
    let mut wasm = b"\0asm\x01\0\0\0".to_vec();
    wasm.extend_from_slice(&[0, len + 1, len]); // custom section and its name
    wasm.extend_from_slice(name.as_bytes());
    wasm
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

    let ks_bytes: &[u8] = &wasm_fixture("kitchen-sink-payload");
    let ks_br = b"fake-br-ks";
    let docs_bytes: &[u8] = &wasm_fixture("docs-site-payload-longer");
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

    // 3. Verify modern Apple AASA (no legacy iOS 9-12 apps/appID/paths keys) with bare /docs & /examples.
    let aasa: serde_json::Value = serde_json::from_slice(
        &fs::read(out_dir.join(".well-known/apple-app-site-association")).unwrap(),
    )
    .expect("parse AASA JSON");
    assert!(aasa["applinks"].get("apps").is_none(), "legacy apps key must be omitted");
    let detail = &aasa["applinks"]["details"][0];
    assert!(detail.get("appID").is_none(), "legacy appID key must be omitted");
    assert!(detail.get("paths").is_none(), "legacy paths key must be omitted");
    assert_eq!(
        detail["appIDs"][0],
        format!("{PLACEHOLDER_APPLE_TEAM_ID}.org.nativeview.companion")
    );
    assert_eq!(
        detail["components"],
        serde_json::json!([
            { "/": "/docs" },
            { "/": "/docs/*" },
            { "/": "/examples" },
            { "/": "/examples/*" },
            { "/": "/demos" },
            { "/": "/demos/*" },
            { "/": "/open" }
        ])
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
    let wasm_bytes: &[u8] = &wasm_fixture("signed-docs");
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
    write_fake_guest(&stage, "app", &wasm_fixture("good"), None, "0x1", &[]);
    // Tamper with wasm after metadata was generated.
    fs::write(stage.join("app.wasm"), wasm_fixture("evil")).unwrap();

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
    assert!(
        !tmp.path().join("out").exists(),
        "failed validation must not create or write partial files in out_dir"
    );
}

#[test]
fn rejects_oversized_wasm_above_16_mib_and_keeps_output_untouched() {
    let tmp = TempDir::new("oversized");
    let stage = tmp.path().join("stage");
    let out_dir = tmp.path().join("out");
    let oversized = vec![0u8; MAX_GUEST_WASM_BYTES + 1];
    write_fake_guest(&stage, "huge_guest", &oversized, None, "0x1", &[]);

    let err = emit_well_known(&WellKnownOptions {
        out_dir: out_dir.clone(),
        site_url: DEFAULT_SITE_URL.to_owned(),
        app_id: DEFAULT_APP_ID.to_owned(),
        name: DEFAULT_APP_NAME.to_owned(),
        routes: vec![RouteStagingInput {
            prefix: "/".to_owned(),
            staging_dir: stage,
            public_stem: Some("huge".to_owned()),
        }],
        apple_team_id: None,
        android_sha256: None,
        ed25519_signing_key: None,
    })
    .expect_err("wasm exceeding 16 MiB cap must fail");
    assert!(err.contains("exceeding maximum"), "unexpected error: {err}");
    assert!(
        !out_dir.exists(),
        "oversized rejection must not write partial outputs"
    );
}

#[test]
fn fails_on_missing_wasm_br_and_cleans_up_stale_br_when_omitted() {
    let tmp = TempDir::new("br-cleanup");
    let stage = tmp.path().join("stage");
    let out_dir = tmp.path().join("out");
    let wasm: &[u8] = &wasm_fixture("br-test");

    // 1. Metadata declares wasm_br, but file is missing on disk -> must fail loudly.
    write_fake_guest(&stage, "app", wasm, Some(b"compressed"), "0x1", &[]);
    fs::remove_file(stage.join("app.wasm.br")).unwrap();
    let err = emit_well_known(&WellKnownOptions {
        out_dir: out_dir.clone(),
        site_url: DEFAULT_SITE_URL.to_owned(),
        app_id: DEFAULT_APP_ID.to_owned(),
        name: DEFAULT_APP_NAME.to_owned(),
        routes: vec![RouteStagingInput {
            prefix: "/".to_owned(),
            staging_dir: stage.clone(),
            public_stem: Some("docs_site".to_owned()),
        }],
        apple_team_id: None,
        android_sha256: None,
        ed25519_signing_key: None,
    })
    .expect_err("missing declared wasm_br must fail");
    assert!(err.contains("wasm_br"), "unexpected error: {err}");
    assert!(!out_dir.exists(), "missing wasm_br must leave out_dir untouched");

    // 2. Pre-existing stale <out>/companion/docs_site.wasm.br is removed when meta.wasm_br is None.
    fs::create_dir_all(out_dir.join("companion")).unwrap();
    let stale_br = out_dir.join("companion/docs_site.wasm.br");
    fs::write(&stale_br, b"stale-brotli").unwrap();
    write_fake_guest(&stage, "app", wasm, None, "0x1", &[]);

    emit_well_known(&WellKnownOptions {
        out_dir: out_dir.clone(),
        site_url: DEFAULT_SITE_URL.to_owned(),
        app_id: DEFAULT_APP_ID.to_owned(),
        name: DEFAULT_APP_NAME.to_owned(),
        routes: vec![RouteStagingInput {
            prefix: "/".to_owned(),
            staging_dir: stage,
            public_stem: Some("docs_site".to_owned()),
        }],
        apple_team_id: None,
        android_sha256: None,
        ed25519_signing_key: None,
    })
    .expect("emit without wasm_br should succeed");
    assert!(
        !stale_br.exists(),
        "stale companion .wasm.br must be removed when meta.wasm_br is None"
    );
}

#[test]
fn rejects_browser_import_before_publishing_guest() {
    let tmp = TempDir::new("browser-guest");
    let stage = tmp.path().join("staging");
    let out = tmp.path().join("dist");

    // (module (import "browser" "timer" (func)))
    let wasm = b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0\x02\x11\x01\x07browser\x05timer\0\0";
    write_fake_guest(&stage, "app", wasm, None, "0x1", &[]);
    let error = emit_well_known(&WellKnownOptions {
        out_dir: out.clone(),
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
    .expect_err("browser imports cannot be published as a Companion guest");
    assert!(error.contains("unsupported guest import browser.timer"), "{error}");
    assert!(!out.join("companion/app.wasm").exists());
    assert!(!out.join(".well-known/nativeview.json").exists());
}

#[test]
fn rejects_non_url_safe_public_stem_and_duplicate_trailing_slash_prefixes() {
    for bad in [
        "/=dist/a:foo?bar",
        "/=dist/a:foo#frag",
        "/=dist/a:foo%20bar",
        "/=dist/a:foo:bar",
        "/=dist/a:foo bar",
        "/=dist/a:foo\tbar",
        "/=dist/a:foo\x07bar",
    ] {
        assert!(
            parse_route_arg(bad).is_err(),
            "expected parse_route_arg to reject `{bad}`"
        );
    }
    let win_with_stem = parse_route_arg("/=C:\\staging\\docs:docs_site").expect("windows drive + stem");
    assert_eq!(win_with_stem.staging_dir, PathBuf::from("C:\\staging\\docs"));
    assert_eq!(win_with_stem.public_stem.as_deref(), Some("docs_site"));

    let tmp = TempDir::new("dup-prefix");
    let s1 = tmp.path().join("s1");
    let s2 = tmp.path().join("s2");
    write_fake_guest(&s1, "a", &wasm_fixture("a"), None, "0x1", &[]);
    write_fake_guest(&s2, "b", &wasm_fixture("b"), None, "0x1", &[]);

    // Direct struct input with non-URL-safe `:` stem must also be rejected by `emit_well_known`.
    let bad_stem_err = emit_well_known(&WellKnownOptions {
        out_dir: tmp.path().join("out-bad-stem"),
        site_url: DEFAULT_SITE_URL.to_owned(),
        app_id: DEFAULT_APP_ID.to_owned(),
        name: DEFAULT_APP_NAME.to_owned(),
        routes: vec![RouteStagingInput {
            prefix: "/".to_owned(),
            staging_dir: s1.clone(),
            public_stem: Some("foo:bar".to_owned()),
        }],
        apple_team_id: None,
        android_sha256: None,
        ed25519_signing_key: None,
    })
    .expect_err("non-URL-safe public_stem must fail");
    assert!(bad_stem_err.contains("URL-safe"), "unexpected error: {bad_stem_err}");

    let err = emit_well_known(&WellKnownOptions {
        out_dir: tmp.path().join("out"),
        site_url: DEFAULT_SITE_URL.to_owned(),
        app_id: DEFAULT_APP_ID.to_owned(),
        name: DEFAULT_APP_NAME.to_owned(),
        routes: vec![
            RouteStagingInput {
                prefix: "/examples/kitchen-sink".to_owned(),
                staging_dir: s1,
                public_stem: Some("a".to_owned()),
            },
            RouteStagingInput {
                prefix: "/examples/kitchen-sink/".to_owned(),
                staging_dir: s2,
                public_stem: Some("b".to_owned()),
            },
        ],
        apple_team_id: None,
        android_sha256: None,
        ed25519_signing_key: None,
    })
    .expect_err("trailing-slash duplicate route prefix must fail");
    assert!(
        err.contains("duplicate route prefix"),
        "unexpected error: {err}"
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_in_staging_dir() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new("symlink");
    let outside = tmp.path().join("secret.wasm");
    let payload: &[u8] = &wasm_fixture("outside-secret");
    fs::write(&outside, payload).unwrap();

    let stage = tmp.path().join("stage");
    write_fake_guest(&stage, "app", payload, None, "0x1", &[]);
    fs::remove_file(stage.join("app.wasm")).unwrap();
    symlink(&outside, stage.join("app.wasm")).unwrap();

    let err = emit_well_known(&WellKnownOptions {
        out_dir: tmp.path().join("out"),
        site_url: DEFAULT_SITE_URL.to_owned(),
        app_id: DEFAULT_APP_ID.to_owned(),
        name: DEFAULT_APP_NAME.to_owned(),
        routes: vec![RouteStagingInput {
            prefix: "/".to_owned(),
            staging_dir: stage,
            public_stem: Some("docs_site".to_owned()),
        }],
        apple_team_id: None,
        android_sha256: None,
        ed25519_signing_key: None,
    })
    .expect_err("symlinked .wasm must be rejected");
    assert!(err.contains("symlink"), "unexpected error: {err}");
}

#[test]
fn accepts_pem_wrapped_multiline_ed25519_key_and_trims_app_id_and_name() {
    let tmp = TempDir::new("pem-key");
    let stage = tmp.path().join("stage");
    let out_dir = tmp.path().join("out");
    write_fake_guest(&stage, "docs_guest", &wasm_fixture("pem"), None, "0xabc", &[]);

    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("generate pkcs8");
    let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("parse pkcs8");
    let b64 = base64::engine::general_purpose::STANDARD.encode(pkcs8.as_ref());
    // Split base64 across multiple 32-char lines with PEM armor and CRLF / surrounding spaces.
    let mut pem = String::from("  -----BEGIN PRIVATE KEY-----\r\n");
    for chunk in b64.as_bytes().chunks(32) {
        pem.push_str(std::str::from_utf8(chunk).unwrap());
        pem.push_str("\r\n");
    }
    pem.push_str("-----END PRIVATE KEY-----\n");

    let summary = emit_well_known(&WellKnownOptions {
        out_dir: out_dir.clone(),
        site_url: DEFAULT_SITE_URL.to_owned(),
        app_id: format!("  {DEFAULT_APP_ID}  "),
        name: format!("  {DEFAULT_APP_NAME}  "),
        routes: vec![RouteStagingInput {
            prefix: "/".to_owned(),
            staging_dir: stage,
            public_stem: Some("docs_site".to_owned()),
        }],
        apple_team_id: None,
        android_sha256: None,
        ed25519_signing_key: Some(pem),
    })
    .expect("PEM-wrapped Ed25519 key must sign cleanly");
    assert!(summary.signed);

    let manifest =
        parse_manifest_json(&fs::read(out_dir.join(".well-known/nativeview.json")).unwrap())
            .expect("parse PEM-signed manifest");
    assert_eq!(manifest.app_id, DEFAULT_APP_ID);
    assert_eq!(manifest.name, DEFAULT_APP_NAME);
    let sig = manifest.routes[0].wasm.ed25519_sig.as_deref().unwrap();
    verify_ed25519_signature(
        keypair.public_key().as_ref(),
        sig,
        DEFAULT_APP_ID,
        DEFAULT_SITE_URL,
        "/",
        &manifest.routes[0].wasm.sha256,
    )
    .expect("PEM-signed signature must verify with trimmed app_id");
}
