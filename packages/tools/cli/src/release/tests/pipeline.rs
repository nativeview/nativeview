//! End-to-end release pipeline contract tests (`keygen` -> `delta` -> `sign` -> `manifest` +
//! Sparkle `appcast.xml` + Windows `.appinstaller` + Web `sw-manifest.json`).

use std::fs;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use nativeview_codec::json::{JsonLimits, JsonScanner};

use crate::manifest::NvManifest;
use crate::net::MapEnv;
use crate::release::*;

use super::{synthetic_binary, write_artifact};

#[test]
fn keygen_permissions_overwrite_guard_manifest_update_and_rotation() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let priv_path = tmp.path().join("keys/release.pem");
    let pub_path = tmp.path().join("keys/release.pub");
    let manifest_path = tmp.path().join("nativeview.toml");

    let initial_toml = r#"# Project configuration
[app]
name = "Acme Studio"
id = "com.acme.studio"

[updater]
enabled = true
channel = "stable"
endpoints = ["https://updates.acme.invalid/{{channel}}/latest.json"]
"#;
    fs::write(&manifest_path, initial_toml).expect("write nativeview.toml");

    let mut opts = KeygenOptions::new(&priv_path);
    opts.public_key_out = Some(pub_path.clone());
    opts.write_manifest = Some(manifest_path.clone());

    let rep1 = run_keygen(&opts).expect("keygen #1");
    assert!(priv_path.is_file());
    assert!(pub_path.is_file());
    assert_eq!(rep1.key_id.len(), 16);
    assert_eq!(STANDARD.decode(&rep1.public_key_base64).unwrap().len(), 32);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&priv_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "private key must have 0600 permissions");
    }

    let updated_toml = fs::read_to_string(&manifest_path).expect("read manifest");
    assert!(updated_toml.contains("# Project configuration"));
    assert!(updated_toml.contains("id = \"com.acme.studio\""));
    assert!(!updated_toml.contains("PRIVATE KEY"));
    let parsed = NvManifest::parse_toml(&updated_toml).expect("valid NvManifest");
    assert_eq!(parsed.updater.pubkey.as_deref(), Some(rep1.public_key_base64.as_str()));

    let err = run_keygen(&opts).expect_err("must refuse overwrite");
    assert!(err.contains("refusing to overwrite"));

    let mut rot_opts = KeygenOptions::new(&priv_path);
    rot_opts.public_key_out = Some(pub_path.clone());
    rot_opts.key_id = Some("prod-2026-02".to_owned());
    rot_opts.force = true;
    rot_opts.rotate = true;
    rot_opts.write_manifest = Some(manifest_path.clone());

    let rep2 = run_keygen(&rot_opts).expect("keygen rotation #2");
    assert_eq!(rep2.key_id, "prod-2026-02");
    assert_ne!(rep2.public_key_base64, rep1.public_key_base64);

    let rotated_toml = fs::read_to_string(&manifest_path).expect("read rotated manifest");
    assert!(!rotated_toml.contains("PRIVATE KEY"));
    let parsed2 = NvManifest::parse_toml(&rotated_toml).expect("valid rotated NvManifest");
    assert_eq!(
        parsed2.updater.pubkey, None,
        "legacy [updater].pubkey must be migrated into [updater.pubkeys] on rotation"
    );
    assert_eq!(
        parsed2.updater.pubkeys.get(&rep1.key_id).map(String::as_str),
        Some(rep1.public_key_base64.as_str())
    );
    assert_eq!(
        parsed2.updater.pubkeys.get("prod-2026-02").map(String::as_str),
        Some(rep2.public_key_base64.as_str())
    );
}

#[test]
fn end_to_end_pipeline_keygen_delta_sign_manifest_sparkle_appinstaller_and_sw() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let key_path = tmp.path().join("updater.pem");
    let pub_path = tmp.path().join("updater.pub");
    let keygen_rep = run_keygen(&KeygenOptions {
        private_key_out: key_path.clone(),
        public_key_out: Some(pub_path.clone()),
        key_id: Some("prod-2026".to_owned()),
        force: false,
        write_manifest: None,
        rotate: false,
        dry_run: false,
    })
    .expect("keygen");

    let pem_text = fs::read_to_string(&key_path).expect("read pem");
    let env = MapEnv::from_pairs(&[("NV_UPDATER_KEY", &pem_text)]);

    let v1_dir = tmp.path().join("dist-v1");
    let v2_mac_dir = tmp.path().join("dist-v2-macos");
    let v2_win_dir = tmp.path().join("dist-v2-windows");
    let v2_lin_dir = tmp.path().join("dist-v2-linux");

    let mac_v1_bytes = synthetic_binary(1, 65_536, &[]);
    let mac_v2_bytes = synthetic_binary(1, 65_536, &[(1024, 0xAA), (4096, 0xBB), (32000, 0xCC)]);
    let lin_v1_bytes = synthetic_binary(2, 65_536, &[]);
    let lin_v2_bytes = synthetic_binary(2, 65_536, &[(2048, 0x11), (8192, 0x22)]);
    let win_zip_bytes = synthetic_binary(3, 32_768, &[]);
    let win_msix_bytes = synthetic_binary(4, 32_768, &[]);

    let v1_manifest = ReleasePackageManifest {
        schema_version: 1,
        app_name: "Acme Studio".to_owned(),
        app_id: "com.acme.studio".to_owned(),
        version: "1.0.0".to_owned(),
        channel: "stable".to_owned(),
        artifacts: vec![
            write_artifact(&v1_dir, "AcmeStudio-1.0.0-macos-arm64.tar.zst", "tar-zst", "macos", "aarch64", &mac_v1_bytes),
            write_artifact(&v1_dir, "AcmeStudio-1.0.0-linux-x86_64.AppImage", "appimage", "linux", "x86_64", &lin_v1_bytes),
        ],
    };
    fs::write(v1_dir.join("package-artifacts.json"), serde_json::to_string_pretty(&v1_manifest).unwrap()).unwrap();

    let v2_mac_art = write_artifact(
        &v2_mac_dir,
        "AcmeStudio-2.0.0-macos-arm64.tar.zst",
        "tar-zst",
        "macos",
        "aarch64",
        &mac_v2_bytes,
    );
    let mac_v2_dmg_bytes = b"synthetic-acme-2.0.0-dmg-payload".to_vec();
    let v2_mac_dmg_art = write_artifact(
        &v2_mac_dir,
        "AcmeStudio-2.0.0-macos-arm64.dmg",
        "dmg",
        "macos",
        "aarch64",
        &mac_v2_dmg_bytes,
    );
    let v2_mac_json = v2_mac_dir.join("package-artifacts.json");
    fs::write(
        &v2_mac_json,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme Studio".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![v2_mac_art, v2_mac_dmg_art],
        })
        .unwrap(),
    )
    .unwrap();

    let v2_win_json = v2_win_dir.join("package-artifacts.json");
    fs::write(
        &v2_win_json,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme Studio".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![
                write_artifact(&v2_win_dir, "AcmeStudio-2.0.0-windows-x64.zip", "zip", "windows", "x86_64", &win_zip_bytes),
                write_artifact(&v2_win_dir, "AcmeStudio-2.0.0-windows-x64.msix", "msix", "windows", "x86_64", &win_msix_bytes),
            ],
        })
        .unwrap(),
    )
    .unwrap();

    let v2_lin_art = write_artifact(
        &v2_lin_dir,
        "AcmeStudio-2.0.0-linux-x86_64.AppImage",
        "appimage",
        "linux",
        "x86_64",
        &lin_v2_bytes,
    );
    let v2_lin_json = v2_lin_dir.join("package-artifacts.json");
    fs::write(
        &v2_lin_json,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme Studio".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![v2_lin_art],
        })
        .unwrap(),
    )
    .unwrap();

    let v2_combined = tmp.path().join("dist-v2-all");
    fs::create_dir_all(&v2_combined).unwrap();
    fs::write(v2_combined.join("AcmeStudio-2.0.0-macos-arm64.tar.zst"), &mac_v2_bytes).unwrap();
    fs::write(v2_combined.join("AcmeStudio-2.0.0-linux-x86_64.AppImage"), &lin_v2_bytes).unwrap();

    let delta_dir = tmp.path().join("deltas");
    let mut delta_opts = DeltaOptions::batch(&v1_dir, &v2_combined, &delta_dir);
    delta_opts.private_key = Some(PrivateKeySource::EnvVar("NV_UPDATER_KEY".to_owned()));
    delta_opts.verify = true;
    let delta_summary = run_delta(&delta_opts, &env).expect("batch delta");
    assert_eq!(delta_summary.patches.len(), 2);
    assert!(delta_summary.total_savings_percent > 90.0);
    assert!(delta_dir.join(DELTA_INDEX_FILENAME).is_file());
    for p in &delta_summary.patches {
        assert!(p.verified && p.signed);
        let raw = fs::read(&p.delta_path).unwrap();
        assert_eq!(&raw[0..8], b"NVDELTA1");
        assert_eq!(u32::from_le_bytes(raw[8..12].try_into().unwrap()), 1);
        assert_eq!(u64::from_le_bytes(raw[16..24].try_into().unwrap()), p.base_bytes);
        assert_eq!(u64::from_le_bytes(raw[24..32].try_into().unwrap()), p.target_bytes);
        assert_eq!(parse_nvdelta_header(&raw).unwrap().target_len.raw(), p.target_bytes);
    }

    let first_patch = &delta_summary.patches[0];
    let verify_delta = run_delta(
        &DeltaOptions {
            mode: DeltaMode::Verify {
                from: first_patch.from_path.clone(),
                delta: first_patch.delta_path.clone(),
                expected_to: first_patch.to_path.clone(),
                public_key: Some(pub_path.display().to_string()),
            },
            level: DEFAULT_DELTA_ZSTD_LEVEL,
            private_key: None,
            verify: true,
            dry_run: false,
        },
        &env,
    )
    .expect("verify delta");
    assert!(verify_delta.patches[0].verified && verify_delta.patches[0].signed);

    let sign_rep = run_sign(
        &SignOptions {
            inputs: vec![v2_combined.clone()],
            sums_out: None,
            private_key: Some(PrivateKeySource::File(key_path)),
            force: false,
            dry_run: false,
        },
        &env,
    )
    .expect("run_sign");
    assert_eq!(sign_rep.artifacts.len(), 2);
    assert!(sign_rep.artifacts[0].filename < sign_rep.artifacts[1].filename);

    let verify_rep = run_verify(&VerifyOptions {
        target: v2_combined,
        public_key: pub_path.display().to_string(),
        require_sums_signature: true,
    })
    .expect("run_verify");
    assert!(verify_rep.sums_signature_verified);
    assert_eq!(verify_rep.artifacts.len(), 2);

    let notes_file = tmp.path().join("RELEASE_NOTES.md");
    fs::write(&notes_file, "Added faster GPU pipeline & <zero-copy> delta updates!").unwrap();

    let web_dir = tmp.path().join("web-dist");
    fs::create_dir_all(web_dir.join("assets")).unwrap();
    let web_wasm = b"\x00asm\x01\x00\x00\x00";
    let web_sw = b"self.addEventListener('message', () => {});";
    let web_nvmanifest = b"NVAM0001fake-manifest";
    fs::write(web_dir.join("index.html"), "<!doctype html><h1>Acme</h1>").unwrap();
    fs::write(web_dir.join("assets/app.js"), "console.log('v2');").unwrap();
    fs::write(web_dir.join("assets/app.wasm"), web_wasm).unwrap();
    fs::write(web_dir.join("assets.nvmanifest"), web_nvmanifest).unwrap();
    fs::write(web_dir.join("sw.js"), web_sw).unwrap();

    let out_dir = tmp.path().join("release-out");
    let latest_out = out_dir.join("latest.json");
    let appcast_out = out_dir.join("appcast.xml");
    let appinstaller_out = out_dir.join("AcmeStudio.appinstaller");
    let sw_out = out_dir.join("sw-manifest.json");

    let manifest_rep = run_manifest(
        &ManifestOptions {
            package_manifests: vec![v2_mac_json, v2_win_json, v2_lin_json],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 20,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/releases/v2.0.0/".to_owned(),
            notes: Some(format!("@{}", notes_file.display())),
            rollout_percent: 75,
            mandatory: true,
            expires_hours: 72,
            published_at: Some(1_750_000_000),
            key_id: Some("prod-2026".to_owned()),
            delta_dir: Some(delta_dir),
            private_key: Some(PrivateKeySource::EnvVar("NV_UPDATER_KEY".to_owned())),
            out: latest_out.clone(),
            sparkle: Some(SparkleEmitConfig {
                out: appcast_out.clone(),
                title: Some("Acme Studio & Co Changelog".to_owned()),
                link: Some("https://acme.invalid/releases".to_owned()),
                minimum_system_version: Some("13.0".to_owned()),
                build_number: Some("200".to_owned()),
            }),
            appinstaller: Some(AppInstallerEmitConfig {
                out: appinstaller_out.clone(),
                appinstaller_uri: None,
                msix_uri: None,
                identity_name: None,
                publisher: Some("CN=Acme Studio Inc".to_owned()),
                processor_architecture: None,
                hours_between_checks: 12,
            }),
            sw_manifest: Some(SwManifestEmitConfig {
                out: sw_out.clone(),
                web_dir,
                base_url: None,
                cache_prefix: Some("acme-sw".to_owned()),
            }),
            dry_run: false,
        },
        &env,
    )
    .expect("run_manifest");
    assert!(manifest_rep.signed);

    // Parse latest.json outer envelope with JsonScanner (exact parser in nativeview-updater).
    let latest_bytes = fs::read(&latest_out).unwrap();
    let mut scanner = JsonScanner::from_bytes(
        &latest_bytes,
        JsonLimits { max_depth: 16, max_bytes: MAX_MANIFEST_BYTES, max_members: 4096 },
    )
    .expect("scanner");
    scanner.begin_object().unwrap();
    let mut keys_seen = 0u8;
    while let Some(k) = scanner.next_key().unwrap() {
        match &*k {
            "key_id" | "signature" | "payload" => {
                let _ = scanner.parse_str().unwrap();
                keys_seen += 1;
            }
            _ => scanner.skip_value().unwrap(),
        }
    }
    scanner.finish().unwrap();
    assert_eq!(keys_seen, 3);

    let verified_payload = verify_native_manifest_bytes(
        &latest_bytes,
        &[("prod-2026".to_owned(), keygen_rep.public_key_base64.clone())],
        1_750_000_100,
    )
    .expect("verify latest.json");
    assert_eq!(verified_payload.version, "2.0.0");
    assert_eq!(verified_payload.sequence, 20);
    assert_eq!(verified_payload.expires_at, 1_750_000_000 + 72 * 3600);
    assert!(verified_payload.platforms["macos-arm64"].deltas.contains_key("1.0.0"));
    assert!(verified_payload.platforms["linux-x86_64"].deltas.contains_key("1.0.0"));

    // Verify Sparkle appcast.xml with roxmltree + verify Ed25519 signature over Sparkle-compatible `.dmg`.
    let appcast_xml = fs::read_to_string(&appcast_out).unwrap();
    let xml_doc = roxmltree::Document::parse(&appcast_xml).expect("valid appcast XML");
    let enclosure = xml_doc
        .descendants()
        .find(|n| n.has_tag_name("enclosure") && n.attribute("url").unwrap().ends_with(".dmg"))
        .expect("primary Sparkle .dmg enclosure");
    let sparkle_ns = "http://www.andymatuschak.org/xml-namespaces/sparkle";
    let ed_sig = STANDARD.decode(enclosure.attribute((sparkle_ns, "edSignature")).unwrap()).unwrap();
    verify_ed25519(&keygen_rep.public_key_base64, &mac_v2_dmg_bytes, &ed_sig).unwrap();
    assert!(!appcast_xml.contains(".tar.zst"), "Sparkle must exclude .tar.zst");
    assert!(appcast_xml.contains("<sparkle:minimumSystemVersion>13.0</sparkle:minimumSystemVersion>"));
    assert!(appcast_xml.contains("<sparkle:version>200</sparkle:version>"));
    assert!(!appcast_xml.contains(".nvdelta"), "Sparkle must never advertise NVDELTA1 patches");

    // Verify Windows .appinstaller XML.
    let ai_xml = fs::read_to_string(&appinstaller_out).unwrap();
    let ai_doc = roxmltree::Document::parse(&ai_xml).unwrap();
    assert_eq!(ai_doc.root_element().attribute("Version"), Some("2.0.0.0"));
    let main_pkg = ai_doc.descendants().find(|n| n.has_tag_name("MainPackage")).unwrap();
    assert_eq!(main_pkg.attribute("ProcessorArchitecture"), Some("x64"));
    assert_eq!(main_pkg.attribute("Publisher"), Some("CN=Acme Studio Inc"));

    // Verify unified Web sw-manifest.json schema matching `packages/modules/updater/web/js/host.js`.
    let sw_doc: SwManifest = serde_json::from_str(&fs::read_to_string(&sw_out).unwrap()).unwrap();
    assert_eq!(sw_doc.schema_version, SW_MANIFEST_SCHEMA_VERSION);
    assert_eq!(sw_doc.version, "2.0.0");
    assert_eq!(sw_doc.strategy, DEFAULT_SW_STRATEGY);
    assert_eq!(sw_doc.revision.len(), 64);
    assert!(sw_doc.cache_name.starts_with("acme-sw-"), "cache_name={}", sw_doc.cache_name);
    assert_eq!(sw_doc.wasm_hash.as_deref(), Some(sha256_bytes_hex(web_wasm).as_str()));
    assert_eq!(sw_doc.sw_hash.as_deref(), Some(sha256_bytes_hex(web_sw).as_str()));
    assert_eq!(sw_doc.assets_hash.as_deref(), Some(sha256_bytes_hex(web_nvmanifest).as_str()));
    assert_eq!(
        sw_doc.assets_manifest_url.as_deref(),
        Some("https://cdn.acme.invalid/releases/v2.0.0/pwa/assets.nvmanifest")
    );
    let urls: Vec<&str> = sw_doc.precache.iter().map(|e| e.url.as_str()).collect();
    assert!(urls.contains(&"https://cdn.acme.invalid/releases/v2.0.0/pwa/index.html"), "{urls:?}");
    assert!(urls.contains(&"https://cdn.acme.invalid/releases/v2.0.0/pwa/assets/app.js"), "{urls:?}");
    assert!(!urls.iter().any(|u| u.ends_with("/sw.js")), "sw.js must not be precached");
    // Every precache URL must match its planned release-plan.json destination 1:1.
    let plan = ReleasePublicationPlan::read_file(&out_dir.join(RELEASE_PLAN_FILENAME)).unwrap();
    for entry in &sw_doc.precache {
        assert!(
            plan.files.iter().any(|p| p.public_url == entry.url && !p.immutable),
            "sw-manifest precache URL '{}' missing mutable release-plan entry",
            entry.url
        );
    }
}
