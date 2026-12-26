//! Helpers for `packaging_updater_e2e.rs`: loopback HTTP/1.1 server, real child process
//! compilation via `rustc`, synthetic build inventory staging, and `nv` CLI invocation.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub fn run_nv(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> String {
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

pub fn write_app_scaffold(
    app_dir: &Path,
    version: &str,
    endpoints: &[String],
    pubkey_id_and_b64: Option<(&str, &str)>,
) {
    fs::create_dir_all(app_dir).expect("mkdir app");
    fs::write(
        app_dir.join("Cargo.toml"),
        format!("[package]\nname = \"acme-studio\"\nversion = \"{version}\"\nedition = \"2024\"\n"),
    )
    .expect("write Cargo.toml");

    let endpoints_toml = endpoints
        .iter()
        .map(|u| format!("\"{u}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let pubkeys_block = match pubkey_id_and_b64 {
        Some((kid, b64)) => format!("\n[updater.pubkeys]\n{kid} = \"{b64}\"\n"),
        None => String::new(),
    };
    let manifest_toml = format!(
        r#"[app]
name = "Acme Studio"
id = "com.acme.studio"
executable = "acme-studio"

[windows]
publisher = "CN=Acme Studio Inc, O=Acme, C=US"
publisher_display_name = "Acme Studio Inc"

[package]
artifact_name = "acme-studio"

[package.windows]
appinstaller_uri = "https://releases.acme.invalid/acme-studio.appinstaller"
appinstaller_msix_uri = "https://releases.acme.invalid/acme-studio.msix"

[updater]
enabled = true
channel = "stable"
endpoints = [{endpoints_toml}]
private_key_env = "NV_RELEASE_SIGNING_KEY"
{pubkeys_block}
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
"#
    );
    fs::write(app_dir.join("nativeview.toml"), manifest_toml).expect("write nativeview.toml");
}

#[allow(clippy::too_many_arguments)]
pub fn write_build_inventory(
    dir: &Path,
    target: &str,
    target_triple: &str,
    arch: &str,
    version: &str,
    executable_path: &str,
    a11y_dll: Option<&str>,
    extra_runtime_libs: &[&str],
    host_modules: &[&str],
) {
    fs::create_dir_all(dir).expect("mkdir inventory dir");
    let mut runtime_libs: Vec<&str> = extra_runtime_libs.to_vec();
    if let Some(dll) = a11y_dll
        && !runtime_libs.contains(&dll)
    {
        runtime_libs.push(dll);
    }
    let inv = serde_json::json!({
        "schema_version": 1,
        "target": target,
        "target_triple": target_triple,
        "arch": arch,
        "app_id": "com.acme.studio",
        "app_name": "Acme Studio",
        "version": version,
        "executable_name": "acme-studio",
        "executable_path": executable_path,
        "runtime_libs": runtime_libs,
        "host_modules": host_modules,
        "a11y_dll": a11y_dll,
    });
    fs::write(
        dir.join("nv-build-inventory.json"),
        serde_json::to_vec_pretty(&inv).expect("serialize inventory"),
    )
    .expect("write nv-build-inventory.json");
}

#[cfg(target_os = "macos")]
pub fn compile_test_dylib(work_dir: &Path, lib_name: &str) -> PathBuf {
    fs::create_dir_all(work_dir).expect("mkdir dylib compile dir");
    let src_path = work_dir.join(format!("{lib_name}.rs"));
    let dylib_path = work_dir.join(format!("lib{lib_name}.dylib"));
    fs::write(&src_path, "#[unsafe(no_mangle)] pub extern \"C\" fn nv_updater_e2e_stub() -> u32 { 1 }\n")
        .expect("write dylib source");
    let out = Command::new("rustc")
        .args(["--crate-type", "cdylib", "-C", "opt-level=0", "-C", "debuginfo=0", "-o"])
        .arg(&dylib_path)
        .arg(&src_path)
        .output()
        .expect("invoke rustc cdylib");
    assert!(
        out.status.success(),
        "rustc cdylib failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    dylib_path
}

pub fn has_sparkle_compatible_macos_archive(dirs: &[PathBuf]) -> bool {
    dirs.iter().any(|dir| {
        fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                let p = e.path();
                p.is_file()
                    && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                        n.contains("macos")
                            && (n.ends_with(".dmg")
                                || n.ends_with(".pkg")
                                || n.ends_with(".zip")
                                || n.ends_with(".tar.xz")
                                || n.ends_with(".tar.gz"))
                    })
            })
    })
}

pub fn zip_contains_entry_name(zip_path: &Path, needle: &str) -> bool {
    let bytes = fs::read(zip_path).expect("read zip bytes");
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

pub fn verify_release_plan_s3_parity_for_stable_and_beta(
    root: &Path,
    app_v2: &Path,
    pub_dir: &Path,
    server_base_url: &str,
    priv_key: &Path,
) {
    use nativeview_cli::release::{ReleasePublicationLayout, ReleasePublicationPlan, RELEASE_PLAN_FILENAME};

    // 1. Verify `stable` release-plan.json exists and every entry resolves 1:1 with S3 keys.
    let stable_plan_path = pub_dir.join(RELEASE_PLAN_FILENAME);
    assert!(stable_plan_path.is_file(), "stable release-plan.json must be emitted");
    let stable_plan: ReleasePublicationPlan = serde_json::from_str(
        &fs::read_to_string(&stable_plan_path).expect("read stable release-plan.json"),
    )
    .expect("parse stable release-plan.json");
    assert_eq!(stable_plan.channel, "stable");
    assert_eq!(stable_plan.version, "2.0.0");
    let stable_layout = ReleasePublicationLayout::from_base_url(server_base_url, "stable", "2.0.0")
        .expect("stable publication layout")
        .with_prefix(Some("releases/acme"))
        .expect("stable S3 prefix");
    for entry in &stable_plan.files {
        let s3_key = stable_layout
            .url_to_object_key(&entry.public_url)
            .expect("stable URL must map to S3 key");
        assert_eq!(
            s3_key,
            format!("releases/acme/{}", entry.object_key),
            "stable release-plan.json entry '{}' must match S3 key 1:1",
            entry.relative_path
        );
    }

    // 2. Verify `beta` channel separation: emit beta manifest + release-plan.json and verify
    //    `nv deploy s3 --dry-run` places beta feed under `releases/acme/beta/latest.json` (never colliding with stable).
    let beta_art_dir = root.join("beta-artifacts");
    fs::create_dir_all(&beta_art_dir).expect("mkdir beta-artifacts");
    let beta_tar = beta_art_dir.join("acme-studio-2.0.0-linux-x86_64.tar.zst");
    fs::write(&beta_tar, b"beta-tar-zst-bytes").expect("write beta tar");
    let beta_pub_dir = root.join("published-beta");
    fs::create_dir_all(&beta_pub_dir).expect("mkdir published-beta");
    run_nv(
        app_v2,
        &[
            "release", "manifest",
            "--artifacts", beta_art_dir.to_str().expect("utf8 beta_art_dir"),
            "--version", "2.0.0", "--sequence", "3", "--channel", "beta",
            "--base-url", server_base_url,
            "--key-id", "prod-e2e", "--private-key", priv_key.to_str().expect("utf8 priv_key"),
            "--out-dir", beta_pub_dir.to_str().expect("utf8 beta_pub_dir"),
        ],
        &[],
    );
    let beta_plan: ReleasePublicationPlan = serde_json::from_str(
        &fs::read_to_string(beta_pub_dir.join(RELEASE_PLAN_FILENAME))
            .expect("read beta release-plan.json"),
    )
    .expect("parse beta release-plan.json");
    assert_eq!(beta_plan.channel, "beta");
    let beta_feed_entry = beta_plan
        .files
        .iter()
        .find(|f| f.relative_path == "latest.json")
        .expect("beta release-plan.json must list latest.json");
    assert_eq!(beta_feed_entry.object_key, "beta/latest.json");
    assert_ne!(beta_feed_entry.object_key, "latest.json", "beta must never overwrite stable latest.json");

    // Stage beta artifact alongside beta feeds so `nv deploy s3 --dry-run` verifies every planned file!
    fs::copy(
        &beta_tar,
        beta_pub_dir.join(beta_tar.file_name().expect("beta tar filename")),
    )
    .expect("copy beta tar into beta publish dir");
    let beta_s3_out = run_nv(
        app_v2,
        &[
            "deploy", "s3",
            "--artifacts", beta_pub_dir.to_str().expect("utf8 beta_pub_dir"),
            "--version", "2.0.0",
            "--dry-run",
        ],
        &[
            ("NV_S3_BUCKET", "acme-releases-bucket"),
            ("NV_S3_ENDPOINT", "https://r2.acme.invalid"),
            ("NV_S3_ACCESS_KEY_ID", "AKIA_BETA_TEST"),
            ("NV_S3_SECRET_ACCESS_KEY", "SECRET_BETA_TEST"),
        ],
    );
    assert!(
        beta_s3_out.contains("releases/acme/beta/latest.json"),
        "beta S3 deploy plan must target channel-separated feed key:\n{beta_s3_out}"
    );
    assert!(
        beta_s3_out.contains("releases/acme/beta/2.0.0/acme-studio-2.0.0-linux-x86_64.tar.zst"),
        "beta S3 deploy plan must target channel-separated artifact key:\n{beta_s3_out}"
    );
}

pub fn exercise_real_process_swap_and_rollback(root: &Path) {
    use std::time::{SystemTime, UNIX_EPOCH};
    use nativeview_updater::native::swap::{
        DesktopSwapper, NoopSwapVerifier, SwapPlan, SwapReconcileResult, SwapTargetKind,
    };

    let swap_dir = root.join("real-process-swap");
    let compile_dir = swap_dir.join("compiled");
    let exe_v1 = compile_test_executable(&compile_dir, "child_v1", "fn main() { println!(\"v1.0.0\"); }\n");
    let exe_v2_good = compile_test_executable(
        &compile_dir,
        "child_v2_good",
        "fn main() {\n\
         \x20 if let Ok(p) = std::env::var(\"NV_HEALTHY_MARKER\") { std::fs::write(p, \"healthy\\n\").unwrap(); }\n\
         \x20 println!(\"v2.0.0\");\n\
         }\n",
    );
    let exe_v2_bad = compile_test_executable(
        &compile_dir,
        "child_v2_bad",
        "fn main() { eprintln!(\"simulated startup crash\"); std::process::exit(42); }\n",
    );
    let v2_good_bytes = fs::read(&exe_v2_good).expect("read compiled v2_good");
    let live_bin = swap_dir.join(format!("AcmeApp{}", std::env::consts::EXE_SUFFIX));
    let backup_bin = swap_dir.join(format!("AcmeApp{}.bak", std::env::consts::EXE_SUFFIX));
    fs::copy(&exe_v1, &live_bin).expect("stage live v1 binary");

    let now_s = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let swapper = DesktopSwapper::new(swap_dir.join("state"), Box::new(NoopSwapVerifier));
    let marker_path = swapper.healthy_marker_path();

    let spawn_real_child = |target: &Path| {
        let status = Command::new(target)
            .env("NV_HEALTHY_MARKER", &marker_path)
            .status()
            .expect("spawn compiled swap target");
        Ok(status.code().unwrap_or(-1))
    };

    let staged_good = swap_dir.join("staged-v2-good");
    fs::copy(&exe_v2_good, &staged_good).expect("stage v2 good");
    let promote = swapper
        .swap_and_verify(
            &SwapPlan {
                target_path: live_bin.clone(),
                staged_path: staged_good,
                backup_path: backup_bin.clone(),
                from_version: "1.0.0".into(),
                to_version: "2.0.0".into(),
                kind: SwapTargetKind::LinuxAppImageOrBinary,
                created_unix_s: now_s,
            },
            spawn_real_child,
        )
        .expect("real child swap 1.0.0 -> 2.0.0");
    assert_eq!(promote, SwapReconcileResult::ConfirmedHealthy { version: "2.0.0".into() });
    assert!(!backup_bin.exists());
    let live_out = Command::new(&live_bin).output().expect("exec live v2.0.0");
    assert_eq!(String::from_utf8_lossy(&live_out.stdout).trim(), "v2.0.0");

    let staged_bad = swap_dir.join("staged-v2-bad");
    fs::copy(&exe_v2_bad, &staged_bad).expect("stage v2 bad");
    let rolled_back = swapper
        .swap_and_verify(
            &SwapPlan {
                target_path: live_bin.clone(),
                staged_path: staged_bad,
                backup_path: backup_bin,
                from_version: "2.0.0".into(),
                to_version: "2.0.1".into(),
                kind: SwapTargetKind::LinuxAppImageOrBinary,
                created_unix_s: now_s,
            },
            spawn_real_child,
        )
        .expect("real crashing child rollback");
    assert_eq!(
        rolled_back,
        SwapReconcileResult::RolledBack {
            restored_version: "2.0.0".into(),
            failed_version: "2.0.1".into(),
        }
    );
    assert_eq!(
        fs::read(&live_bin).expect("read restored binary"),
        v2_good_bytes,
        "restored binary must match v2.0.0"
    );
}

pub fn make_synthetic_payload(seed: u32, len: usize, edits: &[(usize, u8)]) -> Vec<u8> {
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

/// Compiles a tiny real native executable using `rustc` for live child-process swap verification.
pub fn compile_test_executable(work_dir: &Path, name: &str, rust_main_src: &str) -> PathBuf {
    fs::create_dir_all(work_dir).expect("mkdir compile dir");
    let src_path = work_dir.join(format!("{name}.rs"));
    let exe_name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let bin_path = work_dir.join(exe_name);
    fs::write(&src_path, rust_main_src).expect("write rust source");
    let out = Command::new("rustc")
        .args(["-C", "opt-level=0", "-C", "debuginfo=0", "-o"])
        .arg(&bin_path)
        .arg(&src_path)
        .output()
        .expect("invoke rustc");
    assert!(
        out.status.success(),
        "rustc failed compiling {name}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    bin_path
}

/// Extracts the first ```toml title="nativeview.toml"``` code block from `getting-started.mdx`.
pub fn extract_getting_started_updater_toml() -> String {
    let mdx_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/updater/docs/getting-started.mdx");
    let text = fs::read_to_string(&mdx_path).expect("failed to read getting-started.mdx");
    let marker = "```toml title=\"nativeview.toml\"\n";
    let start = text
        .find(marker)
        .expect("getting-started.mdx must contain a ```toml title=\"nativeview.toml\"``` block")
        + marker.len();
    let rest = &text[start..];
    let end = rest
        .find("\n```")
        .expect("unterminated nativeview.toml fenced block in getting-started.mdx");
    rest[..end].to_owned()
}

pub const CANONICAL_MANIFEST_TOML: &str = r#"
[app]
name = "Acme Studio"
id = "com.acme.studio"
executable = "acme-studio"

[package]
artifact_name = "acme-studio"

[updater]
enabled = true
channel = "stable"
delta = true
endpoints = ["https://updates.example.com/{{channel}}/latest.json"]
private_key_env = "NV_RELEASE_SIGNING_KEY"
sparkle = true
sparkle_feed_url = "https://updates.example.com/appcast.xml"
appinstaller = true

[updater.pubkeys]
key-2026 = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
key-2027 = "ERERERERERERERERERERERERERERERERERERERERERE="

[updater.ota]
enabled = true
endpoints = ["https://updates.example.com/ota/{{channel}}/{{target}}/manifest.json"]
max_boot_attempts = 2
include_assets = true
hot_swap = true

[android.updater]
distribution = "play"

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

pub fn find_file_with_ext(dir: &Path, suffix: &str) -> PathBuf {
    let mut matches: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(suffix))
        })
        .collect();
    matches.sort();
    matches
        .into_iter()
        .next()
        .expect("expected matching artifact file in output directory")
}

pub fn read_tar_zst_file(archive: &Path, target_suffix: &str) -> Option<Vec<u8>> {
    let file = fs::File::open(archive).ok()?;
    let dec = zstd::stream::read::Decoder::new(file).ok()?;
    let mut tar = tar::Archive::new(dec);
    for entry in tar.entries().ok()?.flatten() {
        let path = entry.path().ok()?.to_string_lossy().into_owned();
        if path == target_suffix || path.ends_with(&format!("/{target_suffix}")) {
            let mut buf = Vec::new();
            let mut e = entry;
            e.read_to_end(&mut buf).ok()?;
            return Some(buf);
        }
    }
    None
}

pub struct LoopbackServer {
    pub base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackServer {
    pub fn start(root: PathBuf) -> Self {
        fs::create_dir_all(&root).expect("mkdir serve root");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("set nonblocking");
        let addr = listener.local_addr().expect("local addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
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
        Self {
            base_url: format!("http://127.0.0.1:{}", addr.port()),
            stop,
            handle: Some(handle),
        }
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
