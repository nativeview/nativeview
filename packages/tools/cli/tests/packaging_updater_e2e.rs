//! Live cross-crate end-to-end verification exercising the compiled `nv` CLI binary
//! (`nv package`, `nv release`, `nv deploy`) together with `nativeview-updater` over a real
//! loopback HTTP/1.1 server.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nativeview_abi::{NV_ABI_VERSION, NV_GUEST_ABI_VERSION};
use nativeview_assets::{AssetManifest, AssetManifestEntry, ASSET_FLAG_BUNDLED};
use nativeview_cli::manifest::NvManifest;
use nativeview_cli::release::{
    parse_nvdelta_header, WasmGuestMeta, NVDELTA_HEADER_LEN, NVDELTA_MAGIC,
};
use nativeview_hash::sha256_hex;
use nativeview_updater::native::delta::apply_delta;
use nativeview_updater::native::swap::{
    DesktopSwapper, NoopSwapVerifier, SwapPlan, SwapReconcileResult, SwapTargetKind,
};
use nativeview_updater::ota::manifest::parse_signed_ota_manifest;
use nativeview_updater::ota::slots::{OtaSlotManager, SlotId};
use nativeview_updater::providers::manifest::{NvManifestMode, NvManifestProvider};
use nativeview_updater::providers::sparkle::SparkleAppcastProvider;
use nativeview_updater::spi::{CheckContext, FeedFetcher, HostAbiInfo, UpdateProvider};
use nativeview_updater::{
    InstallOrigin, TrustedPublicKey, UpdateCheckOptions, UpdateKind, UpdaterError,
    MAX_BOOT_ATTEMPTS,
};

fn run_nv(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_nv"));
    cmd.current_dir(cwd).args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("spawn nv binary");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "nv {args:?} failed ({})\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status
    );
    stdout
}

fn write_app_scaffold(app_dir: &Path, version: &str) {
    fs::create_dir_all(app_dir).expect("mkdir app");
    fs::write(
        app_dir.join("Cargo.toml"),
        format!("[package]\nname = \"acme-studio\"\nversion = \"{version}\"\nedition = \"2024\"\n"),
    )
    .expect("write Cargo.toml");
    let manifest_toml = r#"[app]
name = "Acme Studio"
id = "com.acme.studio"
executable = "acme-studio"

[package]
artifact_name = "acme-studio"

[package.windows]
appinstaller_uri = "https://releases.acme.invalid/acme-studio.appinstaller"
appinstaller_msix_uri = "https://releases.acme.invalid/acme-studio.msix"

[updater]
enabled = true
channel = "stable"

[deploy]
channels = ["github", "s3"]

[deploy.github]
repo = "acme/studio"
token_env = "GITHUB_TOKEN"

[deploy.s3]
bucket_env = "NV_S3_BUCKET"
endpoint_env = "NV_S3_ENDPOINT"
region = "auto"
prefix = "releases/acme"
access_key_id_env = "NV_S3_ACCESS_KEY_ID"
secret_access_key_env = "NV_S3_SECRET_ACCESS_KEY"
"#;
    fs::write(app_dir.join("nativeview.toml"), manifest_toml).expect("write nativeview.toml");
}

fn make_synthetic_payload(seed: u32, len: usize, edits: &[(usize, u8)]) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    for (i, slot) in buf.iter_mut().enumerate() {
        let x = (i as u32).wrapping_mul(2_654_435_761).wrapping_add(seed);
        *slot = ((x >> 24) ^ (x >> 11) ^ (i as u32)) as u8;
    }
    for &(idx, val) in edits {
        if idx < buf.len() {
            buf[idx] = val;
        }
    }
    buf
}

struct LoopbackServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackServer {
    fn start(root: PathBuf) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("set nonblocking");
        let addr = listener.local_addr().expect("local addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut req_buf = [0u8; 4096];
                        let n = stream.read(&mut req_buf).unwrap_or(0);
                        let rel = String::from_utf8_lossy(&req_buf[..n])
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/")
                            .trim_start_matches('/')
                            .split('?')
                            .next()
                            .unwrap_or("")
                            .to_owned();
                        let file_path = root.join(&rel);
                        if !rel.contains("..") && file_path.is_file() {
                            let body = fs::read(&file_path).unwrap_or_default();
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(hdr.as_bytes());
                            let _ = stream.write_all(&body);
                        } else {
                            let _ = stream.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found",
                            );
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self { base_url: format!("http://127.0.0.1:{}", addr.port()), stop, handle: Some(handle) }
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct LoopbackHttpFetcher;

impl FeedFetcher for LoopbackHttpFetcher {
    fn fetch_bytes(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, UpdaterError> {
        let rest = url
            .strip_prefix("http://")
            .ok_or_else(|| UpdaterError::Io(format!("expected http:// url, got {url}")))?;
        let (host_port, path) = rest.split_once('/').unwrap_or((rest, ""));
        let mut stream = TcpStream::connect(host_port)
            .map_err(|e| UpdaterError::Io(format!("connect {host_port}: {e}")))?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| UpdaterError::Io(e.to_string()))?;
        let req = format!("GET /{path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).map_err(|e| UpdaterError::Io(e.to_string()))?;
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).map_err(|e| UpdaterError::Io(e.to_string()))?;
        let split = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| UpdaterError::Io("malformed HTTP response".into()))?;
        let status_line = std::str::from_utf8(&raw[..split]).unwrap_or("").lines().next().unwrap_or("");
        if !status_line.contains("200") {
            return Err(UpdaterError::Io(format!("HTTP error for {url}: {status_line}")));
        }
        let body = raw[split + 4..].to_vec();
        if body.len() > max_bytes {
            return Err(UpdaterError::PayloadTooLarge {
                actual: body.len() as u64,
                max: max_bytes as u64,
            });
        }
        Ok(body)
    }
}

fn find_file_with_ext(dir: &Path, suffix: &str) -> PathBuf {
    let mut matches: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(suffix)))
        .collect();
    matches.sort();
    matches
        .into_iter()
        .next()
        .expect("expected matching packaged artifact in output directory")
}

#[test]
fn live_packaging_release_updater_and_deploy_end_to_end() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let (app_v1, app_v2) = (root.join("app-v1"), root.join("app-v2"));
    write_app_scaffold(&app_v1, "1.0.0");
    write_app_scaffold(&app_v2, "2.0.0");

    // 1. `nv release keygen --write-manifest`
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
    let parsed_app = NvManifest::load_for_dir(&app_v2).expect("valid nativeview.toml");
    assert_eq!(parsed_app.updater.pubkeys.get("prod-e2e").map(String::as_str), Some(pub_b64.as_str()));

    // 2. Stage synthetic v1.0.0 and v2.0.0 builds and invoke REAL `nv package --from-build`
    let (stage_lin_v1, stage_lin_v2) = (root.join("stage/linux-v1"), root.join("stage/linux-v2"));
    fs::create_dir_all(&stage_lin_v1).unwrap();
    fs::create_dir_all(&stage_lin_v2).unwrap();
    let bin_v1 = make_synthetic_payload(7, 256 * 1024, &[]);
    let bin_v2 = make_synthetic_payload(7, 256 * 1024, &[(1024, 0xAA), (8192, 0xBB), (65_536, 0xCC)]);
    fs::write(stage_lin_v1.join("acme-studio"), &bin_v1).unwrap();
    fs::write(stage_lin_v2.join("acme-studio"), &bin_v2).unwrap();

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
    assert!(dist_v2_lin.join("package-artifacts.json").is_file());

    // Windows .appinstaller + portable .zip
    let stage_win_v2 = root.join("stage/windows-v2");
    fs::create_dir_all(&stage_win_v2).unwrap();
    fs::write(stage_win_v2.join("acme-studio.exe"), &bin_v2[..64 * 1024]).unwrap();
    let dist_v2_win = root.join("dist-v2/windows");
    run_nv(
        &app_v2,
        &[
            "package", app_v2.to_str().unwrap(), "-t", "windows", "--format", "appinstaller,zip",
            "--from-build", stage_win_v2.to_str().unwrap(), "--out", dist_v2_win.to_str().unwrap(),
        ],
        &[],
    );
    let ai_file = find_file_with_ext(&dist_v2_win, ".appinstaller");
    assert!(fs::read_to_string(&ai_file).unwrap().contains("<AppInstaller"));

    // Web sw-manifest.json + sw.js + PWA .tar.zst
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
    assert!(stage_web_v2.join("sw-manifest.json").is_file());
    assert!(fs::read_to_string(stage_web_v2.join("sw.js")).unwrap().contains("NV_SKIP_WAITING"));

    // macOS real .app + .pkg (pkgbuild/productbuild) + .tar.zst
    let (v1_delta_src, v2_delta_dst, target_platform_key, manifest_artifact_dirs) = {
        #[cfg(target_os = "macos")]
        {
            let (stage_mac_v1, stage_mac_v2) = (root.join("stage/macos-v1"), root.join("stage/macos-v2"));
            fs::create_dir_all(&stage_mac_v1).unwrap();
            fs::create_dir_all(&stage_mac_v2).unwrap();
            fs::copy("/usr/bin/true", stage_mac_v1.join("acme-studio")).expect("copy mach-o v1");
            fs::copy("/usr/bin/true", stage_mac_v2.join("acme-studio")).expect("copy mach-o v2");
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
            let arch_key = if std::env::consts::ARCH == "aarch64" { "macos-arm64" } else { "macos-x86_64" };
            (
                find_file_with_ext(&dist_v1_mac, ".tar.zst"),
                find_file_with_ext(&dist_v2_mac, ".tar.zst"),
                arch_key,
                vec![dist_v2_mac, dist_v2_lin.clone(), dist_v2_win.clone()],
            )
        }
        #[cfg(not(target_os = "macos"))]
        {
            let arch_key = if std::env::consts::ARCH == "aarch64" { "linux-arm64" } else { "linux-x86_64" };
            (
                find_file_with_ext(&dist_v1_lin, ".tar.zst"),
                find_file_with_ext(&dist_v2_lin, ".tar.zst"),
                arch_key,
                vec![dist_v2_lin.clone(), dist_v2_win.clone()],
            )
        }
    };

    // 3. `nv release delta` (96-byte NVDELTA1) + `nv release sign` + `--verify`
    let serve_dir = root.join("serve");
    fs::create_dir_all(&serve_dir).unwrap();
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
    let delta_file = find_file_with_ext(&delta_dir, ".nvdelta");
    let delta_bytes = fs::read(&delta_file).expect("read nvdelta");
    assert_eq!(&delta_bytes[..8], NVDELTA_MAGIC);
    assert!(delta_bytes.len() > NVDELTA_HEADER_LEN);
    let parsed_delta_hdr = parse_nvdelta_header(&delta_bytes).expect("96-byte NVDELTA1 header");
    assert_eq!(parsed_delta_hdr.target_len, fs::metadata(&v2_delta_dst).unwrap().len());
    assert!(delta_dir.join("delta-index.json").is_file());

    fs::copy(&v2_delta_dst, serve_dir.join(v2_delta_dst.file_name().unwrap())).unwrap();
    fs::copy(&delta_file, serve_dir.join(delta_file.file_name().unwrap())).unwrap();
    fs::copy(&deb_v2, serve_dir.join(deb_v2.file_name().unwrap())).unwrap();

    run_nv(
        &app_v2,
        &["release", "sign", serve_dir.to_str().unwrap(), "--private-key", priv_key.to_str().unwrap(), "--force"],
        &[],
    );
    assert!(serve_dir.join("SHA256SUMS.txt").is_file());
    assert!(serve_dir.join("SHA256SUMS.txt.sig").is_file());
    run_nv(
        &app_v2,
        &["release", "sign", serve_dir.to_str().unwrap(), "--verify", pub_key.to_str().unwrap()],
        &[],
    );

    // 4. Loopback HTTP server + `nv release manifest` + `nv release ota`
    let server = LoopbackServer::start(serve_dir.clone());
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
        "--sparkle".into(), "--sw-manifest".into(), stage_web_v2.to_str().unwrap().to_owned(),
        "--out-dir".into(), serve_dir.to_str().unwrap().to_owned(),
    ]);
    let manifest_refs: Vec<&str> = manifest_cmd.iter().map(String::as_str).collect();
    run_nv(&app_v2, &manifest_refs, &[]);
    assert!(serve_dir.join("latest.json").is_file());
    assert!(serve_dir.join("sw-manifest.json").is_file());

    let wasm_bytes = b"\0asm\x01\x00\x00\x00\x00\x08\x04name\x01\x02v2".to_vec();
    let wasm_path = serve_dir.join("acme-guest.wasm");
    fs::write(&wasm_path, &wasm_bytes).unwrap();
    let wasm_sha = sha256_hex(&wasm_bytes);
    let ota_assets_dir = root.join("ota-assets");
    fs::create_dir_all(&ota_assets_dir).unwrap();
    let greeting_bytes = b"hello-ota-v2".to_vec();
    fs::write(ota_assets_dir.join("greeting.txt"), &greeting_bytes).unwrap();
    let asset_entry = AssetManifestEntry::new(
        "greeting.txt",
        nativeview_hash::sha256_bytes(&greeting_bytes),
        greeting_bytes.len() as u64,
        ASSET_FLAG_BUNDLED,
    )
    .expect("valid asset entry");
    let asset_manifest = AssetManifest::new(&server.base_url, vec![asset_entry]).expect("asset manifest");
    let assets_manifest_path = serve_dir.join("assets.nvmanifest");
    fs::write(&assets_manifest_path, asset_manifest.encode().expect("encode NVAM0001")).unwrap();
    let guest_meta_path = serve_dir.join("wasm-guest-meta.json");
    let guest_meta = WasmGuestMeta {
        schema_version: 1, guest_abi_version: NV_GUEST_ABI_VERSION,
        table_schema_hash: "0x0".to_owned(), wasm: "acme-guest.wasm".to_owned(),
        sha256: wasm_sha.clone(), size_bytes: wasm_bytes.len() as u64,
        wasm_br: None, brotli_size_bytes: None, required_modules: vec!["updater".to_owned()],
    };
    fs::write(&guest_meta_path, serde_json::to_vec_pretty(&guest_meta).unwrap()).unwrap();

    let ota_manifest_path = serve_dir.join("ota-manifest.json");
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

    // 5. Drive REAL `nativeview-updater` over the loopback HTTP server
    let now_s = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let trusted_key = TrustedPublicKey::from_base64("prod-e2e", &pub_b64).expect("trusted key");
    let fetcher: Arc<dyn FeedFetcher> = Arc::new(LoopbackHttpFetcher);
    let check_ctx = CheckContext {
        current_version: "1.0.0".to_owned(), current_sequence: 1, native_version: "1.0.0".to_owned(),
        target_platform: target_platform_key.to_owned(), channel: "stable".to_owned(),
        install_id: "e2e-install-001".to_owned(), origin: InstallOrigin::Standalone,
        now_unix_s: now_s,
        abi_info: HostAbiInfo {
            nv_abi_version: NV_ABI_VERSION, guest_abi_version: NV_GUEST_ABI_VERSION,
            table_schema_hash: 0, installed_modules: vec!["updater".to_owned()],
        },
        options: UpdateCheckOptions::default(), blacklisted_ids: Vec::new(),
    };

    let native_provider = NvManifestProvider::new(
        "e2e-native", NvManifestMode::Native, format!("{}/latest.json", server.base_url),
        vec![trusted_key.clone()], Arc::clone(&fetcher),
    );
    let native_info = native_provider.check(&check_ctx).expect("native check").expect("v2.0.0 available");
    assert!(
        matches!(native_info.kind, UpdateKind::NativeDelta | UpdateKind::NativeFull),
        "expected native update kind, got {:?}",
        native_info.kind
    );
    assert_eq!(native_info.version, "2.0.0");
    let delta_url = native_info.delta_url.as_deref().expect("delta_url present");

    if serve_dir.join("appcast.xml").is_file() {
        let sparkle = SparkleAppcastProvider::new(
            "e2e-sparkle", format!("{}/appcast.xml", server.base_url), Arc::clone(&fetcher),
        );
        let sp = sparkle.check(&check_ctx).expect("sparkle check").expect("sparkle v2.0.0");
        assert_eq!(sp.version, "2.0.0");
    }

    let fetched_delta = fetcher.fetch_bytes(delta_url, 64 * 1024 * 1024).expect("fetch delta");
    let reconstructed = apply_delta(&fs::read(&v1_delta_src).unwrap(), &fetched_delta)
        .expect("nativeview-updater apply_delta");
    assert_eq!(reconstructed, fs::read(&v2_delta_dst).unwrap());
    assert_eq!(sha256_hex(&reconstructed), native_info.sha256_hex);

    // DesktopSwapper atomic swap (v1 -> v2) + crash rollback (v2 -> v2.0.1-bad)
    let swap_dir = root.join("swap-test");
    fs::create_dir_all(&swap_dir).unwrap();
    let (live_bin, staged_v2, backup_bin) = (
        swap_dir.join("Acme.bin"), swap_dir.join("Acme-v2.bin"), swap_dir.join("Acme.bin.bak"),
    );
    fs::write(&live_bin, b"v1-binary").unwrap();
    fs::write(&staged_v2, b"v2-binary-good").unwrap();
    let swapper = DesktopSwapper::new(swap_dir.join("state"), Box::new(NoopSwapVerifier));
    swapper.perform_swap(&SwapPlan {
        target_path: live_bin.clone(), staged_path: staged_v2, backup_path: backup_bin.clone(),
        from_version: "1.0.0".into(), to_version: "2.0.0".into(),
        kind: SwapTargetKind::LinuxAppImageOrBinary, created_unix_s: now_s,
    }).expect("swap v1 -> v2");
    swapper.mark_healthy().expect("mark v2 healthy");
    assert!(!backup_bin.exists());

    let staged_bad = swap_dir.join("Acme-v2.0.1-bad.bin");
    fs::write(&staged_bad, b"v2.0.1-crashing").unwrap();
    let outcome = swapper.swap_and_verify(&SwapPlan {
        target_path: live_bin.clone(), staged_path: staged_bad, backup_path: backup_bin,
        from_version: "2.0.0".into(), to_version: "2.0.1".into(),
        kind: SwapTargetKind::LinuxAppImageOrBinary, created_unix_s: now_s,
    }, |_| Ok(42)).expect("crash rollback");
    assert_eq!(
        outcome,
        SwapReconcileResult::RolledBack { restored_version: "2.0.0".into(), failed_version: "2.0.1".into() }
    );
    assert_eq!(fs::read(&live_bin).unwrap(), b"v2-binary-good");

    // OTA manifest verify + OtaSlotManager A/B promotion + crash rollback after MAX_BOOT_ATTEMPTS
    let ota_raw = fetcher.fetch_bytes(&format!("{}/ota-manifest.json", server.base_url), 256 * 1024).unwrap();
    let ota_manifest = parse_signed_ota_manifest(&ota_raw, std::slice::from_ref(&trusted_key), now_s)
        .expect("verify signed ota-manifest.json");
    assert_eq!(ota_manifest.version, "2.0.0");
    assert_eq!(ota_manifest.wasm_sha256, wasm_sha);

    let ota_provider = NvManifestProvider::new(
        "e2e-ota", NvManifestMode::Ota, format!("{}/ota-manifest.json", server.base_url),
        vec![trusted_key], Arc::clone(&fetcher),
    );
    let ota_info = ota_provider.check(&check_ctx).expect("ota check").expect("ota v2.0.0");
    assert_eq!(ota_info.kind, UpdateKind::Ota);
    let fetched_wasm = fetcher.fetch_bytes(&ota_manifest.wasm_url, 16 * 1024 * 1024).unwrap();

    let mut slots = OtaSlotManager::open(root.join("app-data"), "1.0.0", "fp-e2e-1").unwrap();
    let slot_a = slots
        .stage_and_activate(
            &ota_info.update_id, "2.0.0", 2, &fetched_wasm, &ota_manifest.wasm_sha256,
            &[("greeting.txt", &greeting_bytes)],
        )
        .expect("stage slot A");
    assert_eq!(slot_a, SlotId::A);
    assert_eq!(slots.resolve_boot_slot().unwrap().slot, Some(SlotId::A));
    slots.mark_healthy().expect("promote slot A");
    assert_eq!(slots.state().active_slot, Some(SlotId::A));

    let bad_wasm = b"\0asm\x01\x00\x00\x00\x00\x09\x04name\x01\x03bad".to_vec();
    let slot_b = slots
        .stage_and_activate("ota-2.0.1-bad", "2.0.1", 3, &bad_wasm, &sha256_hex(&bad_wasm), &[])
        .expect("stage bad slot B");
    assert_eq!(slot_b, SlotId::B);
    for _ in 0..MAX_BOOT_ATTEMPTS {
        assert_eq!(slots.resolve_boot_slot().unwrap().slot, Some(SlotId::B));
    }
    let rollback = slots.resolve_boot_slot().expect("rollback after crash budget");
    assert_eq!(rollback.slot, Some(SlotId::A));
    assert!(rollback.rolled_back_reason.is_some());
    assert!(slots.state().is_blacklisted("ota-2.0.1-bad"));

    // 6. `nv deploy init` + `nv deploy all --dry-run` verifying workflow YAML & zero leaked secrets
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
    let deploy_out = run_nv(
        &app_v2,
        &["deploy", "all", "--artifacts", serve_dir.to_str().unwrap(), "--version", "2.0.0", "--dry-run"],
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
    assert!(!deploy_out.contains(gh_secret));
    assert!(!deploy_out.contains(s3_ak));
    assert!(!deploy_out.contains(s3_sk));
    assert!(!wf_yaml.contains(gh_secret));
}
