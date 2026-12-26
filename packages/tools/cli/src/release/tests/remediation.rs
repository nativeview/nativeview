//! Targeted regression tests for Wave A2 Astra findings across `release::layout`,
//! `release::manifest` (digest verification, cross-manifest consistency, Sparkle enclosures,
//! persisted MSIX identity), `release::sign` (`--force` atomicity), and `release::delta` size caps.

use std::fs;

use crate::net::MapEnv;
use crate::release::*;

use super::{synthetic_binary, write_artifact};

#[test]
fn publication_layout_expands_templates_and_inverts_urls_to_keys() {
    let vars = LayoutVars {
        channel: "beta",
        version: "2.1.0",
        target: Some("macos"),
        arch: Some("arm64"),
    };
    let expanded = expand_layout_template(
        "https://cdn.acme.invalid/{{channel}}/{{target}}/{{arch}}/{{version}}/app.dmg",
        &vars,
    )
    .unwrap();
    assert_eq!(expanded, "https://cdn.acme.invalid/beta/macos/arm64/2.1.0/app.dmg");

    // Unknown or unresolved placeholder fails cleanly.
    assert!(expand_layout_template("https://cdn.acme.invalid/{{unknown}}/latest.json", &vars).is_err());
    let no_target = LayoutVars { channel: "stable", version: "1.0.0", target: None, arch: None };
    assert!(expand_layout_template("https://cdn.acme.invalid/{{target}}/latest.json", &no_target).is_err());

    // Endpoint template expands {{channel}} and maps feeds vs versioned artifacts 1:1 with S3 prefix!
    let layout = ReleasePublicationLayout::from_endpoint_template(
        "https://cdn.acme.invalid/releases/{{channel}}/latest.json",
        "beta",
        "2.1.0",
    )
    .unwrap()
    .with_prefix(Some("releases/{{channel}}"))
    .unwrap();
    assert_eq!(layout.feed_url("latest.json"), "https://cdn.acme.invalid/releases/beta/latest.json");
    assert_eq!(
        layout.artifact_url("Acme-2.1.0.dmg"),
        "https://cdn.acme.invalid/releases/beta/2.1.0/Acme-2.1.0.dmg"
    );
    assert_eq!(layout.feed_object_key("latest.json"), "releases/beta/latest.json");
    assert_eq!(layout.artifact_object_key("Acme-2.1.0.dmg"), "releases/beta/2.1.0/Acme-2.1.0.dmg");
    assert_eq!(
        layout.url_to_object_key(&layout.artifact_url("Acme-2.1.0.dmg")).as_deref(),
        Some("releases/beta/2.1.0/Acme-2.1.0.dmg")
    );
    assert_eq!(
        layout.url_to_object_key(&layout.feed_url("latest.json")).as_deref(),
        Some("releases/beta/latest.json")
    );
}

#[test]
fn manifest_rejects_tampered_artifact_conflicting_metadata_and_avoids_rescan() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();

    let dir_a = tmp.path().join("mac");
    let art_a = write_artifact(&dir_a, "Acme-1.0.0-macos-arm64.tar.zst", "tar-zst", "macos", "aarch64", b"original-mac-bytes");
    let manifest_a = dir_a.join("package-artifacts.json");
    fs::write(
        &manifest_a,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.app".to_owned(),
            version: "1.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![art_a],
        })
        .unwrap(),
    )
    .unwrap();

    // Unregistered loose file in dir_a must NOT be picked up when package-artifacts.json is loaded!
    fs::write(dir_a.join("Acme-1.0.0-linux-x86_64.AppImage"), b"rogue-unregistered-linux").unwrap();

    let ok_rep = run_manifest(
        &ManifestOptions {
            package_manifests: vec![manifest_a.clone()],
            artifact_dirs: vec![dir_a.clone()],
            version: None,
            app_id: None,
            sequence: 1,
            channel: None,
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: None,
            dry_run: true,
        },
        &env,
    )
    .unwrap();
    assert!(ok_rep.payload.platforms.contains_key("macos-arm64"));
    assert!(
        !ok_rep.payload.platforms.contains_key("linux-x86_64"),
        "must never re-scan dir when its package-artifacts.json was already loaded"
    );

    // Tamper artifact on disk -> MUST reject digest mismatch!
    fs::write(dir_a.join("Acme-1.0.0-macos-arm64.tar.zst"), b"TAMPERED-mac-bytes").unwrap();
    let tamper_err = run_manifest(
        &ManifestOptions {
            package_manifests: vec![manifest_a.clone()],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 1,
            channel: None,
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: None,
            dry_run: true,
        },
        &env,
    )
    .unwrap_err();
    assert!(tamper_err.contains("does not match"), "{tamper_err}");

    // Restore file, then test conflicting app_id and conflicting channel across merged manifests.
    fs::write(dir_a.join("Acme-1.0.0-macos-arm64.tar.zst"), b"original-mac-bytes").unwrap();
    let dir_b = tmp.path().join("lin");
    let art_b = write_artifact(&dir_b, "Acme-1.0.0-linux-x86_64.AppImage", "appimage", "linux", "x86_64", b"lin-bytes");
    let manifest_b = dir_b.join("package-artifacts.json");

    fs::write(
        &manifest_b,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Other".to_owned(),
            app_id: "com.other.app".to_owned(),
            version: "1.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![art_b.clone()],
        })
        .unwrap(),
    )
    .unwrap();
    let id_err = run_manifest(
        &ManifestOptions {
            package_manifests: vec![manifest_a.clone(), manifest_b.clone()],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 1,
            channel: None,
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: None,
            dry_run: true,
        },
        &env,
    )
    .unwrap_err();
    assert!(id_err.contains("conflicting app_id"), "{id_err}");

    fs::write(
        &manifest_b,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.app".to_owned(),
            version: "1.0.0".to_owned(),
            channel: "beta".to_owned(),
            artifacts: vec![art_b],
        })
        .unwrap(),
    )
    .unwrap();
    let ch_err = run_manifest(
        &ManifestOptions {
            package_manifests: vec![manifest_a, manifest_b],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 1,
            channel: None,
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: None,
            dry_run: true,
        },
        &env,
    )
    .unwrap_err();
    assert!(ch_err.contains("conflicting channels"), "{ch_err}");
}

#[test]
fn sparkle_prefers_dmg_over_tar_zst_carries_build_number_and_omits_nvdelta() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();
    let mac_dir = tmp.path().join("mac");
    let zst = write_artifact(&mac_dir, "Acme-2.0.0-macos-arm64.tar.zst", "tar-zst", "macos", "aarch64", b"zst-data");
    let dmg = write_artifact(&mac_dir, "Acme-2.0.0-macos-arm64.dmg", "dmg", "macos", "aarch64", b"dmg-data");
    let pm = mac_dir.join("package-artifacts.json");
    fs::write(
        &pm,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.app".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![zst, dmg],
        })
        .unwrap(),
    )
    .unwrap();

    // Create a valid NVDELTA1 delta directory alongside to ensure Sparkle NEVER puts .nvdelta in appcast.xml!
    let v1 = tmp.path().join("v1");
    fs::create_dir_all(&v1).unwrap();
    fs::write(v1.join("Acme-1.0.0-macos-arm64.tar.zst"), b"zst-v1-data").unwrap();
    let delta_dir = tmp.path().join("deltas");
    let mut dopts = DeltaOptions::batch(&v1, &mac_dir, &delta_dir);
    dopts.verify = true;
    run_delta(&dopts, &env).unwrap();

    let appcast_out = tmp.path().join("out/appcast.xml");
    let rep = run_manifest(
        &ManifestOptions {
            package_manifests: vec![pm],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 7,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: Some(delta_dir),
            private_key: None,
            out: tmp.path().join("out/latest.json"),
            sparkle: Some(SparkleEmitConfig {
                out: appcast_out.clone(),
                title: None,
                link: None,
                minimum_system_version: None,
                build_number: Some("2026.42".to_owned()),
            }),
            appinstaller: None,
            sw_manifest: None,
            dry_run: false,
        },
        &env,
    )
    .unwrap();

    // Native latest.json still prefers .tar.zst and carries the NVDELTA1 patch.
    assert!(rep.payload.platforms["macos-arm64"].url.ends_with("/2.0.0/Acme-2.0.0-macos-arm64.tar.zst"));
    assert!(rep.payload.platforms["macos-arm64"].deltas.contains_key("1.0.0"));

    // Sparkle appcast.xml MUST prefer .dmg, emit build_number "2026.42", and NEVER advertise .nvdelta!
    let xml = fs::read_to_string(&appcast_out).unwrap();
    assert!(xml.contains("Acme-2.0.0-macos-arm64.dmg"), "{xml}");
    assert!(!xml.contains(".tar.zst"), "{xml}");
    assert!(xml.contains("<sparkle:version>2026.42</sparkle:version>"), "{xml}");
    assert!(xml.contains("sparkle:version=\"2026.42\""), "{xml}");
    assert!(!xml.contains("<sparkle:deltas>"), "{xml}");
    assert!(!xml.contains(".nvdelta"), "{xml}");

    // Direct render_appcast_xml also explicitly rejects .nvdelta inside SparkleDeltaItem.
    let bad_sparkle = render_appcast_xml(&SparkleAppcastOptions {
        title: "Acme".to_owned(),
        link: None,
        description: None,
        language: None,
        items: vec![SparkleReleaseItem {
            title: "v2.0.0".to_owned(),
            version: "42".to_owned(),
            short_version: "2.0.0".to_owned(),
            published_at: None,
            release_notes: None,
            minimum_system_version: None,
            channel: None,
            url: "https://cdn.acme.invalid/2.0.0/Acme.dmg".to_owned(),
            length: 10,
            ed_signature: None,
            os: Some("macos".to_owned()),
            mime_type: None,
            deltas: vec![SparkleDeltaItem {
                from_version: "1.0.0".to_owned(),
                url: "https://cdn.acme.invalid/2.0.0/Acme.from-1.0.0.nvdelta".to_owned(),
                length: 5,
                ed_signature: None,
            }],
        }],
    });
    assert!(bad_sparkle.unwrap_err().contains("NVDELTA1"));
}

#[test]
fn appinstaller_uses_persisted_msix_identity_and_rejects_ambiguous_or_missing_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();
    let win_dir = tmp.path().join("win");

    let mut msix_x64 = write_artifact(&win_dir, "Acme-2.0.0-x64.msix", "msix", "windows", "x86_64", b"msix-x64");
    msix_x64.msix_identity = Some(MsixPackageIdentity {
        name: "AcmeCorp.Studio".to_owned(),
        publisher: "CN=Acme Corporation, O=Acme Corp, C=US".to_owned(),
        version: "2.0.0.42".to_owned(),
        processor_arch: "x64".to_owned(),
    });
    let mut msix_arm64 = write_artifact(&win_dir, "Acme-2.0.0-arm64.msix", "msix", "windows", "aarch64", b"msix-arm64");
    msix_arm64.msix_identity = Some(MsixPackageIdentity {
        name: "AcmeCorp.Studio".to_owned(),
        publisher: "CN=Acme Corporation, O=Acme Corp, C=US".to_owned(),
        version: "2.0.0.42".to_owned(),
        processor_arch: "arm64".to_owned(),
    });

    // 1. Ambiguous multi-MSIX without processor_architecture MUST fail cleanly!
    let multi_pm = win_dir.join("package-artifacts.json");
    fs::write(
        &multi_pm,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![msix_x64.clone(), msix_arm64],
        })
        .unwrap(),
    )
    .unwrap();

    let ambig_err = run_manifest(
        &ManifestOptions {
            package_manifests: vec![multi_pm.clone()],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 1,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("out/latest.json"),
            sparkle: None,
            appinstaller: Some(AppInstallerEmitConfig {
                out: tmp.path().join("out/Acme.appinstaller"),
                appinstaller_uri: None,
                msix_uri: None,
                identity_name: None,
                publisher: None,
                processor_architecture: None,
                hours_between_checks: 24,
            }),
            sw_manifest: None,
            dry_run: true,
        },
        &env,
    )
    .unwrap_err();
    assert!(ambig_err.contains("ambiguous multi-MSIX"), "{ambig_err}");

    // 2. Disambiguating with processor_architecture="arm64" reads persisted msix_identity verbatim!
    let ai_out = tmp.path().join("out/Acme-arm64.appinstaller");
    run_manifest(
        &ManifestOptions {
            package_manifests: vec![multi_pm],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 1,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("out/latest.json"),
            sparkle: None,
            appinstaller: Some(AppInstallerEmitConfig {
                out: ai_out.clone(),
                appinstaller_uri: None,
                msix_uri: None,
                identity_name: None,
                publisher: None,
                processor_architecture: Some("arm64".to_owned()),
                hours_between_checks: 24,
            }),
            sw_manifest: None,
            dry_run: false,
        },
        &env,
    )
    .unwrap();
    let ai_xml = fs::read_to_string(&ai_out).unwrap();
    assert!(ai_xml.contains("Name=\"AcmeCorp.Studio\""), "{ai_xml}");
    assert!(ai_xml.contains("Publisher=\"CN=Acme Corporation, O=Acme Corp, C=US\""), "{ai_xml}");
    assert!(ai_xml.contains("Version=\"2.0.0.42\""), "{ai_xml}");
    assert!(ai_xml.contains("ProcessorArchitecture=\"arm64\""), "{ai_xml}");
    assert!(ai_xml.contains("Uri=\"https://cdn.acme.invalid/releases/2.0.0/Acme-2.0.0-arm64.msix\""), "{ai_xml}");

    // 3. Missing msix_identity without explicit publisher MUST fail cleanly (never synthesize CN=<app_name>)!
    let mut no_id = msix_x64;
    no_id.msix_identity = None;
    let no_id_pm = tmp.path().join("win-noid/package-artifacts.json");
    fs::create_dir_all(no_id_pm.parent().unwrap()).unwrap();
    fs::write(
        &no_id_pm,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![no_id],
        })
        .unwrap(),
    )
    .unwrap();
    let pub_err = run_manifest(
        &ManifestOptions {
            package_manifests: vec![no_id_pm],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 1,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("out/latest2.json"),
            sparkle: None,
            appinstaller: Some(AppInstallerEmitConfig {
                out: tmp.path().join("out/Acme2.appinstaller"),
                appinstaller_uri: None,
                msix_uri: None,
                identity_name: None,
                publisher: None,
                processor_architecture: None,
                hours_between_checks: 24,
            }),
            sw_manifest: None,
            dry_run: true,
        },
        &env,
    )
    .unwrap_err();
    assert!(pub_err.contains("publisher") && pub_err.contains("refusing to synthesize"), "{pub_err}");
}

#[test]
fn sign_force_checks_all_outputs_before_writing_and_delta_enforces_size_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let kp = generate_ed25519_keypair().unwrap();
    let env = MapEnv::default();

    let dir = tmp.path().join("dist");
    fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.bin");
    let b = dir.join("b.bin");
    fs::write(&a, b"aaa").unwrap();
    fs::write(&b, b"bbb").unwrap();

    // Pre-create ONLY `b.bin.sig` -> run_sign(force=false) MUST fail BEFORE writing a.bin.sig or SHA256SUMS.txt!
    let b_sig = sig_path_for(&b);
    fs::write(&b_sig, "sentinel-existing-sig\n").unwrap();

    let err = run_sign(
        &SignOptions {
            inputs: vec![dir.clone()],
            sums_out: None,
            private_key: Some(PrivateKeySource::Secret(crate::net::SecretValue::new("KEY", kp.pkcs8_pem.clone()))),
            force: false,
            dry_run: false,
        },
        &env,
    )
    .unwrap_err();
    assert!(err.contains("refusing to overwrite") && err.contains("b.bin.sig"), "{err}");
    assert!(!dir.join(SHA256SUMS_FILENAME).exists(), "SHA256SUMS.txt must not be written on pre-flight collision");
    assert!(!sig_path_for(&a).exists(), "a.bin.sig must not be written on pre-flight collision");
    assert_eq!(fs::read_to_string(&b_sig).unwrap(), "sentinel-existing-sig\n");

    // With force=true -> succeeds and overwrites all outputs!
    let make_opts = |force: bool| SignOptions {
        inputs: vec![dir.clone()],
        sums_out: None,
        private_key: Some(PrivateKeySource::Secret(crate::net::SecretValue::new("KEY", kp.pkcs8_pem.clone()))),
        force,
        dry_run: false,
    };
    run_sign(&make_opts(true), &env).unwrap();
    assert!(dir.join(SHA256SUMS_FILENAME).is_file());
    assert!(sig_path_for(&dir.join(SHA256SUMS_FILENAME)).is_file());
    assert!(sig_path_for(&a).is_file());

    // Re-running with force=false now refuses default SHA256SUMS.txt + .sig collisions!
    let err2 = run_sign(&make_opts(false), &env).unwrap_err();
    assert!(err2.contains("SHA256SUMS.txt") && err2.contains("--force"), "{err2}");

    // NVDELTA1 size cap enforced identically for create_nvdelta and parse_nvdelta_header.
    assert!(validate_delta_target_len(MAX_DELTA_TARGET_BYTES).is_ok());
    let cap_err = validate_delta_target_len(MAX_DELTA_TARGET_BYTES + 1).unwrap_err();
    assert!(cap_err.contains("exceeds safety cap"), "{cap_err}");
    let base = synthetic_binary(1, 256, &[]);
    let target = synthetic_binary(1, 256, &[(10, 0xAA)]);
    let patch = create_nvdelta(&base, &target, 3).unwrap();
    assert_eq!(apply_nvdelta(&base, &patch).unwrap(), target);
}

#[test]
fn sparkle_rejects_tar_zst_only_and_manifest_rejects_channel_override_and_relocates_nested() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();
    let base_opts = |pm: std::path::PathBuf, ch: Option<&str>, out: &str| ManifestOptions {
        package_manifests: vec![pm],
        artifact_dirs: Vec::new(),
        version: None,
        app_id: None,
        sequence: 1,
        channel: ch.map(str::to_owned),
        base_url: "https://cdn.acme.invalid/releases".to_owned(),
        notes: None,
        rollout_percent: 100,
        mandatory: false,
        expires_hours: 24,
        published_at: Some(1_750_000_000),
        key_id: None,
        delta_dir: None,
        private_key: None,
        out: tmp.path().join(out),
        sparkle: None,
        appinstaller: None,
        sw_manifest: None,
        dry_run: true,
    };

    // 1. `.tar.zst`-only macOS inventory MUST fail when Sparkle appcast is requested (P1-15).
    let mac_dir = tmp.path().join("mac");
    let zst = write_artifact(&mac_dir, "Acme-2.0.0-macos-arm64.tar.zst", "tar-zst", "macos", "aarch64", b"zst-only");
    let pm = mac_dir.join("package-artifacts.json");
    let write_pm = |path: &std::path::Path, art: ReleasePackageArtifact| {
        fs::write(
            path,
            serde_json::to_string_pretty(&ReleasePackageManifest {
                schema_version: 1,
                app_name: "Acme".to_owned(),
                app_id: "com.acme.app".to_owned(),
                version: "2.0.0".to_owned(),
                channel: "stable".to_owned(),
                artifacts: vec![art],
            })
            .unwrap(),
        )
        .unwrap();
    };
    write_pm(&pm, zst.clone());
    let mut sparkle_opts = base_opts(pm.clone(), None, "out/latest.json");
    sparkle_opts.sparkle = Some(SparkleEmitConfig {
        out: tmp.path().join("out/appcast.xml"),
        title: None,
        link: None,
        minimum_system_version: None,
        build_number: None,
    });
    let sparkle_err = run_manifest(&sparkle_opts, &env).unwrap_err();
    assert!(sparkle_err.contains("no Sparkle-compatible macOS archive"), "{sparkle_err}");

    // 2. Contradictory explicit --channel vs package-artifacts.json MUST fail cleanly (P0-6).
    let ch_err = run_manifest(&base_opts(pm, Some("beta"), "out/latest2.json"), &env).unwrap_err();
    assert!(ch_err.contains("contradicts"), "{ch_err}");

    // 3. Relocated nested artifact (old runner path missing, moved into `export/` subdir) resolves!
    let relocated_dir = tmp.path().join("relocated");
    fs::create_dir_all(relocated_dir.join("export")).unwrap();
    fs::write(relocated_dir.join("export/Acme-2.0.0-macos-arm64.tar.zst"), b"zst-only").unwrap();
    let mut relocated_art = zst;
    relocated_art.path = Some(tmp.path().join("nonexistent-runner/export/Acme-2.0.0-macos-arm64.tar.zst"));
    let reloc_pm = relocated_dir.join("package-artifacts.json");
    write_pm(&reloc_pm, relocated_art);
    let rep = run_manifest(&base_opts(reloc_pm, None, "out/latest3.json"), &env).unwrap();
    assert!(rep.payload.platforms.contains_key("macos-arm64"));
}
