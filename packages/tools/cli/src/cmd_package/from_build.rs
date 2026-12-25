//! `--from-build` lightweight packaging path for `nv package` (packages prebuilt artifacts
//! without invoking Cargo/CMake or requiring an NV SDK checkout).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest, WindowsArch};

use crate::args_release::PackageArgs;
use crate::build::apple::ios_device::validate_build_number;
use crate::build::host_cache::HostShell;
use crate::build::package::ios::{
    format_ios_package_plan, ios_sim_zip_path, package_ios_sim_zip_pure_rust,
    record_ios_package_manifest, IosManifestInputs,
};
use crate::build::package::linux::{
    format_linux_package_plan, package_linux_app, LinuxPackageSpec,
};
use crate::build::package::macos::{
    format_macos_package_plan, package_macos, resolve_macos_formats,
    resolve_macos_pkg_signing_identity, MacosPackageSpec,
};
use crate::build::package::web::{format_web_package_plan, package_web_app, WebPackageSpec};
use crate::build::package::windows::{
    format_windows_package_plan, package_windows_app, WindowsPackageSpec,
};
use crate::build::package::{PackageFormat, PackageManifest};
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform};
use crate::build::signing::linux::resolve_linux_signing;
use crate::build::signing::windows::resolve_windows_signing;
use crate::build::signing::OsEnv;
use crate::build::target::BuildTarget;
use crate::build::web_bundle::BuiltWebBundle;
use crate::cargo_env::absolutize_path_from;

use super::{format_packaged_summary, resolve_linux_formats, resolve_windows_formats};

/// Loads `NvManifest` + `ManifestAppInfo` directly from an app directory without invoking
/// `cargo metadata` (used by `--from-build` so CI packaging runners need zero Rust toolchain).
fn load_lightweight_manifest_info(
    app_dir: &Path,
) -> Result<(PathBuf, NvManifest, ManifestAppInfo), String> {
    let manifest_dir = if app_dir.is_file() {
        app_dir.parent().unwrap_or(app_dir).to_path_buf()
    } else {
        app_dir.to_path_buf()
    };
    let manifest = NvManifest::load_for_dir(&manifest_dir).map_err(|e| e.to_string())?;
    let mut pkg_name = manifest_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("app")
        .to_owned();
    let mut pkg_version = "0.1.0".to_owned();

    let cargo_toml = manifest_dir.join("Cargo.toml");
    if cargo_toml.is_file()
        && let Ok(text) = fs::read_to_string(&cargo_toml)
        && let Ok(doc) = text.parse::<toml::Value>()
        && let Some(pkg) = doc.get("package").and_then(toml::Value::as_table)
    {
        if let Some(name) = pkg.get("name").and_then(toml::Value::as_str) {
            pkg_name = name.to_owned();
        }
        if let Some(ver) = pkg.get("version").and_then(toml::Value::as_str) {
            pkg_version = ver.to_owned();
        }
    }
    let lib_name = pkg_name.replace('-', "_");
    let info = ManifestAppInfo {
        package_name: pkg_name,
        lib_name,
        package_version: pkg_version,
    };
    Ok((manifest_dir, manifest, info))
}

fn find_prebuilt_binary(from_build: &Path, executable: &str, windows: bool) -> Result<PathBuf, String> {
    if from_build.is_file() {
        return Ok(from_build.to_path_buf());
    }
    if !from_build.is_dir() {
        return Err(format!("--from-build path does not exist: '{}'", from_build.display()));
    }
    let direct_names: Vec<String> = if windows {
        vec![format!("{executable}.exe"), executable.to_owned()]
    } else {
        vec![executable.to_owned()]
    };
    for name in &direct_names {
        let candidate = from_build.join(name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    let app_candidate = from_build
        .join(format!("{executable}.app"))
        .join("Contents/MacOS")
        .join(executable);
    if app_candidate.is_file() {
        return Ok(app_candidate);
    }
    let mut files: Vec<PathBuf> = fs::read_dir(from_build)
        .map_err(|e| format!("failed to read '{}': {e}", from_build.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && !p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    n.ends_with(".json")
                        || n.ends_with(".xml")
                        || n.ends_with(".dylib")
                        || n.ends_with(".so")
                        || n.ends_with(".dll")
                        || n.ends_with(".txt")
                        || n.ends_with(".sig")
                })
        })
        .collect();
    files.sort();
    files.into_iter().next().ok_or_else(|| {
        format!(
            "no prebuilt executable found under --from-build '{}' (expected '{}')",
            from_build.display(),
            executable
        )
    })
}

fn find_prebuilt_dylib(from_build: &Path, windows: bool) -> Option<PathBuf> {
    if !from_build.is_dir() {
        return None;
    }
    let ext = if windows { "dll" } else if cfg!(target_os = "macos") { "dylib" } else { "so" };
    let mut matches: Vec<PathBuf> = fs::read_dir(from_build)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some(ext))
        .collect();
    matches.sort();
    matches.into_iter().next()
}

fn find_universal_slices(from_build: &Path, executable: &str) -> Result<Vec<PathBuf>, String> {
    let mut slices = Vec::new();
    for subdir in ["aarch64", "arm64", "x86_64"] {
        let dir = from_build.join(subdir);
        if dir.is_dir()
            && let Ok(bin) = find_prebuilt_binary(&dir, executable, false)
            && !slices.contains(&bin)
        {
            slices.push(bin);
        }
    }
    if slices.len() < 2 {
        return Err(format!(
            "--universal with --from-build requires both arm64/aarch64 and x86_64 binaries under '{}' (found {})",
            from_build.display(),
            slices.len()
        ));
    }
    Ok(slices)
}

pub(super) fn run_from_build_package(
    args: &PackageArgs,
    target: BuildTarget,
    formats: &[PackageFormat],
    from_build: &Path,
    cwd: &Path,
) -> Result<String, String> {
    let app_dir = args
        .app_path
        .as_deref()
        .map(|p| absolutize_path_from(p, cwd))
        .unwrap_or_else(|| cwd.to_path_buf());
    let (manifest_dir, manifest, info) = load_lightweight_manifest_info(&app_dir)?;
    let out_dir = args
        .out
        .as_deref()
        .map(|p| absolutize_path_from(p, cwd))
        .unwrap_or_else(|| manifest_dir.join("dist").join(target.as_str()));
    let channel = manifest.updater.channel.clone();
    let exe = manifest.resolved_executable(&info);
    let release = args.effective_release();

    match target {
        BuildTarget::Macos => {
            let mac_formats =
                resolve_macos_formats(&manifest, (!formats.is_empty()).then_some(formats))?;
            let signing = resolve_apple_signing(
                &manifest, &args.signing, args.team.as_deref(), ApplePlatform::Macos,
                release, &manifest_dir, &OsEnv,
            )?;
            let pkg_id = resolve_macos_pkg_signing_identity(&manifest, &OsEnv);
            let slices = if args.universal {
                Some(find_universal_slices(from_build, &exe)?)
            } else {
                None
            };
            let shell_bin = if let Some(ref s) = slices {
                s[0].clone()
            } else {
                find_prebuilt_binary(from_build, &exe, false)?
            };
            let dylib = find_prebuilt_dylib(from_build, false);
            let build_num = args.build_number.as_deref().map(validate_build_number).transpose()?;
            let spec = MacosPackageSpec {
                out_dir: &out_dir, manifest_dir: &manifest_dir, manifest: &manifest, info: &info,
                shell: HostShell::Macos, shell_binary: &shell_bin,
                universal_inputs: slices.as_deref(), app_dylib: dylib.as_deref(),
                build_number: build_num.as_deref(), strip_symbols: false, formats: &mac_formats,
                signing: &signing, pkg_installer_identity: pkg_id.as_deref(), channel: &channel,
            };
            if args.dry_run {
                return Ok(format_macos_package_plan(&spec));
            }
            let out = package_macos(&spec)?;
            Ok(format_packaged_summary(&out.manifest_path, &out.artifacts))
        }
        BuildTarget::Linux => {
            let lin_formats = resolve_linux_formats(&manifest, formats)?;
            let signing = resolve_linux_signing(&manifest, &args.signing, &manifest_dir, &OsEnv)?;
            let arch = env::consts::ARCH;
            if args.dry_run {
                return format_linux_package_plan(&out_dir, &manifest, &info, arch, &lin_formats, &signing);
            }
            let shell_bin = find_prebuilt_binary(from_build, &exe, false)?;
            let dylib = find_prebuilt_dylib(from_build, false);
            let out = package_linux_app(&LinuxPackageSpec {
                out_dir: &out_dir, manifest_dir: &manifest_dir, manifest: &manifest, info: &info,
                shell_binary: &shell_bin, app_dylib: dylib.as_deref(), extra_files: &[], arch,
                formats: &lin_formats, signing: &signing, include_assets: manifest_dir.join("assets").is_dir(),
            })?;
            let manifest_path = PackageManifest::upsert_and_write(
                &out_dir, &manifest.resolved_name(&info), &manifest.resolved_id(&info),
                &info.package_version, &channel, &out.artifacts,
            )?;
            Ok(format_packaged_summary(&manifest_path, &out.artifacts))
        }
        BuildTarget::Windows => {
            let win_formats = resolve_windows_formats(&manifest, formats)?;
            let signing = resolve_windows_signing(&manifest, &args.signing, &manifest_dir, &OsEnv)?;
            let arch = WindowsArch::from_rust_arch(env::consts::ARCH).unwrap_or(WindowsArch::X64);
            if args.dry_run {
                return format_windows_package_plan(&out_dir, &manifest, &info, arch, &win_formats, &signing);
            }
            let shell_bin = find_prebuilt_binary(from_build, &exe, true)?;
            let dylib = find_prebuilt_dylib(from_build, true);
            let out = package_windows_app(&WindowsPackageSpec {
                out_dir: &out_dir, manifest_dir: &manifest_dir, manifest: &manifest, info: &info,
                shell_binary: &shell_bin, app_dylib: dylib.as_deref(), a11y_dll: None,
                extra_files: &[], arch, formats: &win_formats, signing: &signing,
                include_assets: manifest_dir.join("assets").is_dir(),
            })?;
            let manifest_path = PackageManifest::upsert_and_write(
                &out_dir, &manifest.resolved_name(&info), &manifest.resolved_id(&info),
                &info.package_version, &channel, &out.artifacts,
            )?;
            Ok(format_packaged_summary(&manifest_path, &out.artifacts))
        }
        BuildTarget::Web => {
            if args.dry_run {
                return format_web_package_plan(&out_dir, &manifest, &info, formats);
            }
            let pwa_dir = if from_build.join("pwa").is_dir() {
                from_build.join("pwa")
            } else {
                from_build.to_path_buf()
            };
            let extension_dir = from_build.join("extension");
            let bundle = BuiltWebBundle {
                pwa_dir,
                extension_dir: extension_dir.is_dir().then_some(extension_dir),
            };
            let out = package_web_app(&WebPackageSpec {
                bundle: &bundle, out_dir: &out_dir, manifest: &manifest, info: &info, formats,
            })?;
            let manifest_path = PackageManifest::upsert_and_write(
                &out_dir, &manifest.resolved_name(&info), &manifest.resolved_id(&info),
                &info.package_version, &channel, &out.artifacts,
            )?;
            Ok(format_packaged_summary(&manifest_path, &out.artifacts))
        }
        BuildTarget::IosSim => {
            let bundle_dir = if from_build.extension().and_then(|e| e.to_str()) == Some("app") {
                from_build.to_path_buf()
            } else {
                from_build.join(format!("{exe}.app"))
            };
            if args.dry_run {
                return Ok(format_ios_package_plan(
                    &out_dir, &manifest, &info, None, None, Some(&bundle_dir),
                ));
            }
            let stem = crate::build::package::resolved_artifact_stem(&manifest, &info);
            let zip = ios_sim_zip_path(&out_dir, &stem, &info.package_version);
            package_ios_sim_zip_pure_rust(&bundle_dir, &zip)?;
            let (artifacts, manifest_path) = record_ios_package_manifest(
                &out_dir, &manifest, &info, &channel,
                IosManifestInputs { sim_zip_path: Some(&zip), ..IosManifestInputs::default() },
            )?;
            Ok(format_packaged_summary(&manifest_path, &artifacts))
        }
        other => Err(format!(
            "--from-build is not supported for target '{}' (supported: macos, linux, windows, web, ios-sim)",
            other.as_str()
        )),
    }
}
