//! OTA manifest, store-compliance, tamper-rejection, dry-run, and secret-redaction contract tests.

use std::fs;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use nativeview_assets::{AssetManifest, AssetManifestEntry, ASSET_FLAG_REMOTE};
use nativeview_hash::sha256_bytes;

use crate::net::{MapEnv, SecretValue};
use crate::release::*;

use super::{minimal_valid_wasm, synthetic_binary};

#[test]
fn ota_manifest_end_to_end_and_store_compliance_rejections() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let kp = generate_ed25519_keypair().expect("keygen");
    let env = MapEnv::default();

    let guest_dir = tmp.path().join("guest");
    fs::create_dir_all(&guest_dir).unwrap();
    let wasm_bytes = minimal_valid_wasm(42);
    let wasm_path = guest_dir.join("acme_guest.wasm");
    fs::write(&wasm_path, &wasm_bytes).unwrap();
    fs::write(guest_dir.join("acme_guest.wasm.br"), b"brotli-stub").unwrap();
    let wasm_sha = sha256_bytes_hex(&wasm_bytes);

    let meta = WasmGuestMeta {
        schema_version: 1,
        guest_abi_version: 1,
        table_schema_hash: "0x0123456789abcdef".to_owned(),
        wasm: "acme_guest.wasm".to_owned(),
        sha256: wasm_sha.clone(),
        size_bytes: wasm_bytes.len() as u64,
        wasm_br: Some("acme_guest.wasm.br".to_owned()),
        brotli_size_bytes: Some(11),
        required_modules: vec!["assets".to_owned(), "http".to_owned()],
    };
    let meta_path = guest_dir.join("wasm-guest-meta.json");
    fs::write(&meta_path, serde_json::to_string_pretty(&meta).unwrap()).unwrap();

    let logo_png = b"\x89PNG\r\n\x1a\nok";
    let entry = AssetManifestEntry::new(
        "icons/logo.png",
        sha256_bytes(logo_png),
        logo_png.len() as u64,
        ASSET_FLAG_REMOTE,
    )
    .expect("asset entry");
    let nv_manifest =
        AssetManifest::new("https://cdn.acme.invalid/ota/1.3.0/assets", vec![entry])
            .expect("asset manifest");
    let nv_manifest_bytes = nv_manifest.encode().expect("encode NVAM0001");
    let assets_manifest_path = guest_dir.join("assets.nvmanifest");
    fs::write(&assets_manifest_path, &nv_manifest_bytes).unwrap();

    let safe_assets_dir = tmp.path().join("assets-safe");
    fs::create_dir_all(safe_assets_dir.join("icons")).unwrap();
    fs::write(safe_assets_dir.join("icons/logo.png"), logo_png).unwrap();

    let ota_out = tmp.path().join("ota-manifest.json");
    let rep = run_ota_manifest(
        &OtaManifestOptions {
            app_id: "com.acme.studio".to_owned(),
            guest_meta_path: meta_path.clone(),
            wasm_path: None,
            assets_manifest_path: Some(assets_manifest_path),
            assets_dir: Some(safe_assets_dir),
            external_assets: false,
            version: "1.3.0".to_owned(),
            sequence: 13,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/ota/1.3.0".to_owned(),
            min_native_version: "1.0.0".to_owned(),
            max_native_version: Some("2.0.0".to_owned()),
            nv_abi_version: None,
            guest_abi_version: None,
            extra_required_modules: vec!["updater".to_owned()],
            notes: Some("OTA hotfix".to_owned()),
            mandatory: false,
            rollout_percent: 50,
            expires_hours: 48,
            published_at: Some(1_760_000_000),
            fallback_store_url: Some("https://apps.apple.com/app/id123456".to_owned()),
            key_id: None,
            private_key: Some(PrivateKeySource::Secret(SecretValue::new(
                "TEST_KEY",
                kp.pkcs8_pem.clone(),
            ))),
            out: ota_out.clone(),
            dry_run: false,
        },
        &env,
    )
    .expect("run_ota_manifest");

    assert!(rep.signed && rep.has_brotli_sidecar);
    assert_eq!(rep.audited_asset_count, 1);

    let raw_ota = fs::read(&ota_out).unwrap();
    let verified = verify_ota_manifest_bytes(
        &raw_ota,
        &[(kp.key_id.clone(), kp.public_key_base64.clone())],
        1_760_000_010,
    )
    .expect("verify OTA manifest");
    assert_eq!(verified.version, "1.3.0");
    assert_eq!(verified.table_schema_hash.as_deref(), Some("0x0123456789abcdef"));
    assert_eq!(verified.wasm_sha256, wasm_sha);
    assert_eq!(verified.required_modules, vec!["assets", "http", "updater"]);

    // Cross-domain replay must fail native verification.
    assert!(verify_native_manifest_bytes(
        &raw_ota,
        &[(kp.key_id.clone(), kp.public_key_base64.clone())],
        1_760_000_010,
    )
    .is_err());

    for ext in BANNED_NATIVE_EXTENSIONS {
        assert!(validate_ota_rel_path(&format!("plugins/evil{ext}")).is_err());
    }
    assert!(validate_ota_rel_path("libs/libfoo.so.1.2").is_err());
    assert!(validate_ota_rel_path("../escape.txt").is_err());
    // Windows drive-relative and ADS colon paths must be rejected on all OSes.
    assert!(validate_ota_rel_path("C:evil.txt").is_err());
    assert!(validate_ota_rel_path("C:/evil.txt").is_err());
    assert!(validate_ota_rel_path("assets/logo.png:stream").is_err());

    let valid_sha = "a".repeat(64);
    assert!(parse_sha256sums(&format!("{valid_sha}  C:evil.bin\n")).is_err());
    assert!(parse_sha256sums(&format!("{valid_sha}  app.bin:ads\n")).is_err());
    assert!(parse_sha256sums(&format!("{valid_sha}  ../escape.bin\n")).is_err());
    assert!(parse_sha256sums(&format!("{valid_sha}  sub/file.bin\n")).is_err());
    assert!(parse_sha256sums(&format!("{valid_sha}  app-1.0.0.tar.zst\n")).is_ok());

    // Unified validated .appinstaller emitter rejects invalid URIs, publishers, and versions.
    let base_ai = AppInstallerXmlOptions {
        appinstaller_uri: "https://updates.example.com/App.appinstaller".to_owned(),
        msix_uri: "https://updates.example.com/App-1.0.0.msix".to_owned(),
        identity_name: "Acme.App".to_owned(),
        publisher: "CN=Acme Ltd".to_owned(),
        version: "1.0.0.0".to_owned(),
        processor_architecture: "x86_64".to_owned(),
        hours_between_checks: 24,
        show_prompt: false,
        update_blocks_activation: false,
    };
    assert!(render_appinstaller_xml(&base_ai).is_ok());
    assert!(render_appinstaller_xml(&AppInstallerXmlOptions {
        appinstaller_uri: "ftp://updates.example.com/App.appinstaller".to_owned(),
        ..base_ai.clone()
    })
    .is_err());
    assert!(render_appinstaller_xml(&AppInstallerXmlOptions {
        publisher: "Acme Ltd".to_owned(),
        ..base_ai.clone()
    })
    .is_err());
    assert!(render_appinstaller_xml(&AppInstallerXmlOptions {
        version: "1.0.0".to_owned(),
        ..base_ai
    })
    .is_err());

    // ELF disguised as `.png` in assets_dir rejected.
    let bad_assets_dir = tmp.path().join("assets-bad-magic");
    fs::create_dir_all(&bad_assets_dir).unwrap();
    fs::write(bad_assets_dir.join("innocent.png"), b"\x7fELF\x02\x01\x01\x00").unwrap();
    let err = run_ota_manifest(
        &OtaManifestOptions {
            app_id: "com.acme.studio".to_owned(),
            guest_meta_path: meta_path.clone(),
            wasm_path: None,
            assets_manifest_path: None,
            assets_dir: Some(bad_assets_dir),
            external_assets: false,
            version: "1.3.1".to_owned(),
            sequence: 14,
            channel: None,
            base_url: "https://cdn.acme.invalid/ota/1.3.1".to_owned(),
            min_native_version: "1.0.0".to_owned(),
            max_native_version: None,
            nv_abi_version: None,
            guest_abi_version: None,
            extra_required_modules: Vec::new(),
            notes: None,
            mandatory: false,
            rollout_percent: 100,
            expires_hours: 24,
            published_at: Some(1_760_000_000),
            fallback_store_url: None,
            key_id: None,
            private_key: None,
            out: tmp.path().join("bad-ota.json"),
            dry_run: true,
        },
        &env,
    )
    .expect_err("must reject ELF disguised as PNG");
    assert!(err.contains("ELF"));

    // Banned `.dylib` inside NVAM0001 rejected.
    let bad_entry =
        AssetManifestEntry::new("native/plugin.dylib", sha256_bytes(b"abc"), 3, ASSET_FLAG_REMOTE)
            .unwrap();
    let bad_nv = AssetManifest::new("https://cdn.acme.invalid/assets", vec![bad_entry])
        .unwrap()
        .encode()
        .unwrap();
    let bad_nv_path = tmp.path().join("bad-assets.nvmanifest");
    fs::write(&bad_nv_path, bad_nv).unwrap();
    let err_nv = run_ota_manifest(
        &OtaManifestOptions {
            app_id: "com.acme.studio".to_owned(),
            guest_meta_path: meta_path.clone(),
            wasm_path: None,
            assets_manifest_path: Some(bad_nv_path),
            assets_dir: None,
            external_assets: false,
            version: "1.3.2".to_owned(),
            sequence: 15,
            channel: None,
            base_url: "https://cdn.acme.invalid/ota/1.3.2".to_owned(),
            min_native_version: "1.0.0".to_owned(),
            max_native_version: None,
            nv_abi_version: None,
            guest_abi_version: None,
            extra_required_modules: Vec::new(),
            notes: None,
            mandatory: false,
            rollout_percent: 100,
            expires_hours: 24,
            published_at: Some(1_760_000_000),
            fallback_store_url: None,
            key_id: None,
            private_key: None,
            out: tmp.path().join("bad-ota2.json"),
            dry_run: true,
        },
        &env,
    )
    .expect_err("must reject .dylib in NVAM0001");
    assert!(err_nv.contains(".dylib"));

    // P1-3: assets_size_bytes must equal true aggregate (manifest + listed entries), and stray
    // undeclared files in assets_dir must be rejected when assets_manifest_path is supplied.
    assert_eq!(
        rep.payload.assets_size_bytes,
        nv_manifest_bytes.len() as u64 + logo_png.len() as u64,
        "assets_size_bytes must include manifest + listed asset pack entries"
    );
    let stray_dir = tmp.path().join("assets-stray");
    fs::create_dir_all(stray_dir.join("icons")).unwrap();
    fs::write(stray_dir.join("icons/logo.png"), logo_png).unwrap();
    fs::write(stray_dir.join("undeclared.txt"), b"stray").unwrap();
    let stray_err = run_ota_manifest(
        &OtaManifestOptions {
            app_id: "com.acme.studio".to_owned(),
            guest_meta_path: meta_path,
            wasm_path: None,
            assets_manifest_path: Some(guest_dir.join("assets.nvmanifest")),
            assets_dir: Some(stray_dir),
            external_assets: false,
            version: "1.3.3".to_owned(),
            sequence: 16,
            channel: None,
            base_url: "https://cdn.acme.invalid/ota/1.3.3".to_owned(),
            min_native_version: "1.0.0".to_owned(),
            max_native_version: None,
            nv_abi_version: None,
            guest_abi_version: None,
            extra_required_modules: Vec::new(),
            notes: None,
            mandatory: false,
            rollout_percent: 100,
            expires_hours: 24,
            published_at: Some(1_760_000_000),
            fallback_store_url: None,
            key_id: None,
            private_key: None,
            out: tmp.path().join("stray-ota.json"),
            dry_run: true,
        },
        &env,
    )
    .expect_err("undeclared stray file in assets_dir must be rejected");
    assert!(stray_err.contains("undeclared stray file"), "{stray_err}");
}

#[test]
fn tamper_rejection_across_sign_delta_and_manifests() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let kp = generate_ed25519_keypair().expect("keygen");
    let other_kp = generate_ed25519_keypair().expect("other keygen");
    let env = MapEnv::default();

    let dir = tmp.path().join("signed");
    fs::create_dir_all(&dir).unwrap();
    let art_path = dir.join("app-1.0.0.tar.zst");
    fs::write(&art_path, b"original-archive-bytes").unwrap();
    run_sign(
        &SignOptions {
            inputs: vec![dir.clone()],
            sums_out: None,
            private_key: Some(PrivateKeySource::Secret(SecretValue::new(
                "KEY",
                kp.pkcs8_pem.clone(),
            ))),
            force: false,
            dry_run: false,
        },
        &env,
    )
    .expect("sign");

    assert!(run_verify(&VerifyOptions {
        target: dir.clone(),
        public_key: other_kp.public_key_base64,
        require_sums_signature: true,
    })
    .is_err());

    fs::write(&art_path, b"tampered-archive-bytes").unwrap();
    let hash_err = run_verify(&VerifyOptions {
        target: dir.clone(),
        public_key: kp.public_key_base64.clone(),
        require_sums_signature: true,
    })
    .expect_err("must reject tampered artifact");
    assert!(hash_err.contains("SHA-256 mismatch"));

    fs::write(&art_path, b"original-archive-bytes").unwrap();
    fs::write(sig_path_for(&art_path), format!("{}\n", STANDARD.encode([0u8; 64]))).unwrap();
    let sig_err = run_verify(&VerifyOptions {
        target: dir.clone(),
        public_key: kp.public_key_base64.clone(),
        require_sums_signature: true,
    })
    .expect_err("must reject forged sig");
    assert!(sig_err.contains("signature verification failed"));

    fs::remove_file(&art_path).unwrap();
    let miss_err = run_verify(&VerifyOptions {
        target: dir,
        public_key: kp.public_key_base64.clone(),
        require_sums_signature: true,
    })
    .expect_err("must reject missing artifact");
    assert!(miss_err.contains("missing artifact"));

    let base = synthetic_binary(7, 8192, &[]);
    let target = synthetic_binary(7, 8192, &[(100, 0xFF)]);
    let mut patch = create_nvdelta(&base, &target, 3).expect("create delta");
    assert_eq!(apply_nvdelta(&base, &patch).expect("apply delta"), target);
    assert!(apply_nvdelta(&synthetic_binary(8, 8192, &[]), &patch).is_err());
    let last = patch.len() - 1;
    patch[last] ^= 0xFF;
    assert!(apply_nvdelta(&base, &patch).is_err());

    let (signed_json, kid) = build_signed_envelope_json(
        NATIVE_MANIFEST_DOMAIN,
        r#"{"version":"1.0.0","sequence":1,"expires_at":2000,"mandatory":false,"rollout_percent":100,"platforms":{}}"#,
        &kp.pkcs8_der,
        None,
    )
    .expect("sign manifest");
    assert!(verify_native_manifest_bytes(
        signed_json.as_bytes(),
        &[(kid.clone(), kp.public_key_base64.clone())],
        1500,
    )
    .is_ok());
    assert!(verify_native_manifest_bytes(
        signed_json.as_bytes(),
        &[(kid.clone(), kp.public_key_base64.clone())],
        2500,
    )
    .is_err());
    let tampered = signed_json.replace("1.0.0", "9.9.9");
    assert!(verify_native_manifest_bytes(
        tampered.as_bytes(),
        &[(kid, kp.public_key_base64)],
        1500,
    )
    .is_err());
}

#[test]
fn dry_run_leaves_disk_clean_and_secrets_never_appear_in_debug() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let kp = generate_ed25519_keypair().expect("keygen");
    let env = MapEnv::default();

    let kg_priv = tmp.path().join("dry/key.pem");
    let kg_pub = tmp.path().join("dry/key.pub");
    let kg_rep = run_keygen(&KeygenOptions {
        private_key_out: kg_priv.clone(),
        public_key_out: Some(kg_pub.clone()),
        key_id: None,
        force: false,
        write_manifest: None,
        rotate: false,
        dry_run: true,
    })
    .expect("keygen dry-run");
    assert!(kg_rep.dry_run && !kg_priv.exists() && !kg_pub.exists());

    let art_dir = tmp.path().join("arts");
    fs::create_dir_all(&art_dir).unwrap();
    let f1 = art_dir.join("app-1.0.0-macos-universal.tar.zst");
    let f2 = art_dir.join("app-2.0.0-macos-universal.tar.zst");
    let f2_dmg = art_dir.join("app-2.0.0-macos-universal.dmg");
    fs::write(&f1, synthetic_binary(10, 4096, &[])).unwrap();
    fs::write(&f2, synthetic_binary(10, 4096, &[(50, 99)])).unwrap();
    fs::write(&f2_dmg, b"synthetic-dmg-payload").unwrap();

    let sign_opts = SignOptions {
        inputs: vec![f2.clone()],
        sums_out: Some(tmp.path().join("dry-sums.txt")),
        private_key: Some(PrivateKeySource::Secret(SecretValue::new(
            "RELEASE_KEY",
            kp.pkcs8_pem.clone(),
        ))),
        force: false,
        dry_run: true,
    };
    assert!(!format!("{sign_opts:?}").contains(&kp.pkcs8_pem));
    let srep = run_sign(&sign_opts, &env).expect("sign dry-run");
    assert!(srep.dry_run && !tmp.path().join("dry-sums.txt").exists() && !sig_path_for(&f2).exists());

    let delta_out = tmp.path().join("dry.nvdelta");
    let mut dopts = DeltaOptions::single(&f1, &f2, &delta_out);
    dopts.dry_run = true;
    dopts.verify = true;
    let drep = run_delta(&dopts, &env).expect("delta dry-run");
    assert!(drep.dry_run && !delta_out.exists());

    let manifest_out = tmp.path().join("dry-latest.json");
    let mopts = ManifestOptions {
        package_manifests: Vec::new(),
        artifact_dirs: vec![art_dir],
        version: Some("2.0.0".to_owned()),
        app_id: Some("com.example.app".to_owned()),
        sequence: 2,
        channel: Some("beta".to_owned()),
        base_url: "https://cdn.example.invalid/v2".to_owned(),
        notes: Some("Dry run & test <notes>".to_owned()),
        rollout_percent: 100,
        mandatory: false,
        expires_hours: 24,
        published_at: Some(1_750_000_000),
        key_id: None,
        delta_dir: None,
        private_key: Some(PrivateKeySource::Secret(SecretValue::new(
            "RELEASE_KEY",
            kp.pkcs8_pem.clone(),
        ))),
        out: manifest_out.clone(),
        sparkle: Some(SparkleEmitConfig {
            out: tmp.path().join("dry-appcast.xml"),
            title: Some("App & Friends <Beta>".to_owned()),
            link: None,
            minimum_system_version: Some("14.0".to_owned()),
            build_number: None,
        }),
        appinstaller: None,
        sw_manifest: None,
        dry_run: true,
    };
    assert!(!format!("{mopts:?}").contains(&kp.pkcs8_pem));
    let mrep = run_manifest(&mopts, &env).expect("manifest dry-run");
    assert!(mrep.dry_run && !manifest_out.exists() && !tmp.path().join("dry-appcast.xml").exists());
    // Universal macOS artifact automatically populated both arm64 and x86_64.
    assert!(mrep.payload.platforms.contains_key("macos-arm64"));
    assert!(mrep.payload.platforms.contains_key("macos-x86_64"));

    // Base64-encoded PEM and DER private keys (common in CI secrets) decode cleanly.
    let b64_pem = STANDARD.encode(kp.pkcs8_pem.as_bytes());
    let b64_der = STANDARD.encode(&kp.pkcs8_der);
    assert_eq!(decode_ed25519_private_key_text(&b64_pem).unwrap(), kp.pkcs8_der);
    assert_eq!(decode_ed25519_private_key_text(&b64_der).unwrap(), kp.pkcs8_der);

    // Sparkle XML escaping & RFC 2822 UTC date formatting.
    assert_eq!(format_rfc2822_utc(0), "Thu, 01 Jan 1970 00:00:00 +0000");
    let escaped_xml = render_appcast_xml(&SparkleAppcastOptions {
        title: "A & B <Releases>".to_owned(),
        link: Some("https://example.invalid/feed?a=1&b=2".to_owned()),
        description: Some("Quotes \"double\" & 'single'".to_owned()),
        language: None,
        items: vec![SparkleReleaseItem {
            title: "v1.0.0 <beta> & more".to_owned(),
            version: "100".to_owned(),
            short_version: "1.0.0".to_owned(),
            published_at: Some(0),
            release_notes: Some("Fix <crash> & \"escape\" 'quotes'".to_owned()),
            minimum_system_version: Some("13.0".to_owned()),
            channel: Some("beta".to_owned()),
            url: "https://cdn.example.invalid/app.tar.zst?v=1&sig=ok".to_owned(),
            length: 1234,
            ed_signature: Some("AAAA".to_owned()),
            os: Some("macos".to_owned()),
            mime_type: None,
            deltas: Vec::new(),
        }],
    })
    .expect("render escaped appcast");
    let doc = roxmltree::Document::parse(&escaped_xml).expect("escaped appcast parses as XML");
    let desc = doc
        .descendants()
        .find(|n| n.has_tag_name("item"))
        .unwrap()
        .children()
        .find(|n| n.has_tag_name("description"))
        .unwrap()
        .text()
        .unwrap();
    assert_eq!(desc, "Fix <crash> & \"escape\" 'quotes'");
}
