//! `nv sdk install|path|verify` — manage the read-only cached NativeView SDK (`sdk-manifest.json`).

use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;

use crate::cargo_env::sdk::{
    default_sdk_cache_dir, fetch_and_extract_verified_with_policy, normalize_version_tag,
    sha256_file_hex, validate_relative_sdk_path, SdkManifest, CLI_VERSION, SDK_MANIFEST_FILENAME,
};
use crate::cargo_env::{absolutize_path_from, is_nv_sdk_root};

const GITHUB_RELEASES_BASE: &str = "https://github.com/nativeview/nativeview/releases/download";
pub(crate) const ENV_SDK_CDN_URL: &str = "NV_SDK_CDN_URL";

#[derive(Subcommand, Debug, Clone)]
pub(crate) enum SdkAction {
    /// Download (or unpack a local archive) and verify the read-only NativeView SDK cache.
    Install {
        /// SDK version to install (defaults to this CLI's version).
        #[arg(long, default_value = CLI_VERSION)]
        version: String,
        /// Optional local `.tar.zst` or `.tar.gz` SDK archive to install offline.
        #[arg(long)]
        archive: Option<PathBuf>,
        /// Optional explicit download URL (defaults to `$NV_SDK_CDN_URL/nativeview-sdk-v<ver>.tar.gz` or GitHub Releases).
        #[arg(long)]
        url: Option<String>,
        /// Expected SHA-256 hex digest for verification (auto-resolved from SHA256SUMS.txt/.sha256 when omitted).
        #[arg(long)]
        sha256: Option<String>,
        /// Explicitly allow installing an archive with no SHA-256 checksum (unsafe; for local unsigned archives only).
        #[arg(long, default_value_t = false)]
        allow_unverified: bool,
        /// Reinstall even if the versioned cache directory already exists.
        #[arg(long, default_value_t = false)]
        force: bool,
    },
    /// Print the active NV SDK root path (or versioned cache path).
    Path {
        /// SDK version for cache lookup (defaults to this CLI's version).
        #[arg(long, default_value = CLI_VERSION)]
        version: String,
        /// Explicit `--sdk-root` override.
        #[arg(long)]
        sdk_root: Option<PathBuf>,
    },
    /// Verify `sdk-manifest.json`, required ABI headers, and `generated-files.sha256` checksums.
    Verify {
        /// Explicit SDK directory to verify (defaults to `$NV_SDK_ROOT` or versioned cache).
        #[arg(long)]
        sdk_root: Option<PathBuf>,
        /// SDK version for cache lookup when `--sdk-root` and `$NV_SDK_ROOT` are unset.
        #[arg(long, default_value = CLI_VERSION)]
        version: String,
    },
}

pub(crate) fn cmd_sdk(action: SdkAction) {
    let res = match action {
        SdkAction::Install {
            version,
            archive,
            url,
            sha256,
            allow_unverified,
            force,
        } => run_sdk_install(
            &version,
            archive.as_deref(),
            url.as_deref(),
            sha256.as_deref(),
            allow_unverified,
            force,
        ),
        SdkAction::Path { version, sdk_root } => run_sdk_path(&version, sdk_root.as_deref()),
        SdkAction::Verify { sdk_root, version } => run_sdk_verify(sdk_root.as_deref(), &version),
    };
    if let Err(err) = res {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

pub(crate) fn resolve_sdk_download_source(
    tag: &str,
    archive: Option<&Path>,
    url: Option<&str>,
    cdn_base_url: Option<&str>,
) -> Result<String, String> {
    if let Some(path) = archive {
        return Ok(path.display().to_string());
    }
    if let Some(custom_url) = url.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(custom_url.to_owned());
    }
    if let Some(cdn) = cdn_base_url
        .map(str::trim)
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
    {
        if !(cdn.starts_with("https://") || cdn.starts_with("http://")) {
            return Err(format!(
                "invalid {ENV_SDK_CDN_URL} '{cdn}': must start with 'https://' or 'http://'"
            ));
        }
        return Ok(format!("{cdn}/nativeview-sdk-{tag}.tar.gz"));
    }
    Ok(format!(
        "{GITHUB_RELEASES_BASE}/{tag}/nativeview-sdk-{tag}.tar.gz"
    ))
}

pub(crate) fn run_sdk_install(
    version: &str,
    archive: Option<&Path>,
    url: Option<&str>,
    sha256: Option<&str>,
    allow_unverified: bool,
    force: bool,
) -> Result<(), String> {
    let tag = normalize_version_tag(version);
    let dest = default_sdk_cache_dir(version);
    if dest.join(SDK_MANIFEST_FILENAME).is_file() && !force {
        println!("NativeView SDK {tag} is already installed at {}", dest.display());
        return verify_sdk_dir(&dest);
    }

    let cdn_env = std::env::var(ENV_SDK_CDN_URL).ok();
    let source = resolve_sdk_download_source(&tag, archive, url, cdn_env.as_deref())?;
    println!("==> Installing NativeView SDK {tag} into {}...", dest.display());
    fetch_and_extract_verified_with_policy(&source, sha256, allow_unverified, &dest)?;
    verify_sdk_dir(&dest)?;
    println!("Installed NativeView SDK {tag} at {}", dest.display());
    Ok(())
}

pub(crate) fn run_sdk_path(version: &str, sdk_root: Option<&Path>) -> Result<(), String> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if let Some(explicit) = sdk_root {
        let abs = absolutize_path_from(explicit, &cwd);
        println!("{}", abs.display());
        return Ok(());
    }
    if let Ok(env_val) = std::env::var("NV_SDK_ROOT")
        && !env_val.trim().is_empty()
    {
        println!("{}", absolutize_path_from(Path::new(env_val.trim()), &cwd).display());
        return Ok(());
    }
    println!("{}", default_sdk_cache_dir(version).display());
    Ok(())
}

pub(crate) fn run_sdk_verify(sdk_root: Option<&Path>, version: &str) -> Result<(), String> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let dir = if let Some(explicit) = sdk_root {
        absolutize_path_from(explicit, &cwd)
    } else if let Ok(env_val) = std::env::var("NV_SDK_ROOT")
        && !env_val.trim().is_empty()
    {
        absolutize_path_from(Path::new(env_val.trim()), &cwd)
    } else {
        default_sdk_cache_dir(version)
    };
    verify_sdk_dir(&dir)?;
    println!("OK: verified NativeView SDK at {}", dir.display());
    Ok(())
}

pub(crate) fn verify_sdk_dir(dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!(
            "SDK directory does not exist: '{}' (run `nv sdk install`)",
            dir.display()
        ));
    }
    if !is_nv_sdk_root(dir) {
        return Err(format!(
            "'{}' is not a valid NV SDK root (missing `{SDK_MANIFEST_FILENAME}` or `hosts/` + `packages/core/abi`)",
            dir.display()
        ));
    }
    let Some(manifest) = SdkManifest::load_from_dir(dir)? else {
        // Local monorepo checkout.
        return Ok(());
    };
    if manifest.prebuilt_codegen {
        let abi_hdr = dir.join("packages/core/host-cxx/include/nv/generated/nv_abi.generated.h");
        if !abi_hdr.is_file() {
            return Err(format!(
                "SDK v{} declares prebuilt_codegen=true but '{}' is missing",
                manifest.version,
                abi_hdr.display()
            ));
        }
    }
    if let Some(rel_manifest) = manifest.generated_files_manifest.as_deref() {
        let safe_manifest = validate_relative_sdk_path(rel_manifest).map_err(|e| {
            format!("invalid generated_files_manifest '{rel_manifest}' in {SDK_MANIFEST_FILENAME}: {e}")
        })?;
        let sums_path = dir.join(&safe_manifest);
        let canon_root = fs::canonicalize(dir)
            .map_err(|e| format!("failed to canonicalize SDK dir '{}': {e}", dir.display()))?;
        if sums_path.is_file() {
            let canon_sums = fs::canonicalize(&sums_path)
                .map_err(|e| format!("failed to canonicalize '{}': {e}", sums_path.display()))?;
            if !canon_sums.starts_with(&canon_root) {
                return Err(format!(
                    "generated_files_manifest '{rel_manifest}' resolves outside SDK root '{}'",
                    dir.display()
                ));
            }
            let text = fs::read_to_string(&sums_path)
                .map_err(|e| format!("failed to read '{}': {e}", sums_path.display()))?;
            for (idx, line) in text.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                let mut parts = trimmed.splitn(2, char::is_whitespace);
                let expected = parts.next().unwrap_or_default().trim();
                let rel_file = parts
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .trim_start_matches('*');
                if expected.len() != 64
                    || !expected.bytes().all(|b| b.is_ascii_hexdigit())
                    || rel_file.is_empty()
                {
                    return Err(format!(
                        "malformed checksum line {} in '{}'",
                        idx + 1,
                        sums_path.display()
                    ));
                }
                let safe_file = validate_relative_sdk_path(rel_file).map_err(|e| {
                    format!(
                        "unsafe path '{rel_file}' on line {} of '{}': {e}",
                        idx + 1,
                        sums_path.display()
                    )
                })?;
                let file_path = dir.join(&safe_file);
                if !file_path.is_file() {
                    return Err(format!(
                        "missing generated file '{}' listed in '{}'",
                        rel_file,
                        sums_path.display()
                    ));
                }
                let canon_file = fs::canonicalize(&file_path)
                    .map_err(|e| format!("failed to canonicalize '{}': {e}", file_path.display()))?;
                if !canon_file.starts_with(&canon_root) {
                    return Err(format!(
                        "generated file '{rel_file}' resolves outside SDK root '{}'",
                        dir.display()
                    ));
                }
                let actual = sha256_file_hex(&file_path)?;
                if !actual.eq_ignore_ascii_case(expected) {
                    return Err(format!(
                        "SHA-256 mismatch for '{}': expected {expected}, got {actual}",
                        rel_file
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(1);

    fn mk_tmp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nv-sdk-verify-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn verify_sdk_dir_rejects_traversal_in_manifest_and_sums() {
        let tmp = mk_tmp("traversal");
        let sdk = tmp.join("sdk");
        fs::create_dir_all(&sdk).unwrap();
        fs::write(tmp.join("outside.txt"), "secret").unwrap();
        let outside_sha = sha256_file_hex(&tmp.join("outside.txt")).unwrap();

        // 1. Traversal in `generated_files_manifest`.
        fs::write(
            sdk.join(SDK_MANIFEST_FILENAME),
            r#"{"schema_version":1,"version":"0.1.0","generated_files_manifest":"../outside.txt"}"#,
        )
        .unwrap();
        let err = verify_sdk_dir(&sdk).expect_err("must reject traversal in generated_files_manifest");
        assert!(err.contains(".."), "unexpected error: {err}");

        // 2. Traversal in `generated-files.sha256` entry.
        fs::write(
            sdk.join(SDK_MANIFEST_FILENAME),
            r#"{"schema_version":1,"version":"0.1.0","generated_files_manifest":"generated-files.sha256"}"#,
        )
        .unwrap();
        fs::write(
            sdk.join("generated-files.sha256"),
            format!("{outside_sha}  ../outside.txt\n"),
        )
        .unwrap();
        let err = verify_sdk_dir(&sdk).expect_err("must reject traversal in generated-files.sha256");
        assert!(err.contains(".."), "unexpected error: {err}");

        // 3. Absolute path in `generated-files.sha256`.
        fs::write(
            sdk.join("generated-files.sha256"),
            format!("{outside_sha}  /etc/hosts\n"),
        )
        .unwrap();
        let err = verify_sdk_dir(&sdk).expect_err("must reject absolute path in generated-files.sha256");
        assert!(err.contains("absolute"), "unexpected error: {err}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn resolve_sdk_download_source_prefers_archive_then_url_then_cdn_then_github() {
        let local = Path::new("/tmp/local-sdk.tar.gz");
        assert_eq!(
            resolve_sdk_download_source(
                "v0.1.0",
                Some(local),
                Some("https://explicit.example.test/sdk.tar.gz"),
                Some("https://cdn.example.test/sdk")
            )
            .unwrap(),
            "/tmp/local-sdk.tar.gz"
        );
        assert_eq!(
            resolve_sdk_download_source(
                "v0.1.0",
                None,
                Some("https://explicit.example.test/sdk.tar.gz"),
                Some("https://cdn.example.test/sdk")
            )
            .unwrap(),
            "https://explicit.example.test/sdk.tar.gz"
        );
        assert_eq!(
            resolve_sdk_download_source(
                "v0.1.0",
                None,
                None,
                Some("https://cdn.example.test/sdk///")
            )
            .unwrap(),
            "https://cdn.example.test/sdk/nativeview-sdk-v0.1.0.tar.gz"
        );
        assert_eq!(
            resolve_sdk_download_source(
                "v0.1.0",
                None,
                None,
                Some("http://localhost:8080/sdk")
            )
            .unwrap(),
            "http://localhost:8080/sdk/nativeview-sdk-v0.1.0.tar.gz"
        );
        assert_eq!(
            resolve_sdk_download_source("v0.1.0", None, None, Some("   ")).unwrap(),
            "https://github.com/nativeview/nativeview/releases/download/v0.1.0/nativeview-sdk-v0.1.0.tar.gz"
        );
        assert_eq!(
            resolve_sdk_download_source("v0.1.0", None, None, None).unwrap(),
            "https://github.com/nativeview/nativeview/releases/download/v0.1.0/nativeview-sdk-v0.1.0.tar.gz"
        );

        let err_noscheme = resolve_sdk_download_source("v0.1.0", None, None, Some("cdn.example.test/sdk"))
            .expect_err("must reject NV_SDK_CDN_URL without scheme");
        assert!(err_noscheme.contains("NV_SDK_CDN_URL"), "{err_noscheme}");
        let err_file = resolve_sdk_download_source("v0.1.0", None, None, Some("file:///tmp/sdk"))
            .expect_err("must reject file:// NV_SDK_CDN_URL");
        assert!(err_file.contains("https://"), "{err_file}");
    }
}
