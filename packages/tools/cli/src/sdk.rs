//! `nv sdk install|path|verify` — manage the read-only cached NativeView SDK (`sdk-manifest.json`).

use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;

use crate::cargo_env::sdk::{
    default_sdk_cache_dir, fetch_and_extract_verified, normalize_version_tag, sha256_file_hex,
    SdkManifest, CLI_VERSION, SDK_MANIFEST_FILENAME,
};
use crate::cargo_env::{absolutize_path_from, is_nv_sdk_root};

const GITHUB_RELEASES_BASE: &str = "https://github.com/nativeview/nativeview/releases/download";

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
        /// Optional explicit download URL (defaults to GitHub Releases `nativeview-sdk-v<ver>.tar.gz`).
        #[arg(long)]
        url: Option<String>,
        /// Expected SHA-256 hex digest for verification.
        #[arg(long)]
        sha256: Option<String>,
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
            force,
        } => run_sdk_install(&version, archive.as_deref(), url.as_deref(), sha256.as_deref(), force),
        SdkAction::Path { version, sdk_root } => run_sdk_path(&version, sdk_root.as_deref()),
        SdkAction::Verify { sdk_root, version } => run_sdk_verify(sdk_root.as_deref(), &version),
    };
    if let Err(err) = res {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

pub(crate) fn run_sdk_install(
    version: &str,
    archive: Option<&Path>,
    url: Option<&str>,
    sha256: Option<&str>,
    force: bool,
) -> Result<(), String> {
    let tag = normalize_version_tag(version);
    let dest = default_sdk_cache_dir(version);
    if dest.join(SDK_MANIFEST_FILENAME).is_file() && !force {
        println!("NativeView SDK {tag} is already installed at {}", dest.display());
        return verify_sdk_dir(&dest);
    }

    let source = if let Some(path) = archive {
        path.display().to_string()
    } else if let Some(custom_url) = url {
        custom_url.to_owned()
    } else {
        format!("{GITHUB_RELEASES_BASE}/{tag}/nativeview-sdk-{tag}.tar.gz")
    };
    println!("==> Installing NativeView SDK {tag} into {}...", dest.display());
    fetch_and_extract_verified(&source, sha256, &dest)?;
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
        let sums_path = dir.join(rel_manifest);
        if sums_path.is_file() {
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
                if expected.len() != 64 || rel_file.is_empty() {
                    return Err(format!(
                        "malformed checksum line {} in '{}'",
                        idx + 1,
                        sums_path.display()
                    ));
                }
                let file_path = dir.join(rel_file);
                if !file_path.is_file() {
                    return Err(format!(
                        "missing generated file '{}' listed in '{}'",
                        rel_file,
                        sums_path.display()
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
