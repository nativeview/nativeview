//! Wave E2 end-to-end integration tests for `packaging_updater_e2e.rs`:
//! 1. Mixed desktop + mobile (`.aab`/`.ipa`) + Web release verifying closed `release-plan.json`
//!    preserves `.aab` for Google Play, `.ipa` for Apple ASC, aligned `pwa/` precache URLs,
//!    `no-cache` for mutable web entrypoints, and clean GitHub deploy without `sw-manifest.json` collision.
//! 2. `stable` vs `beta` GitHub tag isolation for `2.0.0-beta.1` (`v2.0.0-beta.1` vs `vbeta-2.0.0-beta.1`),
//!    pre-write conflict rejection leaving existing feeds untouched on disk, and non-empty OTA `app_id`.
//! 3. Empty-base `assets.nvmanifest` OTA publication matching runtime `<parent>/assets/<sha256>/<rel>`
//!    plus refusal when `--assets-dir` is omitted without `--external-assets`.
//! 4. Full typed `.nv-install-root` descriptors + `nv package --sequence <N>` propagation +
//!    same-name MS Store `.msixbundle` partial-arch refusal.

use std::fs;
use std::io::Read as _;
use std::path::Path;
use std::process::Command;

use nativeview_assets::{AssetManifest, AssetManifestEntry, ASSET_FLAG_BUNDLED};
use nativeview_cli::release::{
    sha256_bytes_hex, ReleaseArtifactRole, ReleasePackageArtifact, ReleasePackageManifest,
    ReleasePublicationPlan, SwManifest, WasmGuestMeta, RELEASE_PLAN_FILENAME,
};
use nativeview_hash::{sha256_bytes, sha256_hex};
use nativeview_updater::config::{UpdaterRuntimeConfig, UPDATER_CONFIG_FILENAME};

use super::helpers::{find_file_with_ext, read_tar_zst_file, run_nv, write_app_scaffold, write_build_inventory};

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

fn write_minimal_zip(path: &Path, entries: &[(&str, &[u8])]) {
    // Pure-Rust stored ZIP writer (zero external tools) for test .aab/.ipa/.msixbundle fixtures.
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data) in entries {
        let local_offset = out.len() as u32;
        let name_b = name.as_bytes();
        let crc = crc32_ieee(data);
        let len = data.len() as u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_b);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_b);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent dir for minimal zip");
    }
    fs::write(path, out).expect("write minimal zip");
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn read_zip_stored_entry(zip_path: &Path, wanted: &str) -> Option<Vec<u8>> {
    let file = fs::File::open(zip_path).ok()?;
    let mut buf = Vec::new();
    let mut r = std::io::BufReader::new(file);
    r.read_to_end(&mut buf).ok()?;
    let mut pos = 0usize;
    while pos + 30 <= buf.len() && &buf[pos..pos + 4] == b"PK\x03\x04" {
        let comp_method = u16::from_le_bytes([buf[pos + 8], buf[pos + 9]]);
        let comp_size = u32::from_le_bytes([buf[pos + 18], buf[pos + 19], buf[pos + 20], buf[pos + 21]]) as usize;
        let name_len = u16::from_le_bytes([buf[pos + 26], buf[pos + 27]]) as usize;
        let extra_len = u16::from_le_bytes([buf[pos + 28], buf[pos + 29]]) as usize;
        let name_start = pos + 30;
        let data_start = name_start + name_len + extra_len;
        let data_end = data_start + comp_size;
        if data_end > buf.len() {
            break;
        }
        let name = std::str::from_utf8(&buf[name_start..name_start + name_len]).ok()?;
        if name == wanted {
            if comp_method == 0 {
                return Some(buf[data_start..data_end].to_vec());
            } else if comp_method == 8 {
                let mut dec = flate2::read::DeflateDecoder::new(&buf[data_start..data_end]);
                let mut out = Vec::new();
                dec.read_to_end(&mut out).ok()?;
                return Some(out);
            }
        }
        pos = data_end;
    }
    None
}

#[test]
fn wave_e2_mixed_desktop_mobile_web_closed_release_plan_and_pwa_alignment() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let app = root.join("app");
    write_app_scaffold(&app, "2.0.0", &["https://cdn.acme.invalid/releases/latest.json".into()], None);

    let (priv_key, _) = (root.join("keys/rel.pem"), root.join("keys/rel.pub"));
    run_nv(
        &app,
        &["release", "keygen", "--out-private", path_str(&priv_key), "--key-id", "e2"],
        &[],
    );

    let dist_lin = root.join("dist/linux");
    let dist_and = root.join("dist/android");
    let dist_ios = root.join("dist/ios");
    let web_pwa = root.join("dist/web/pwa");
    let pub_dir = root.join("dist/publish");
    for d in [&dist_lin, &dist_and, &dist_ios, &web_pwa, &pub_dir] {
        fs::create_dir_all(d).unwrap();
    }

    let tar_bytes = b"synthetic-linux-tar-zst-bytes";
    let deb_bytes = b"!<arch>\nsynthetic-deb";
    let aab_path = dist_and.join("acme-studio-2.0.0.aab");
    let ipa_path = dist_ios.join("acme-studio-2.0.0.ipa");
    write_minimal_zip(
        &aab_path,
        &[("base/manifest/AndroidManifest.xml", b"<manifest package=\"com.acme.studio\"/>")],
    );
    write_minimal_zip(&ipa_path, &[("Payload/Acme.app/Info.plist", b"<plist/>")]);
    fs::write(dist_lin.join("acme-studio-2.0.0-linux-x86_64.tar.zst"), tar_bytes).unwrap();
    fs::write(dist_lin.join("acme-studio-2.0.0-linux-amd64.deb"), deb_bytes).unwrap();
    let aab_bytes = fs::read(&aab_path).unwrap();
    let ipa_bytes = fs::read(&ipa_path).unwrap();

    let mk_art = |fmt: &str, tgt: &str, arch: &str, p: &Path, b: &[u8]| ReleasePackageArtifact {
        format: fmt.into(),
        target: tgt.into(),
        arch: arch.into(),
        path: Some(p.to_path_buf()),
        filename: p.file_name().unwrap().to_str().unwrap().into(),
        sha256: sha256_bytes_hex(b),
        size_bytes: b.len() as u64,
        signed: false,
        signature_path: None,
        content_type: None,
        msix_identity: None,
    };
    let write_pm = |dir: &Path, arts: Vec<ReleasePackageArtifact>| {
        fs::write(
            dir.join("package-artifacts.json"),
            serde_json::to_vec_pretty(&ReleasePackageManifest {
                schema_version: 1,
                app_name: "Acme Studio".into(),
                app_id: "com.acme.studio".into(),
                version: "2.0.0".into(),
                channel: "stable".into(),
                artifacts: arts,
            })
            .unwrap(),
        )
        .unwrap();
    };
    write_pm(
        &dist_lin,
        vec![
            mk_art("tar-zst", "linux", "x86_64", &dist_lin.join("acme-studio-2.0.0-linux-x86_64.tar.zst"), tar_bytes),
            mk_art("deb", "linux", "x86_64", &dist_lin.join("acme-studio-2.0.0-linux-amd64.deb"), deb_bytes),
        ],
    );
    write_pm(&dist_and, vec![mk_art("aab", "android", "universal", &aab_path, &aab_bytes)]);
    write_pm(&dist_ios, vec![mk_art("ipa", "ios", "arm64", &ipa_path, &ipa_bytes)]);

    // Stage all flat artifacts into `dist/publish` and sign them (exact `nv deploy init` flow).
    for src in [
        dist_lin.join("acme-studio-2.0.0-linux-x86_64.tar.zst"),
        dist_lin.join("acme-studio-2.0.0-linux-amd64.deb"),
        aab_path.clone(),
        ipa_path.clone(),
    ] {
        fs::copy(&src, pub_dir.join(src.file_name().unwrap())).unwrap();
    }
    run_nv(&app, &["release", "sign", "--dir", path_str(&pub_dir), "--private-key", path_str(&priv_key)], &[]);

    fs::write(web_pwa.join("index.html"), b"<!doctype html><h1>Acme</h1>").unwrap();
    fs::write(web_pwa.join("app.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
    fs::write(web_pwa.join("app.0123456789abcdef.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
    fs::write(web_pwa.join("sw.js"), b"// sw").unwrap();

    run_nv(
        &app,
        &[
            "release", "manifest",
            "--artifacts", path_str(&dist_lin),
            "--artifacts", path_str(&dist_and),
            "--artifacts", path_str(&dist_ios),
            "--sw-manifest", path_str(&web_pwa),
            "--version", "2.0.0", "--sequence", "7", "--channel", "stable",
            "--base-url", "https://cdn.acme.invalid/releases",
            "--key-id", "e2", "--private-key", path_str(&priv_key),
            "--out-dir", path_str(&pub_dir),
        ],
        &[],
    );

    // 1. Closed `release-plan.json` carries `.aab`, `.ipa`, `.deb`, `.sig`, `SHA256SUMS.txt`, and `pwa/*`.
    let plan = ReleasePublicationPlan::read_file(&pub_dir.join(RELEASE_PLAN_FILENAME)).unwrap();
    assert_eq!(plan.files.iter().find(|f| f.relative_path == "acme-studio-2.0.0.aab").unwrap().role, ReleaseArtifactRole::StorePackage);
    assert_eq!(plan.files.iter().find(|f| f.relative_path == "acme-studio-2.0.0.ipa").unwrap().role, ReleaseArtifactRole::StorePackage);
    assert!(plan.files.iter().any(|f| f.relative_path == "SHA256SUMS.txt"));
    assert!(plan.files.iter().any(|f| f.relative_path == "acme-studio-2.0.0.aab.sig"));

    // 2. `sw-manifest.json` precache URLs align 1:1 with `pwa/` S3 destinations!
    let sw_doc: SwManifest = serde_json::from_str(&fs::read_to_string(pub_dir.join("pwa/sw-manifest.json")).unwrap()).unwrap();
    for entry in &sw_doc.precache {
        assert!(entry.url.contains("/pwa/"), "precache URL missing /pwa/ prefix: {}", entry.url);
        assert!(plan.files.iter().any(|p| p.public_url == entry.url), "unaligned precache URL {}", entry.url);
    }

    // 3. Google Play, Apple ASC, GitHub, and S3 dry-runs ALL succeed against closed `dist/publish`!
    let gp_sa = r#"{"client_email":"ci@acme.iam.gserviceaccount.com","private_key":"-----BEGIN PRIVATE KEY-----\nTEST\n-----END PRIVATE KEY-----\n"}"#;
    let gp_out = run_nv(
        &app,
        &["deploy", "google-play", "--artifacts", path_str(&pub_dir), "--version", "2.0.0", "--dry-run"],
        &[("NV_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON", gp_sa)],
    );
    assert!(gp_out.contains("acme-studio-2.0.0.aab"), "{gp_out}");

    let asc_key = root.join("AuthKey_TESTKEY123.p8");
    fs::write(&asc_key, "-----BEGIN PRIVATE KEY-----\nTEST\n-----END PRIVATE KEY-----\n").unwrap();
    let apple_out = run_nv(
        &app,
        &[
            "deploy", "apple", "--artifacts", path_str(&pub_dir), "--platform", "ios",
            "--version", "2.0.0", "--dry-run",
        ],
        &[
            ("NV_ASC_KEY_PATH", path_str(&asc_key)),
            ("NV_ASC_KEY_ID", "TESTKEY123"),
            ("NV_ASC_ISSUER_ID", "11111111-2222-3333-4444-555555555555"),
        ],
    );
    assert!(apple_out.contains("acme-studio-2.0.0.ipa"), "{apple_out}");

    let gh_out = run_nv(
        &app,
        &["deploy", "github", "--artifacts", path_str(&pub_dir), "--version", "2.0.0", "--dry-run"],
        &[("GITHUB_TOKEN", "ghp_MIXED_E2_TEST")],
    );
    assert!(gh_out.contains("acme-studio-2.0.0-linux-amd64.deb"), "{gh_out}");
    assert!(gh_out.contains("SHA256SUMS.txt"), "{gh_out}");

    let s3_out = run_nv(
        &app,
        &["deploy", "s3", "--artifacts", path_str(&pub_dir), "--version", "2.0.0", "--dry-run"],
        &[
            ("NV_S3_BUCKET", "acme-cdn"),
            ("NV_S3_ENDPOINT", "https://r2.acme.invalid"),
            ("NV_S3_ACCESS_KEY_ID", "AK_E2"),
            ("NV_S3_SECRET_ACCESS_KEY", "SK_E2"),
        ],
    );
    assert!(s3_out.contains("pwa/index.html (Cache-Control: no-cache)"), "{s3_out}");
    assert!(s3_out.contains("pwa/app.wasm (Cache-Control: no-cache)"), "{s3_out}");
    assert!(s3_out.contains("pwa/sw-manifest.json (Cache-Control: no-cache)"), "{s3_out}");
    assert!(s3_out.contains("pwa/app.0123456789abcdef.wasm (Cache-Control: public, max-age=31536000, immutable)"), "{s3_out}");
}

#[test]
fn wave_e2_prerelease_tag_isolation_prewrite_conflict_empty_base_ota_and_install_root_sequence() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let app = root.join("app");
    write_app_scaffold(&app, "2.0.0-beta.1", &["https://cdn.acme.invalid/releases/latest.json".into()], None);
    let priv_key = root.join("rel.pem");
    run_nv(&app, &["release", "keygen", "--out-private", path_str(&priv_key), "--key-id", "e2"], &[]);

    // 1. `stable` vs `beta` GitHub tag isolation for `2.0.0-beta.1` (`v2.0.0-beta.1` vs `vbeta-2.0.0-beta.1`)!
    let stable_pub = root.join("pub-stable-pre");
    let beta_pub = root.join("pub-beta-pre");
    let art_dir = root.join("pre-arts");
    fs::create_dir_all(&art_dir).unwrap();
    let tar_name = "acme-studio-2.0.0-beta.1-linux-x86_64.tar.zst";
    fs::write(art_dir.join(tar_name), b"pre-tar").unwrap();

    for (ch, out) in [("stable", &stable_pub), ("beta", &beta_pub)] {
        run_nv(
            &app,
            &[
                "release", "manifest", "--artifacts", path_str(&art_dir),
                "--version", "2.0.0-beta.1", "--sequence", "10", "--channel", ch,
                "--base-url", "https://cdn.acme.invalid/releases",
                "--private-key", path_str(&priv_key), "--out-dir", path_str(out),
            ],
            &[],
        );
        fs::copy(art_dir.join(tar_name), out.join(tar_name)).unwrap();
    }
    let gh_stable = run_nv(
        &app,
        &["deploy", "github", "--artifacts", path_str(&stable_pub), "--dry-run"],
        &[("GITHUB_TOKEN", "ghp_PRE_TEST")],
    );
    let gh_beta = run_nv(
        &app,
        &["deploy", "github", "--artifacts", path_str(&beta_pub), "--dry-run"],
        &[("GITHUB_TOKEN", "ghp_PRE_TEST")],
    );
    assert!(gh_stable.contains("tag 'v2.0.0-beta.1'"), "{gh_stable}");
    assert!(gh_beta.contains("tag 'vbeta-2.0.0-beta.1'"), "{gh_beta}");

    // 2. Pre-write conflict leaves existing `latest.json` and `release-plan.json` untouched on disk!
    let orig_latest = fs::read(stable_pub.join("latest.json")).unwrap();
    let orig_plan = fs::read(stable_pub.join(RELEASE_PLAN_FILENAME)).unwrap();
    let conflict_err = run_nv_expect_fail(
        &app,
        &[
            "release", "manifest", "--artifacts", path_str(&art_dir),
            "--version", "2.0.0-beta.1", "--sequence", "11", "--channel", "beta",
            "--base-url", "https://cdn.acme.invalid/releases",
            "--private-key", path_str(&priv_key), "--out-dir", path_str(&stable_pub),
        ],
        &[],
    );
    assert!(conflict_err.contains("conflicting existing release-plan.json"), "{conflict_err}");
    assert_eq!(fs::read(stable_pub.join("latest.json")).unwrap(), orig_latest);
    assert_eq!(fs::read(stable_pub.join(RELEASE_PLAN_FILENAME)).unwrap(), orig_plan);

    // 3. Empty-base `assets.nvmanifest` OTA publication + non-empty `app_id` & `--assets-dir` enforcement!
    let bare_cwd = root.join("bare-no-manifest");
    fs::create_dir_all(&bare_cwd).unwrap();
    let wasm_bytes = b"\0asm\x01\x00\x00\x00\x00\x05\x03ota".to_vec();
    let wasm_path = root.join("guest.wasm");
    fs::write(&wasm_path, &wasm_bytes).unwrap();
    let meta_path = root.join("wasm-guest-meta.json");
    fs::write(
        &meta_path,
        serde_json::to_vec_pretty(&WasmGuestMeta {
            schema_version: 1,
            guest_abi_version: 1,
            table_schema_hash: "0x1234567890abcdef".into(),
            wasm: "guest.wasm".into(),
            sha256: sha256_hex(&wasm_bytes),
            size_bytes: wasm_bytes.len() as u64,
            wasm_br: None,
            brotli_size_bytes: None,
            required_modules: Vec::new(),
        })
        .unwrap(),
    )
    .unwrap();
    let ota_assets_dir = root.join("ota-empty-base-assets");
    fs::create_dir_all(ota_assets_dir.join("ui")).unwrap();
    let splash = b"PNG-SPLASH-DATA";
    let splash_sha = sha256_hex(splash);
    fs::write(ota_assets_dir.join("ui/splash.png"), splash).unwrap();
    let nv_man = AssetManifest::new(
        "",
        vec![AssetManifestEntry::new("ui/splash.png", sha256_bytes(splash), splash.len() as u64, ASSET_FLAG_BUNDLED).unwrap()],
    )
    .unwrap();
    let nv_man_path = root.join("assets.nvmanifest");
    fs::write(&nv_man_path, nv_man.encode().unwrap()).unwrap();

    // Missing app_id from bare directory MUST fail!
    let ota_out = root.join("ota-pub/ota-manifest.json");
    let no_app_err = run_nv_expect_fail(
        &bare_cwd,
        &[
            "release", "ota", "--wasm-meta", path_str(&meta_path), "--wasm", path_str(&wasm_path),
            "--assets-manifest", path_str(&nv_man_path), "--assets-dir", path_str(&ota_assets_dir),
            "--version", "2.0.0", "--sequence", "5", "--base-url", "https://cdn.acme.invalid/releases",
            "--min-native-version", "1.0.0", "--out", path_str(&ota_out),
        ],
        &[],
    );
    assert!(no_app_err.contains("non-empty app ID"), "{no_app_err}");

    // Missing `--assets-dir` without `--external-assets` MUST fail!
    let no_dir_err = run_nv_expect_fail(
        &app,
        &[
            "release", "ota", "--wasm-meta", path_str(&meta_path), "--wasm", path_str(&wasm_path),
            "--assets-manifest", path_str(&nv_man_path),
            "--version", "2.0.0", "--sequence", "5", "--base-url", "https://cdn.acme.invalid/releases",
            "--min-native-version", "1.0.0", "--out", path_str(&ota_out),
        ],
        &[],
    );
    assert!(no_dir_err.contains("--assets-dir") && no_dir_err.contains("--external-assets"), "{no_dir_err}");

    // Succeeds with real `app_id` and stages empty-base blob to `<parent>/assets/<sha256>/<rel>`!
    run_nv(
        &app,
        &[
            "release", "ota", "--wasm-meta", path_str(&meta_path), "--wasm", path_str(&wasm_path),
            "--assets-manifest", path_str(&nv_man_path), "--assets-dir", path_str(&ota_assets_dir),
            "--version", "2.0.0", "--sequence", "5", "--base-url", "https://cdn.acme.invalid/releases",
            "--min-native-version", "1.0.0", "--out", path_str(&ota_out),
        ],
        &[],
    );
    let ota_plan = ReleasePublicationPlan::read_file(&root.join("ota-pub").join(RELEASE_PLAN_FILENAME)).unwrap();
    assert_eq!(ota_plan.app_id, "com.acme.studio");
    let splash_entry = ota_plan
        .files
        .iter()
        .find(|f| f.relative_path == format!("assets/{splash_sha}/ui/splash.png"))
        .expect("empty-base splash entry");
    assert_eq!(
        splash_entry.public_url,
        format!("https://cdn.acme.invalid/releases/2.0.0/assets/{splash_sha}/ui/splash.png")
    );
    assert!(root.join("ota-pub").join(splash_entry.resolved_local_path()).is_file());

    // 4. Typed `.nv-install-root` descriptors + `nv package --sequence <N>` propagation on Linux & Windows!
    let lin_stage = root.join("stage-lin-seq");
    fs::create_dir_all(&lin_stage).unwrap();
    fs::write(lin_stage.join("acme-studio"), b"\x7fELF-bin").unwrap();
    write_build_inventory(&lin_stage, "linux", "x86_64-unknown-linux-gnu", "x86_64", "2.0.0-beta.1", "acme-studio", None, &[], &["updater"]);
    let lin_dist = root.join("dist-lin-seq");
    run_nv(
        &app,
        &[
            "package", path_str(&app), "-t", "linux", "--format", "tar.zst",
            "--sequence", "77", "--from-build", path_str(&lin_stage), "--out", path_str(&lin_dist),
        ],
        &[],
    );
    let lin_tar = find_file_with_ext(&lin_dist, ".tar.zst");
    let lin_cfg = UpdaterRuntimeConfig::from_json_bytes(
        &read_tar_zst_file(&lin_tar, UPDATER_CONFIG_FILENAME).expect("embedded config"),
    )
    .unwrap();
    assert_eq!(lin_cfg.native_sequence, 77);
    let lin_marker: serde_json::Value = serde_json::from_slice(
        &read_tar_zst_file(&lin_tar, ".nv-install-root").expect("linux .nv-install-root"),
    )
    .unwrap();
    assert_eq!(lin_marker["schema_version"], 1);
    assert_eq!(lin_marker["app_id"], "com.acme.studio");
    assert_eq!(lin_marker["version"], "2.0.0-beta.1");
    assert_eq!(lin_marker["executable"], "acme-studio");
    assert_eq!(lin_marker["lib_dir"], "usr/lib");
    assert_eq!(lin_marker["target_kind"], "linux_install_dir");

    let win_stage = root.join("stage-win-seq");
    fs::create_dir_all(&win_stage).unwrap();
    fs::write(win_stage.join("acme-studio.exe"), b"MZ-bin").unwrap();
    write_build_inventory(&win_stage, "windows", "x86_64-pc-windows-msvc", "x86_64", "2.0.0-beta.1", "acme-studio.exe", None, &[], &["updater"]);
    let win_dist = root.join("dist-win-seq");
    run_nv(
        &app,
        &[
            "package", path_str(&app), "-t", "windows", "--format", "zip",
            "--sequence", "88", "--from-build", path_str(&win_stage), "--out", path_str(&win_dist),
        ],
        &[],
    );
    let win_zip = find_file_with_ext(&win_dist, ".zip");
    let win_cfg = UpdaterRuntimeConfig::from_json_bytes(
        &read_zip_stored_entry(&win_zip, UPDATER_CONFIG_FILENAME).expect("win embedded config"),
    )
    .unwrap();
    assert_eq!(win_cfg.native_sequence, 88);
    let win_marker: serde_json::Value = serde_json::from_slice(
        &read_zip_stored_entry(&win_zip, ".nv-install-root").expect("win .nv-install-root"),
    )
    .unwrap();
    assert_eq!(win_marker["schema_version"], 1);
    assert_eq!(win_marker["app_id"], "com.acme.studio");
    assert_eq!(win_marker["executable"], "acme-studio.exe");
    assert!(win_marker.get("lib_dir").is_none());
    assert_eq!(win_marker["target_kind"], "windows_staged_dir");

    // 5. MS Store CLI refuses an `.msixbundle` containing an unrecognized application architecture!
    let bad_bundle = root.join("Acme.msixbundle");
    write_minimal_zip(
        &bad_bundle,
        &[(
            "AppxMetadata/AppxBundleManifest.xml",
            br#"<Bundle><Packages><Package Type="application" Architecture="x64"/><Package Type="application" Architecture="mips64"/></Packages></Bundle>"#,
        )],
    );
    let ms_err = run_nv_expect_fail(
        &app,
        &[
            "deploy", "microsoft-store", "--artifact", path_str(&bad_bundle),
            "--version", "2.0.0-beta.1", "--dry-run",
        ],
        &[
            ("NV_MS_STORE_TENANT_ID", "t1"),
            ("NV_MS_STORE_CLIENT_ID", "c1"),
            ("NV_MS_STORE_CLIENT_SECRET", "s1"),
            ("NV_MS_STORE_APP_ID", "9NBLGGH4R315"),
        ],
    );
    assert!(ms_err.contains("mips64") && ms_err.contains("fail-closed"), "{ms_err}");
}
