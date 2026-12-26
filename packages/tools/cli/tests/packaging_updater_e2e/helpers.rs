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

pub fn write_build_inventory(
    dir: &Path,
    target: &str,
    target_triple: &str,
    arch: &str,
    version: &str,
    executable_path: &str,
    a11y_dll: Option<&str>,
) {
    fs::create_dir_all(dir).expect("mkdir inventory dir");
    let runtime_libs = match a11y_dll {
        Some(dll) => serde_json::json!([dll]),
        None => serde_json::json!([]),
    };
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
        "a11y_dll": a11y_dll,
    });
    fs::write(
        dir.join("nv-build-inventory.json"),
        serde_json::to_vec_pretty(&inv).expect("serialize inventory"),
    )
    .expect("write nv-build-inventory.json");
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
