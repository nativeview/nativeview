//! Portable cross-platform Rust builder for `hosts/web-shell` WASM dev bundles.
//!
//! Replaces Unix-only `./hosts/web-shell/build.sh --dev` spawning inside `nve dev` with direct
//! `cargo rustc --target wasm32-unknown-unknown` + `wasm-bindgen` + content-hashed staging and
//! `manifest.json` publishing so Windows, macOS, and Linux behave identically without `bash`,
//! `awk`, `find`, `xargs`, or `shasum`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use nve_abi::xxh64;

const WASM_TARGET: &str = "wasm32-unknown-unknown";
const HASH_SEED: u64 = 0x4E56_4557_4542_3031;

/// Supported `hosts/web-shell` bundle variants (matching `hosts/web-shell/Cargo.toml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum WebShellBundle {
    Dev,
    Studio,
    KitchenSink,
    Issues,
}

impl WebShellBundle {
    pub(crate) fn dir_name(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Studio => "studio",
            Self::KitchenSink => "kitchen-sink",
            Self::Issues => "issues",
        }
    }

    pub(crate) fn cargo_feature_args(self, issues_probes: bool) -> &'static [&'static str] {
        match self {
            Self::Dev => &[],
            Self::Studio => &["--no-default-features", "--features", "app-studio"],
            Self::KitchenSink => &["--no-default-features", "--features", "app-kitchen-sink"],
            Self::Issues if issues_probes => &[
                "--no-default-features",
                "--features",
                "app-issues,issues-probes",
            ],
            Self::Issues => &["--no-default-features", "--features", "app-issues"],
        }
    }
}

/// Extracts the locked version of `crate_name` from a `Cargo.lock` document.
pub(crate) fn parse_cargo_lock_version(lock_content: &str, crate_name: &str) -> Option<String> {
    let needle = format!("name = \"{crate_name}\"");
    let mut lines = lock_content.lines();
    while let Some(line) = lines.next() {
        if line.trim() == needle {
            for next_line in lines.by_ref() {
                let trimmed = next_line.trim();
                if trimmed.is_empty() || trimmed.starts_with("[[") {
                    break;
                }
                if let Some(rest) = trimmed.strip_prefix("version = \"")
                    && let Some(ver) = rest.strip_suffix('"')
                {
                    return Some(ver.to_owned());
                }
            }
        }
    }
    None
}

/// Parses the semver token from `wasm-bindgen --version` output (e.g. `"wasm-bindgen 0.2.130"`).
pub(crate) fn parse_wasm_bindgen_version(stdout: &str) -> Option<String> {
    stdout.split_whitespace().nth(1).map(str::to_owned)
}

/// Resolves the `wasm-bindgen` executable name (honoring `WASM_BINDGEN` env var) and checks it
/// against `Cargo.lock`'s `wasm-bindgen` version.
pub(crate) fn verify_wasm_bindgen(repo_root: &Path) -> Result<String, String> {
    let bin = env::var("WASM_BINDGEN")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "wasm-bindgen".to_owned());
    let locked_ver = fs::read_to_string(repo_root.join("Cargo.lock"))
        .ok()
        .and_then(|s| parse_cargo_lock_version(&s, "wasm-bindgen"));

    let out = ProcessCommand::new(&bin).arg("--version").output().map_err(|e| {
        match locked_ver.as_deref() {
            Some(ver) => format!(
                "'{bin}' not found ({e}). Install with: cargo install --locked wasm-bindgen-cli --version {ver}"
            ),
            None => format!("'{bin}' not found ({e}). Install with: cargo install wasm-bindgen-cli"),
        }
    })?;
    if !out.status.success() {
        return Err(format!("'{bin} --version' failed with {}", out.status));
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let cli_ver = parse_wasm_bindgen_version(&stdout).ok_or_else(|| {
        format!(
            "could not parse version from '{bin} --version' output: '{}'",
            stdout.trim()
        )
    })?;
    if let Some(locked) = locked_ver
        && cli_ver != locked
    {
        return Err(format!(
            "wasm-bindgen CLI version ({cli_ver}) != Cargo.lock wasm-bindgen ({locked}). Fix with: cargo install -f --locked wasm-bindgen-cli --version {locked}"
        ));
    }
    Ok(bin)
}

/// Ensures the `wasm32-unknown-unknown` rustc target is installed when `rustup` is available.
fn ensure_wasm32_target() -> Result<(), String> {
    let Ok(out) = ProcessCommand::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
    else {
        // Systems without rustup (e.g. Nix/distro toolchains) may already provide the target.
        return Ok(());
    };
    if !out.status.success() {
        return Ok(());
    }
    let installed = String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|line| line.trim() == WASM_TARGET);
    if installed {
        return Ok(());
    }
    let status = ProcessCommand::new("rustup")
        .args(["target", "add", WASM_TARGET])
        .status()
        .map_err(|e| format!("failed to run `rustup target add {WASM_TARGET}`: {e}"))?;
    if !status.success() {
        return Err(format!(
            "`rustup target add {WASM_TARGET}` failed with {status}; install the target manually"
        ));
    }
    Ok(())
}

/// Computes a deterministic 16-hex content hash over every non-precompressed file under `stage_dir`.
pub(crate) fn hash_staged_bundle_dir(stage_dir: &Path) -> Result<String, String> {
    let mut rel_files = Vec::new();
    collect_files_sorted(stage_dir, stage_dir, &mut rel_files)?;
    rel_files.sort();

    let mut summary = Vec::with_capacity(rel_files.len() * 48);
    for (rel, full_path) in rel_files {
        let bytes = fs::read(&full_path)
            .map_err(|e| format!("failed to read staged file '{}': {e}", full_path.display()))?;
        let file_hash = xxh64(&bytes, HASH_SEED);
        summary.extend_from_slice(&(rel.len() as u64).to_le_bytes());
        summary.extend_from_slice(rel.as_bytes());
        summary.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        summary.extend_from_slice(&file_hash.to_le_bytes());
    }
    let digest = xxh64(&summary, HASH_SEED);
    Ok(format!("{digest:016x}"))
}

fn collect_files_sorted(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|e| format!("failed to read '{}': {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate '{}': {e}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_files_sorted(root, &path, out)?;
        } else if path.is_file() {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("br") || ext.eq_ignore_ascii_case("gz") {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
}

/// Publishes a finished staging directory as `<out_dir>/<hash>/` + `<out_dir>/manifest.json`.
pub(crate) fn publish_staged_bundle(stage_dir: &Path, out_dir: &Path) -> Result<String, String> {
    let hash = hash_staged_bundle_dir(stage_dir)?;
    if out_dir.exists() {
        fs::remove_dir_all(out_dir)
            .map_err(|e| format!("failed to clean '{}': {e}", out_dir.display()))?;
    }
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
    let dest = out_dir.join(&hash);
    fs::rename(stage_dir, &dest).map_err(|e| {
        format!(
            "failed to publish staged bundle '{}' -> '{}': {e}",
            stage_dir.display(),
            dest.display()
        )
    })?;
    let manifest = format!(
        "{{\"js\":\"{hash}/nve_web_shell.js\",\"wasm\":\"{hash}/nve_web_shell_bg.wasm\"}}\n"
    );
    let manifest_path = out_dir.join("manifest.json");
    fs::write(&manifest_path, manifest)
        .map_err(|e| format!("failed to write '{}': {e}", manifest_path.display()))?;
    Ok(hash)
}

/// Builds a debug `nve-web-shell` WASM bundle in pure Rust and publishes it into
/// `<repo_root>/hosts/web-shell/pkg/<bundle>/<hash>/` + `manifest.json`.
pub(crate) fn build_web_shell_dev_bundle(
    repo_root: &Path,
    target_dir: &Path,
    bundle: WebShellBundle,
) -> Result<PathBuf, String> {
    let web_shell_dir = repo_root.join("hosts").join("web-shell");
    if !web_shell_dir.join("Cargo.toml").is_file() {
        return Err(format!(
            "hosts/web-shell/Cargo.toml not found under '{}'",
            repo_root.display()
        ));
    }

    let wasm_bindgen = verify_wasm_bindgen(repo_root)?;
    ensure_wasm32_target()?;

    let issues_probes = env::var("NVE_ISSUES_PROBES").is_ok_and(|v| v.trim() == "1");
    let mut cmd = ProcessCommand::new("cargo");
    cmd.current_dir(repo_root)
        .env("CARGO_TARGET_DIR", target_dir)
        .arg("rustc");
    if repo_root.join("Cargo.lock").is_file() {
        cmd.arg("--locked");
    }
    cmd.args(["-p", "nve-web-shell"])
        .args(bundle.cargo_feature_args(issues_probes))
        .args(["--lib", "--crate-type", "cdylib", "--target", WASM_TARGET]);

    let status = cmd
        .status()
        .map_err(|e| format!("failed to invoke `cargo rustc -p nve-web-shell`: {e}"))?;
    if !status.success() {
        return Err(format!(
            "`cargo rustc -p nve-web-shell` ({}) failed with {status}",
            bundle.dir_name()
        ));
    }

    let wasm_input = target_dir
        .join(WASM_TARGET)
        .join("debug")
        .join("nve_web_shell.wasm");
    if !wasm_input.is_file() {
        return Err(format!(
            "expected compiled WASM artifact at '{}'",
            wasm_input.display()
        ));
    }

    let pkg_root = web_shell_dir.join("pkg");
    fs::create_dir_all(&pkg_root)
        .map_err(|e| format!("failed to create '{}': {e}", pkg_root.display()))?;
    let stage_dir = pkg_root.join(format!(".{}.staging", bundle.dir_name()));
    if stage_dir.exists() {
        fs::remove_dir_all(&stage_dir)
            .map_err(|e| format!("failed to clean '{}': {e}", stage_dir.display()))?;
    }
    fs::create_dir_all(&stage_dir)
        .map_err(|e| format!("failed to create '{}': {e}", stage_dir.display()))?;

    let bg_status = ProcessCommand::new(&wasm_bindgen)
        .args(["--target", "web", "--no-typescript", "--out-dir"])
        .arg(&stage_dir)
        .arg(&wasm_input)
        .status()
        .map_err(|e| format!("failed to run '{wasm_bindgen}': {e}"))?;
    if !bg_status.success() {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(format!("'{wasm_bindgen}' failed with {bg_status}"));
    }

    let out_dir = pkg_root.join(bundle.dir_name());
    let hash = publish_staged_bundle(&stage_dir, &out_dir)?;
    Ok(out_dir.join(hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cargo_lock_and_wasm_bindgen_versions() {
        let lock = r#"
[[package]]
name = "other"
version = "1.0.0"

[[package]]
name = "wasm-bindgen"
version = "0.2.130"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "wasm-bindgen-backend"
version = "0.2.130"
"#;
        assert_eq!(
            parse_cargo_lock_version(lock, "wasm-bindgen").as_deref(),
            Some("0.2.130")
        );
        assert_eq!(parse_cargo_lock_version(lock, "missing-crate"), None);
        assert_eq!(
            parse_wasm_bindgen_version("wasm-bindgen 0.2.130\n").as_deref(),
            Some("0.2.130")
        );
        assert_eq!(parse_wasm_bindgen_version("wasm-bindgen"), None);
    }

    #[test]
    fn bundle_feature_flags_match_web_shell_manifest() {
        assert!(WebShellBundle::Dev.cargo_feature_args(false).is_empty());
        assert_eq!(
            WebShellBundle::Studio.cargo_feature_args(false),
            &["--no-default-features", "--features", "app-studio"]
        );
        assert_eq!(
            WebShellBundle::KitchenSink.cargo_feature_args(false),
            &["--no-default-features", "--features", "app-kitchen-sink"]
        );
        assert_eq!(
            WebShellBundle::Issues.cargo_feature_args(false),
            &["--no-default-features", "--features", "app-issues"]
        );
        assert_eq!(
            WebShellBundle::Issues.cargo_feature_args(true),
            &[
                "--no-default-features",
                "--features",
                "app-issues,issues-probes"
            ]
        );
    }

    #[test]
    fn publish_staged_bundle_hashes_deterministically_and_writes_manifest() {
        let root = std::env::temp_dir().join(format!(
            "nve-cli-web-shell-stage-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let stage1 = root.join(".dev.staging");
        let stage2 = root.join(".dev2.staging");
        for stage in [&stage1, &stage2] {
            fs::create_dir_all(stage.join("snippets/s1")).unwrap();
            fs::write(stage.join("nve_web_shell.js"), "export default 1;\n").unwrap();
            fs::write(stage.join("nve_web_shell_bg.wasm"), b"\0asm\x01\0\0\0").unwrap();
            fs::write(stage.join("snippets/s1/a.js"), "export const x = 2;\n").unwrap();
        }
        // Precompressed derivatives must not alter the bundle hash.
        fs::write(stage2.join("nve_web_shell_bg.wasm.br"), b"compressed").unwrap();
        fs::write(stage2.join("nve_web_shell_bg.wasm.gz"), b"gzipped").unwrap();

        let h1 = hash_staged_bundle_dir(&stage1).unwrap();
        let h2 = hash_staged_bundle_dir(&stage2).unwrap();
        assert_eq!(h1.len(), 16);
        assert_eq!(h1, h2);

        // Changing any shipped file changes the hash.
        fs::write(stage2.join("snippets/s1/a.js"), "export const x = 3;\n").unwrap();
        let h3 = hash_staged_bundle_dir(&stage2).unwrap();
        assert_ne!(h1, h3);

        let out_dir = root.join("pkg/dev");
        let published = publish_staged_bundle(&stage1, &out_dir).unwrap();
        assert_eq!(published, h1);
        assert!(!stage1.exists(), "staging dir renamed into out_dir/<hash>");
        assert!(out_dir.join(&published).join("nve_web_shell.js").is_file());
        assert!(
            out_dir
                .join(&published)
                .join("nve_web_shell_bg.wasm")
                .is_file()
        );
        let manifest_raw = fs::read_to_string(out_dir.join("manifest.json")).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&manifest_raw).unwrap();
        assert_eq!(
            manifest["js"].as_str(),
            Some(format!("{published}/nve_web_shell.js").as_str())
        );
        assert_eq!(
            manifest["wasm"].as_str(),
            Some(format!("{published}/nve_web_shell_bg.wasm").as_str())
        );

        let _ = fs::remove_dir_all(&root);
    }
}
