//! Full cross-crate end-to-end acceptance test exercising the compiled `nv` CLI binary
//! (`nv package`, `nv release`, `nv deploy`) together with `nativeview-updater`'s public
//! production factory (`build_production_engine_from_config`), real `HttpFeedFetcher`, real
//! `DefaultPayloadStager`, real `NVDELTA1` delta reconstruction, real compiled child-process
//! desktop swap & crash rollback, real `NVAM0001` OTA staging + `BootToken` confirmation, and
//! `ReleasePublicationLayout` 1:1 URL-to-S3-object-key parity over a real loopback HTTP server.

#[path = "packaging_updater_e2e/helpers.rs"]
mod helpers;
#[path = "packaging_updater_e2e/wave_d2.rs"]
mod wave_d2;
#[path = "packaging_updater_e2e/wave_e2.rs"]
mod wave_e2;
#[path = "packaging_updater_e2e/wave_f2.rs"]
mod wave_f2;

use std::fs;
use std::path::PathBuf;

use nativeview_abi::NV_GUEST_ABI_VERSION;
use nativeview_cli::manifest::NvManifest;
use nativeview_cli::release::{
    parse_nvdelta_header, ReleasePublicationLayout, WasmGuestMeta, NVDELTA_HEADER_LEN,
    NVDELTA_MAGIC,
};
use nativeview_hash::sha256_hex;
use nativeview_tables::tables::core_tables_schema_hash;
use nativeview_updater::config::{
    build_production_engine_from_config, UpdaterRuntimeConfig, UPDATER_CONFIG_FILENAME,
};
use nativeview_updater::{UpdateCheckOptions, UpdateKind};

use helpers::{
    exercise_real_process_swap_and_rollback, extract_getting_started_updater_toml,
    find_file_with_ext, has_sparkle_compatible_macos_archive, make_synthetic_payload,
    read_tar_zst_file, run_nv, verify_release_plan_s3_parity_for_stable_and_beta,
    write_app_scaffold, write_build_inventory, zip_contains_entry_name, LoopbackServer,
    CANONICAL_MANIFEST_TOML,
};

#[test]
fn canonical_and_documented_updater_manifests_parse_cleanly() {
    let canonical = NvManifest::parse_toml(CANONICAL_MANIFEST_TOML)
        .expect("canonical updater+package+deploy manifest");
    let docs_toml = extract_getting_started_updater_toml();
    let docs = NvManifest::parse_toml(&docs_toml)
        .unwrap_or_else(|e| panic!("getting-started.mdx TOML failed to parse: {e}\n{docs_toml}"));
    for parsed in [&canonical, &docs] {
        assert!(parsed.updater.enabled);
        assert_eq!(parsed.updater.channel, "stable");
        assert!(parsed.updater.delta);
        assert_eq!(parsed.updater.pubkeys.len(), 2);
        assert!(parsed.updater.sparkle);
        assert!(parsed.updater.appinstaller);
        assert!(parsed.updater.ota.enabled);
        assert_eq!(parsed.updater.ota.max_boot_attempts, 2);
    }
    assert_eq!(canonical.deploy.channels.len(), 2);
}

#[test]
fn live_packaging_release_updater_and_deploy_end_to_end() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();

    // Start real loopback HTTP/1.1 server serving the ReleasePublicationLayout root.
    let pub_dir = root.join("published");
    let server = LoopbackServer::start(pub_dir.clone());
    let layout = ReleasePublicationLayout::from_base_url(&server.base_url, "stable", "2.0.0")
        .expect("publication layout");
    let version_dir = pub_dir.join("2.0.0");
    fs::create_dir_all(&version_dir).unwrap();

    // 1. Keygen + `--write-manifest` + canonical `[updater]` / `[package]` / `[deploy]` manifest.
    let (app_v1, app_v2) = (root.join("app-v1"), root.join("app-v2"));
    let feed_endpoints = vec![layout.feed_url("latest.json")];
    write_app_scaffold(&app_v2, "2.0.0", &feed_endpoints, None);

    let (priv_key, pub_key) = (root.join("keys/release.pem"), root.join("keys/release.pub"));
    run_nv(
        &app_v2,
        &[
            "release", "keygen", "--out-private", priv_key.to_str().unwrap(),
            "--out-public", pub_key.to_str().unwrap(),
            "--write-manifest", app_v2.join("nativeview.toml").to_str().unwrap(),
            "--key-id", "prod-e2e",
        ],
        &[],
    );
    let pub_b64 = fs::read_to_string(&pub_key).expect("read pub").trim().to_owned();
    let parsed_v2 = NvManifest::load_for_dir(&app_v2).expect("valid v2 nativeview.toml");
    assert_eq!(parsed_v2.updater.pubkeys.get("prod-e2e").map(String::as_str), Some(pub_b64.as_str()));

    write_app_scaffold(&app_v1, "1.0.0", &feed_endpoints, Some(("prod-e2e", &pub_b64)));

    // 2. Real `nv package --from-build` with typed `nv-build-inventory.json` across targets.
    let host_linux_arch = std::env::consts::ARCH;
    let host_linux_triple = if host_linux_arch == "aarch64" {
        "aarch64-unknown-linux-gnu"
    } else {
        "x86_64-unknown-linux-gnu"
    };
    let (stage_lin_v1, stage_lin_v2) = (root.join("stage/linux-v1"), root.join("stage/linux-v2"));
    fs::create_dir_all(&stage_lin_v1).unwrap();
    fs::create_dir_all(&stage_lin_v2).unwrap();
    let mut bin_v1 = make_synthetic_payload(7, 256 * 1024, &[]);
    let mut bin_v2 = make_synthetic_payload(7, 256 * 1024, &[(1024, 0xAA), (8192, 0xBB), (65_536, 0xCC)]);
    bin_v1[..4].copy_from_slice(b"\x7fELF");
    bin_v2[..4].copy_from_slice(b"\x7fELF");
    fs::write(stage_lin_v1.join("acme-studio"), &bin_v1).unwrap();
    fs::write(stage_lin_v2.join("acme-studio"), &bin_v2).unwrap();
    fs::write(stage_lin_v1.join("libnativeview_updater.so"), b"\x7fELF-updater-v1").unwrap();
    fs::write(stage_lin_v2.join("libnativeview_updater.so"), b"\x7fELF-updater-v2").unwrap();
    write_build_inventory(
        &stage_lin_v1, "linux", host_linux_triple, host_linux_arch, "1.0.0", "acme-studio",
        None, &["libnativeview_updater.so"], &["updater"],
    );
    write_build_inventory(
        &stage_lin_v2, "linux", host_linux_triple, host_linux_arch, "2.0.0", "acme-studio",
        None, &["libnativeview_updater.so"], &["updater"],
    );
    let lin_inv_raw = fs::read_to_string(stage_lin_v2.join("nv-build-inventory.json")).unwrap();
    assert!(lin_inv_raw.contains("libnativeview_updater.so") && lin_inv_raw.contains("\"updater\""));

    let (dist_v1_lin, dist_v2_lin) = (root.join("dist-v1/linux"), root.join("dist-v2/linux"));
    run_nv(
        &app_v1,
        &[
            "package", app_v1.to_str().unwrap(), "-t", "linux", "--format", "deb,tar.zst",
            "--from-build", stage_lin_v1.to_str().unwrap(), "--out", dist_v1_lin.to_str().unwrap(),
        ],
        &[],
    );
    run_nv(
        &app_v2,
        &[
            "package", app_v2.to_str().unwrap(), "-t", "linux", "--format", "deb,tar.zst",
            "--from-build", stage_lin_v2.to_str().unwrap(), "--out", dist_v2_lin.to_str().unwrap(),
        ],
        &[],
    );
    let deb_v2 = find_file_with_ext(&dist_v2_lin, ".deb");
    assert!(fs::read(&deb_v2).unwrap().starts_with(b"!<arch>\n"));
    let lin_v1_tar = find_file_with_ext(&dist_v1_lin, ".tar.zst");
    let lin_embedded_cfg = read_tar_zst_file(&lin_v1_tar, UPDATER_CONFIG_FILENAME)
        .expect("Linux .tar.zst must embed nv_updater_config.json");
    assert!(
        read_tar_zst_file(&lin_v1_tar, ".nv-install-root").is_some(),
        "Linux .tar.zst must embed .nv-install-root ownership marker"
    );
    assert!(
        read_tar_zst_file(&lin_v1_tar, "usr/lib/libnativeview_updater.so").is_some(),
        "Linux .tar.zst must bundle usr/lib/libnativeview_updater.so"
    );
    let lin_cfg_text = String::from_utf8(lin_embedded_cfg.clone()).unwrap();
    assert!(!lin_cfg_text.contains("PRIVATE KEY") && !lin_cfg_text.contains("private_key"));
    assert!(lin_cfg_text.contains("\"native_sequence\""), "embedded config must carry native_sequence: {lin_cfg_text}");
    assert!(lin_cfg_text.contains("\"updater\""), "embedded config must carry host_modules: {lin_cfg_text}");

    // Windows packaging with inventory + a11y_dll + nativeview_updater.dll + persisted `MsixPackageIdentity`.
    let stage_win_v2 = root.join("stage/windows-v2");
    fs::create_dir_all(&stage_win_v2).unwrap();
    fs::write(stage_win_v2.join("acme-studio.exe"), &bin_v2[..64 * 1024]).unwrap();
    fs::write(stage_win_v2.join("nativeview_accessibility_windows.dll"), b"MZ-a11y").unwrap();
    fs::write(stage_win_v2.join("nativeview_updater.dll"), b"MZ-updater").unwrap();
    write_build_inventory(
        &stage_win_v2, "windows", "x86_64-pc-windows-msvc", "x86_64", "2.0.0",
        "acme-studio.exe", Some("nativeview_accessibility_windows.dll"),
        &["nativeview_updater.dll"], &["updater"],
    );
    let dist_v2_win = root.join("dist-v2/windows");
    let mut win_envs: Vec<(&str, String)> = Vec::new();
    let win_formats = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let fake_bin = root.join("fake-tools");
            fs::create_dir_all(&fake_bin).unwrap();
            let makeappx = fake_bin.join("MakeAppx");
            fs::write(
                &makeappx,
                "#!/bin/sh\nset -eu\nout=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"/p\" ]; then out=\"$2\"; shift 2; else shift; fi\ndone\nprintf 'PK\\003\\004synthetic-msix' > \"$out\"\n",
            )
            .unwrap();
            fs::set_permissions(&makeappx, fs::Permissions::from_mode(0o755)).unwrap();
            let cur_path = std::env::var("PATH").unwrap_or_default();
            win_envs.push(("PATH", format!("{}:{cur_path}", fake_bin.display())));
            "msix,appinstaller,zip"
        }
        #[cfg(not(unix))]
        {
            "appinstaller,zip"
        }
    };
    let win_env_refs: Vec<(&str, &str)> = win_envs.iter().map(|(k, v)| (*k, v.as_str())).collect();
    run_nv(
        &app_v2,
        &[
            "package", app_v2.to_str().unwrap(), "-t", "windows", "--format", win_formats,
            "--from-build", stage_win_v2.to_str().unwrap(), "--out", dist_v2_win.to_str().unwrap(),
        ],
        &win_env_refs,
    );
    assert!(fs::read_to_string(find_file_with_ext(&dist_v2_win, ".appinstaller")).unwrap().contains("<AppInstaller"));
    let win_zip = find_file_with_ext(&dist_v2_win, ".zip");
    assert!(
        zip_contains_entry_name(&win_zip, "nativeview_updater.dll"),
        "Windows .zip must bundle nativeview_updater.dll"
    );
    assert!(
        zip_contains_entry_name(&win_zip, ".nv-install-root"),
        "Windows portable .zip must embed .nv-install-root ownership marker"
    );
    let win_pkg_json: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(dist_v2_win.join("package-artifacts.json")).unwrap(),
    )
    .unwrap();
    #[cfg(unix)]
    {
        let msix_entry = win_pkg_json["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["format"] == "msix")
            .expect("msix artifact persisted");
        assert_eq!(msix_entry["msix_identity"]["name"], "com.acme.studio");
        assert_eq!(msix_entry["msix_identity"]["publisher"], "CN=Acme Studio Inc, O=Acme, C=US");
        assert_eq!(msix_entry["msix_identity"]["version"], "2.0.0.0");
        assert_eq!(msix_entry["msix_identity"]["processor_arch"], "x64");
    }

    // Web `sw-manifest.json` + decoupled `sw.js` + embedded `nv_updater_config.json`.
    let stage_web_v2 = root.join("stage/web-v2/pwa");
    fs::create_dir_all(&stage_web_v2).unwrap();
    fs::write(stage_web_v2.join("index.html"), b"<!doctype html><h1>Acme v2</h1>").unwrap();
    fs::write(stage_web_v2.join("app.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
    let dist_v2_web = root.join("dist-v2/web");
    run_nv(
        &app_v2,
        &[
            "package", app_v2.to_str().unwrap(), "-t", "web", "--format", "sw-manifest,tar.zst",
            "--from-build", root.join("stage/web-v2").to_str().unwrap(),
            "--out", dist_v2_web.to_str().unwrap(),
        ],
        &[],
    );
    assert!(stage_web_v2.join(UPDATER_CONFIG_FILENAME).is_file());
    let sw_js = fs::read_to_string(stage_web_v2.join("sw.js")).unwrap();
    assert!(sw_js.contains("NV_SKIP_WAITING") && sw_js.contains("./sw-manifest.json"));
    assert!(!sw_js.contains("/app.wasm"), "sw.js must load precache dynamically from sw-manifest.json");

    // macOS real `.app` + `.pkg` (XAR) + `.tar.zst` (or Linux on non-macOS) + embedded config path.
    let (v1_delta_src, v2_delta_dst, embedded_v1_cfg_path, manifest_artifact_dirs) = {
        #[cfg(target_os = "macos")]
        {
            let (stage_mac_v1, stage_mac_v2) = (root.join("stage/macos-v1"), root.join("stage/macos-v2"));
            fs::create_dir_all(&stage_mac_v1).unwrap();
            fs::create_dir_all(&stage_mac_v2).unwrap();
            fs::copy("/usr/bin/true", stage_mac_v1.join("acme-studio")).expect("copy mach-o v1");
            fs::copy("/usr/bin/true", stage_mac_v2.join("acme-studio")).expect("copy mach-o v2");
            let updater_dylib = helpers::compile_test_dylib(&root.join("compiled-dylib"), "nativeview_updater");
            fs::copy(&updater_dylib, stage_mac_v1.join("libnativeview_updater.dylib")).unwrap();
            fs::copy(&updater_dylib, stage_mac_v2.join("libnativeview_updater.dylib")).unwrap();
            let mac_triple = if std::env::consts::ARCH == "aarch64" {
                "aarch64-apple-darwin"
            } else {
                "x86_64-apple-darwin"
            };
            write_build_inventory(
                &stage_mac_v1, "macos", mac_triple, std::env::consts::ARCH, "1.0.0", "acme-studio",
                None, &["libnativeview_updater.dylib"], &["updater"],
            );
            write_build_inventory(
                &stage_mac_v2, "macos", mac_triple, std::env::consts::ARCH, "2.0.0", "acme-studio",
                None, &["libnativeview_updater.dylib"], &["updater"],
            );
            let (dist_v1_mac, dist_v2_mac) = (root.join("dist-v1/macos"), root.join("dist-v2/macos"));
            run_nv(
                &app_v1,
                &[
                    "package", app_v1.to_str().unwrap(), "-t", "macos", "--format", "app,tar.zst",
                    "--from-build", stage_mac_v1.to_str().unwrap(), "--out", dist_v1_mac.to_str().unwrap(),
                ],
                &[],
            );
            run_nv(
                &app_v2,
                &[
                    "package", app_v2.to_str().unwrap(), "-t", "macos", "--format", "app,pkg,tar.zst",
                    "--from-build", stage_mac_v2.to_str().unwrap(), "--out", dist_v2_mac.to_str().unwrap(),
                ],
                &[],
            );
            let pkg_v2 = find_file_with_ext(&dist_v2_mac, ".pkg");
            assert!(fs::read(&pkg_v2).unwrap().starts_with(b"xar!"), "real macOS .pkg XAR magic");
            let cfg_in_app = dist_v1_mac.join("acme-studio.app/Contents/Resources").join(UPDATER_CONFIG_FILENAME);
            assert!(cfg_in_app.is_file(), "macOS .app must embed Contents/Resources/nv_updater_config.json");
            assert!(
                dist_v2_mac.join("acme-studio.app/Contents/Frameworks/libnativeview_updater.dylib").is_file(),
                "macOS .app must bundle Contents/Frameworks/libnativeview_updater.dylib"
            );
            (
                find_file_with_ext(&dist_v1_mac, ".tar.zst"),
                find_file_with_ext(&dist_v2_mac, ".tar.zst"),
                cfg_in_app,
                vec![dist_v2_mac, dist_v2_lin.clone(), dist_v2_win.clone()],
            )
        }
        #[cfg(not(target_os = "macos"))]
        {
            let extracted_cfg = root.join("extracted-v1").join(UPDATER_CONFIG_FILENAME);
            fs::create_dir_all(extracted_cfg.parent().unwrap()).unwrap();
            fs::write(&extracted_cfg, &lin_embedded_cfg).unwrap();
            (
                lin_v1_tar.clone(),
                find_file_with_ext(&dist_v2_lin, ".tar.zst"),
                extracted_cfg,
                vec![dist_v2_lin.clone(), dist_v2_win.clone()],
            )
        }
    };

    // Verify embedded v1.0.0 `nv_updater_config.json` has ZERO private keys and parses via UpdaterRuntimeConfig.
    let embedded_raw = fs::read_to_string(&embedded_v1_cfg_path).expect("read embedded config");
    assert!(!embedded_raw.contains("PRIVATE KEY") && !embedded_raw.contains("private_key"));
    let mut runtime_cfg = UpdaterRuntimeConfig::from_file(&embedded_v1_cfg_path)
        .expect("UpdaterRuntimeConfig parses embedded nv_updater_config.json");
    assert_eq!(runtime_cfg.app_id, "com.acme.studio");
    assert_eq!(runtime_cfg.native_version, "1.0.0");
    assert_eq!(runtime_cfg.endpoints, vec![layout.feed_url("latest.json")]);

    // 3. `nv release delta` (96-byte NVDELTA1) + `nv release sign` + `--verify` into ReleasePublicationLayout.
    let delta_dir = root.join("deltas");
    run_nv(
        &app_v2,
        &[
            "release", "delta",
            "--from-dir", v1_delta_src.parent().unwrap().to_str().unwrap(),
            "--to-dir", v2_delta_dst.parent().unwrap().to_str().unwrap(),
            "--out-dir", delta_dir.to_str().unwrap(),
            "--from-version", "1.0.0", "--to-version", "2.0.0",
            "--sign", "--private-key", priv_key.to_str().unwrap(), "--verify",
        ],
        &[],
    );
    // Linux packages have a second patch, for the `.deb`.
    let delta_name = format!("{}.from-1.0.0.nvdelta", v2_delta_dst.file_name().unwrap().to_str().unwrap());
    let delta_file = find_file_with_ext(&delta_dir, &delta_name);
    let delta_bytes = fs::read(&delta_file).expect("read nvdelta");
    assert_eq!(&delta_bytes[..8], NVDELTA_MAGIC);
    assert!(delta_bytes.len() > NVDELTA_HEADER_LEN);
    let parsed_delta_hdr = parse_nvdelta_header(&delta_bytes).expect("96-byte NVDELTA1 header");
    assert_eq!(parsed_delta_hdr.target_len.raw(), fs::metadata(&v2_delta_dst).unwrap().len());

    // Stage ALL immutable v2.0.0 artifacts under `<pub_dir>/2.0.0/` matching `ReleasePublicationLayout`.
    for dir in &manifest_artifact_dirs {
        for entry in fs::read_dir(dir).expect("read artifact dir").flatten() {
            let p = entry.path();
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if p.is_file()
                && name_s != "package-artifacts.json"
                && name_s != "nv-build-inventory.json"
                && !name_s.ends_with(".appinstaller")
            {
                fs::copy(&p, version_dir.join(&name)).expect("stage immutable artifact");
            }
        }
    }
    fs::copy(&delta_file, version_dir.join(delta_file.file_name().expect("delta filename")))
        .expect("stage delta artifact");

    run_nv(
        &app_v2,
        &["release", "sign", version_dir.to_str().unwrap(), "--private-key", priv_key.to_str().unwrap(), "--force"],
        &[],
    );
    run_nv(
        &app_v2,
        &["release", "sign", version_dir.to_str().unwrap(), "--verify", pub_key.to_str().unwrap()],
        &[],
    );

    // 4. `nv release manifest` (including `--appinstaller` consuming persisted `MsixPackageIdentity`!) + `nv release ota` with REAL non-zero `core_tables_schema_hash()`.
    let mut manifest_cmd: Vec<String> = vec!["release".into(), "manifest".into()];
    for d in &manifest_artifact_dirs {
        manifest_cmd.extend(["--artifacts".into(), d.to_str().unwrap().to_owned()]);
    }
    manifest_cmd.extend([
        "--version".into(), "2.0.0".into(), "--sequence".into(), "2".into(),
        "--channel".into(), "stable".into(), "--base-url".into(), server.base_url.clone(),
        "--notes".into(), "Live E2E release 2.0.0".into(), "--key-id".into(), "prod-e2e".into(),
        "--private-key".into(), priv_key.to_str().unwrap().to_owned(),
        "--delta-dir".into(), delta_dir.to_str().unwrap().to_owned(),
        "--sw-manifest".into(), stage_web_v2.to_str().unwrap().to_owned(),
        "--out-dir".into(), pub_dir.to_str().unwrap().to_owned(),
    ]);
    if has_sparkle_compatible_macos_archive(&manifest_artifact_dirs) {
        manifest_cmd.push("--sparkle".into());
    }
    #[cfg(unix)]
    manifest_cmd.push("--appinstaller".into());
    let manifest_refs: Vec<&str> = manifest_cmd.iter().map(String::as_str).collect();
    run_nv(&app_v2, &manifest_refs, &[]);
    assert!(pub_dir.join("latest.json").is_file());
    #[cfg(unix)]
    {
        let emitted_ai = fs::read_to_string(find_file_with_ext(&pub_dir, ".appinstaller")).unwrap();
        assert!(emitted_ai.contains("Publisher=\"CN=Acme Studio Inc, O=Acme, C=US\""));
        assert!(emitted_ai.contains("Name=\"com.acme.studio\""));
    }

    // Real non-zero `core_tables_schema_hash()` for OTA manifest + NVAM0001 asset manifest!
    let schema_hash = core_tables_schema_hash();
    assert_ne!(schema_hash, 0, "core_tables_schema_hash() must be non-zero");
    let wasm_bytes = b"\0asm\x01\x00\x00\x00\x00\x08\x04name\x01\x02v2".to_vec();
    let wasm_path = version_dir.join("acme-guest.wasm");
    fs::write(&wasm_path, &wasm_bytes).unwrap();
    let wasm_sha = sha256_hex(&wasm_bytes);

    let ota_assets = wave_d2::prepare_nested_ota_assets(root, &version_dir, &server.base_url);
    let (ota_assets_dir, assets_manifest_path) =
        (&ota_assets.assets_dir, &ota_assets.assets_manifest_path);
    let (greeting_bytes, icon_logo_bytes, media_logo_bytes) = (
        &ota_assets.greeting_bytes,
        &ota_assets.icon_logo_bytes,
        &ota_assets.media_logo_bytes,
    );
    let (greeting_sha, icon_logo_sha, media_logo_sha) = (
        &ota_assets.greeting_sha,
        &ota_assets.icon_logo_sha,
        &ota_assets.media_logo_sha,
    );

    let guest_meta_path = root.join("wasm-guest-meta.json");
    let guest_meta = WasmGuestMeta {
        schema_version: 1,
        guest_abi_version: NV_GUEST_ABI_VERSION,
        table_schema_hash: format!("0x{schema_hash:016x}"),
        wasm: "acme-guest.wasm".to_owned(),
        sha256: wasm_sha.clone(),
        size_bytes: wasm_bytes.len() as u64,
        wasm_br: None,
        brotli_size_bytes: None,
        required_modules: vec!["updater".to_owned()],
    };
    fs::write(&guest_meta_path, serde_json::to_vec_pretty(&guest_meta).unwrap()).unwrap();

    let ota_manifest_path = pub_dir.join("ota-manifest.json");
    run_nv(
        &app_v2,
        &[
            "release", "ota", "--wasm-meta", guest_meta_path.to_str().unwrap(),
            "--wasm", wasm_path.to_str().unwrap(),
            "--assets-manifest", assets_manifest_path.to_str().unwrap(),
            "--assets-dir", ota_assets_dir.to_str().unwrap(),
            "--version", "2.0.0", "--sequence", "2", "--channel", "stable",
            "--base-url", &server.base_url, "--min-native-version", "1.0.0",
            "--max-native-version", "2.9.9", "--key-id", "prod-e2e",
            "--private-key", priv_key.to_str().unwrap(), "--out", ota_manifest_path.to_str().unwrap(),
        ],
        &[],
    );
    assert!(ota_manifest_path.is_file());

    // 5. Boot REAL `build_production_engine_from_config` directly from the embedded `nv_updater_config.json`!
    runtime_cfg.data_dir = Some(root.join("engine-native-data"));
    runtime_cfg.target_path = Some(v1_delta_src.clone());
    let native_engine = build_production_engine_from_config(runtime_cfg.clone())
        .expect("build_production_engine_from_config from embedded nv_updater_config.json");
    let check_opts = UpdateCheckOptions {
        force: true,
        include_native: true,
        include_ota: true,
        ..UpdateCheckOptions::default()
    };
    let native_info = native_engine
        .check_sync(&check_opts)
        .expect("public production engine check")
        .expect("v2.0.0 native update available");
    assert_eq!(native_info.kind, UpdateKind::NativeDelta);
    assert_eq!(native_info.version, "2.0.0");
    let expected_delta_url = layout.artifact_url(delta_file.file_name().unwrap().to_str().unwrap());
    assert_eq!(native_info.delta_url.as_deref(), Some(expected_delta_url.as_str()));

    let staged_native_path = PathBuf::from(
        native_engine
            .download_sync(&native_info.update_id)
            .expect("production engine download + NVDELTA1 reconstruction + materialization over loopback HTTP"),
    );
    let expected_v2_bytes = fs::read(&v2_delta_dst).expect("read expected v2.0.0 archive");
    let reconstructed_archive = nativeview_cli::release::apply_nvdelta(
        &fs::read(&v1_delta_src).expect("read v1.0.0 archive"),
        &fs::read(&delta_file).expect("read .nvdelta"),
    )
    .expect("single-sourced NVDELTA1 reconstruction");
    assert_eq!(reconstructed_archive, expected_v2_bytes, "reconstructed v2.0.0 archive must match bit-for-bit");
    #[cfg(target_os = "macos")]
    {
        assert!(
            staged_native_path.is_dir()
                && staged_native_path.extension().and_then(|e| e.to_str()) == Some("app"),
            "macOS production stager must materialize extracted .app bundle, got {}",
            staged_native_path.display()
        );
        assert!(staged_native_path.join("Contents/MacOS/acme-studio").is_file());
        assert!(staged_native_path.join("Contents/Frameworks/libnativeview_updater.dylib").is_file());
        let materialized_cfg = fs::read_to_string(
            staged_native_path.join("Contents/Resources").join(UPDATER_CONFIG_FILENAME),
        )
        .expect("materialized v2.0.0 embedded config");
        assert!(materialized_cfg.contains("\"2.0.0\""), "expected v2.0.0 in {materialized_cfg}");
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert!(
            staged_native_path.is_dir(),
            "Linux production stager must materialize install root directory, got {}",
            staged_native_path.display()
        );
        let materialized_bytes =
            fs::read(staged_native_path.join("acme-studio")).expect("read materialized ELF");
        assert!(materialized_bytes.starts_with(b"\x7fELF"), "materialized Linux binary must be ELF");
        assert_eq!(materialized_bytes, bin_v2, "materialized v2.0.0 binary must match bit-for-bit");
        assert!(
            staged_native_path.join("usr/lib/libnativeview_updater.so").is_file(),
            "Linux install root must preserve usr/lib/libnativeview_updater.so"
        );
        assert!(
            staged_native_path.join(UPDATER_CONFIG_FILENAME).is_file(),
            "Linux install root must preserve nv_updater_config.json"
        );
        assert!(
            staged_native_path.join(".nv-install-root").is_file(),
            "Linux install root must preserve .nv-install-root marker"
        );
    }

    // 6. Real compiled child-process DesktopSwapper swap (1.0.0 -> 2.0.0) & crash rollback (2.0.0 -> 2.0.1-bad).
    exercise_real_process_swap_and_rollback(root);

    // 7. Real OTA `NVAM0001` download via `build_production_engine_from_config` + `BootToken` confirmation.
    let mut ota_cfg = runtime_cfg;
    ota_cfg.data_dir = Some(root.join("engine-ota-data"));
    ota_cfg.endpoints = Vec::new();
    ota_cfg.ota_endpoints = vec![layout.feed_url("ota-manifest.json")];
    let ota_engine = build_production_engine_from_config(ota_cfg)
        .expect("production OTA engine with real core_tables_schema_hash()");
    let ota_info = ota_engine
        .check_sync(&check_opts)
        .expect("OTA check with non-zero schema hash")
        .expect("v2.0.0 OTA available");
    assert_eq!(ota_info.kind, UpdateKind::Ota);
    let staged_ota_dir = PathBuf::from(
        ota_engine.download_sync(&ota_info.update_id).expect("OTA download + NVAM0001 verification"),
    );
    assert_eq!(fs::read(staged_ota_dir.join("app.wasm")).unwrap(), wasm_bytes);
    assert_eq!(fs::read(staged_ota_dir.join("assets/greeting.txt")).unwrap(), *greeting_bytes);
    assert_eq!(fs::read(staged_ota_dir.join("assets/icons/logo.png")).unwrap(), *icon_logo_bytes);
    assert_eq!(fs::read(staged_ota_dir.join("assets/media/logo.png")).unwrap(), *media_logo_bytes);

    wave_d2::exercise_ota_slot_promotion_and_crash_rollback(
        root,
        &ota_info.update_id,
        &wasm_bytes,
        &wasm_sha,
        assets_manifest_path,
        &[
            ("greeting.txt", greeting_bytes.as_slice()),
            ("icons/logo.png", icon_logo_bytes.as_slice()),
            ("media/logo.png", media_logo_bytes.as_slice()),
        ],
    );

    // 8. 1:1 `ReleasePublicationLayout` URL <-> S3 object key parity + `nv deploy init` + zero leaked secrets.
    let s3_layout = layout.clone().with_prefix(Some("releases/acme")).expect("s3 layout");
    let expected_s3_delta_key = s3_layout
        .url_to_object_key(&expected_delta_url)
        .expect("delta URL maps to S3 key");
    let expected_s3_feed_key = s3_layout
        .url_to_object_key(&layout.feed_url("latest.json"))
        .expect("latest.json URL maps to S3 key");
    assert_eq!(
        expected_s3_delta_key,
        format!("releases/acme/2.0.0/{}", delta_file.file_name().unwrap().to_str().unwrap())
    );
    assert_eq!(expected_s3_feed_key, "releases/acme/latest.json");
    verify_release_plan_s3_parity_for_stable_and_beta(
        root, &app_v2, &pub_dir, &server.base_url, &priv_key,
    );
    wave_d2::verify_wave_d2_release_plan_and_channel_invariants(
        root,
        &app_v2,
        &pub_dir,
        &priv_key,
        &[
            ("greeting.txt", greeting_sha),
            ("icons/logo.png", icon_logo_sha),
            ("media/logo.png", media_logo_sha),
        ],
    );

    let wf_path = app_v2.join(".github/workflows/release.yml");
    run_nv(
        &app_v2,
        &[
            "deploy", "init", "--out", wf_path.to_str().unwrap(),
            "--platforms", "macos,linux,web", "--channels", "github,s3",
        ],
        &[],
    );
    let wf_yaml = fs::read_to_string(&wf_path).expect("read release.yml");
    assert!(wf_yaml.contains("nv package --target macos --release"));
    assert!(wf_yaml.contains("nv release sign --dir dist"));
    assert!(wf_yaml.contains("nv deploy github --artifacts dist"));
    assert!(wf_yaml.contains("nv deploy s3 --artifacts dist"));

    let (gh_secret, s3_ak, s3_sk) = (
        "ghp_SUPER_SECRET_E2E_TOKEN_987654321",
        "AKIA_E2E_SECRET_ACCESS_KEY_ID_12345",
        "SUPER_SECRET_S3_KEY_VALUE_ABCDEF98765",
    );
    let s3_stage_dir = root.join("s3-deploy-stage");
    fs::create_dir_all(&s3_stage_dir).unwrap();
    fs::copy(&delta_file, s3_stage_dir.join(delta_file.file_name().unwrap())).unwrap();
    fs::copy(pub_dir.join("latest.json"), s3_stage_dir.join("latest.json")).unwrap();
    let deploy_out = run_nv(
        &app_v2,
        &["deploy", "all", "--artifacts", s3_stage_dir.to_str().unwrap(), "--version", "2.0.0", "--dry-run"],
        &[
            ("GITHUB_TOKEN", gh_secret),
            ("NV_S3_BUCKET", "acme-releases-bucket"),
            ("NV_S3_ENDPOINT", "https://r2.acme.invalid"),
            ("NV_S3_ACCESS_KEY_ID", s3_ak),
            ("NV_S3_SECRET_ACCESS_KEY", s3_sk),
        ],
    );
    assert!(deploy_out.contains("[deploy:github (dry-run)]"));
    assert!(deploy_out.contains("[deploy:s3 (dry-run)]"));
    assert!(deploy_out.contains(&expected_s3_delta_key), "S3 plan missing delta key:\n{deploy_out}");
    assert!(deploy_out.contains(&expected_s3_feed_key), "S3 plan missing feed key:\n{deploy_out}");
    assert!(!deploy_out.contains(gh_secret) && !deploy_out.contains(s3_ak) && !deploy_out.contains(s3_sk));
    assert!(!wf_yaml.contains(gh_secret));
}
