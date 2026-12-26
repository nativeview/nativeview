//! Real Mach-O macOS `.app` bundle packager (zero bash wrappers).
//!
//! Layout emitted under `<out_dir>/<Executable>.app`:
//! - `Contents/MacOS/<Executable>`          (real Mach-O shell binary, chmod 0755)
//! - `Contents/Frameworks/libnv_app.dylib` (app cdylib with `@rpath/libnv_app.dylib` install_name)
//! - `Contents/Info.plist`                  (generated from `nativeview.toml`, linted via `plutil -lint`)
//! - `Contents/embedded.provisionprofile`   (optional, copied when provisioning profile is configured)
//!
//! Signed bottom-up via `crate::build::signing::apple` (ad-hoc by default, or real certificate
//! signing with `--options runtime` / `--timestamp` + optional notarization/stapling) and verified
//! with `codesign --verify --deep --strict`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use nativeview_abi::xxh64;
use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};

use super::ios_device::apply_plist_build_number;
use crate::build::artwork::Artwork;
use crate::build::host_cache::HostShell;
use crate::build::signing::apple::{
    apple_signing_stamp_bytes, resolve_apple_signing, sign_apple_bundle_with_config, ApplePlatform,
    ResolvedAppleMode, ResolvedAppleSigning,
};
use crate::build::signing::{OsEnv, SigningCliArgs, SigningOutcome};

const DEV_BUNDLE_STAMP_SEED: u64 = 0x4E56_4544_4556_4231;

/// Resolved paths inside a packaged macOS `.app` bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MacosBundleOutput {
    pub app_bundle: PathBuf,
    pub executable_path: PathBuf,
    pub dylib_path: Option<PathBuf>,
    pub runtime_lib_paths: Vec<PathBuf>,
    pub plist_path: PathBuf,
    pub bundle_id: String,
}

/// Returns `true` when `nv run` on macOS should exec `Contents/MacOS/<Executable>` directly
/// (forwarding stdio, cwd, exit codes, and SIGINT) instead of launching via `open -W -n`.
pub(crate) fn should_direct_exec_macos(direct: bool, shell_args: &[String]) -> bool {
    direct
        || shell_args.iter().any(|a| {
            a == "--screenshot" || a.starts_with("--screenshot=") || a == "--help" || a == "-h"
        })
}

/// Computes the macOS `CFBundleIdentifier` (`<id>` for `--shell macos`, `<id>.skia` for `--shell skia`).
pub(crate) fn macos_bundle_id(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    shell: HostShell,
) -> String {
    let base = manifest.resolved_id(info);
    if shell == HostShell::Skia {
        format!("{base}.skia")
    } else {
        base
    }
}

pub(crate) fn run_checked(program: &str, args: &[String]) -> Result<(), String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run `{program}`: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let detail = if !stderr.trim().is_empty() { stderr.trim() } else { stdout.trim() };
        return Err(if detail.is_empty() {
            format!("`{program} {}` failed with {}", args.join(" "), out.status)
        } else {
            format!("`{program} {}` failed with {}: {detail}", args.join(" "), out.status)
        });
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let perms = fs::Permissions::from_mode(mode);
    fs::set_permissions(path, perms)
        .map_err(|e| format!("failed to chmod '{}' to {mode:o}: {e}", path.display()))
}

#[cfg(not(unix))]
pub(crate) fn set_mode(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}

/// Signs an Apple `.app` bundle bottom-up using `signing` (ad-hoc by default, or certificate
/// signing + hardened runtime + timestamp + provisioning profile + optional notarization) and
/// verifies with `codesign --verify --deep --strict`.
pub(crate) fn sign_apple_bundle(
    out_dir: &Path,
    app_bundle: &Path,
    executable: &str,
    bundle_id: &str,
    dylib_path: Option<&Path>,
    entitlements_xml: Option<&str>,
    signing: &ResolvedAppleSigning,
) -> Result<SigningOutcome, String> {
    sign_apple_bundle_with_config(
        out_dir,
        app_bundle,
        executable,
        bundle_id,
        dylib_path,
        entitlements_xml,
        signing,
    )
}

/// Inputs for packaging a signed macOS `.app` bundle.
pub(crate) struct MacosBundleSpec<'a> {
    pub out_dir: &'a Path,
    pub manifest_dir: &'a Path,
    pub manifest: &'a NvManifest,
    pub info: &'a ManifestAppInfo,
    pub shell: HostShell,
    pub shell_binary: &'a Path,
    pub app_dylib: Option<&'a Path>,
    /// Additional runtime shared libraries (e.g. `libnativeview_updater.dylib`) copied into
    /// `Contents/Frameworks/` with `@rpath/<name>` install_name and signed bottom-up.
    pub runtime_libs: &'a [PathBuf],
    /// Enabled native host modules embedded into `Contents/Resources/nv_updater_config.json`.
    pub host_modules: &'a [String],
    pub build_number: Option<&'a str>,
    pub strip_symbols: bool,
    pub signing: &'a ResolvedAppleSigning,
    /// When `true`, emits `NvAutoInstallFromDMG = true` in `Contents/Info.plist`.
    pub auto_install_from_dmg: bool,
    /// When `true`, skips `.app`-level notarization (used when notarizing a wrapping `.dmg` instead).
    pub skip_notarize: bool,
}

/// Packages `shell_binary` and `app_dylib` into a real signed Mach-O `<Executable>.app` bundle.
pub(crate) fn package_macos_app_bundle(spec: &MacosBundleSpec<'_>) -> Result<MacosBundleOutput, String> {
    package_macos_app_bundle_inner(spec, &mut Artwork::new(spec.manifest_dir))
}

/// Computes a deterministic 16-hex cache stamp for a dev macOS `.app` bundle from `shell_binary`
/// size/mtime, `executable`, `bundle_id`, `Info.plist`, optional entitlements plist, and optional
/// Apple signing state (identity + provisioning profile / entitlements file hash).
pub(crate) fn compute_dev_bundle_stamp(
    executable: &str,
    bundle_id: &str,
    shell_binary: &Path,
    plist_xml: &str,
    ent_xml: Option<&str>,
    signing_stamp: Option<&[u8]>,
) -> Result<String, String> {
    let meta = fs::metadata(shell_binary).map_err(|e| {
        format!("failed to stat shell binary '{}': {e}", shell_binary.display())
    })?;
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());
    let mut buf = Vec::with_capacity(
        64 + executable.len()
            + bundle_id.len()
            + plist_xml.len()
            + ent_xml.map_or(0, str::len)
            + signing_stamp.map_or(0, <[u8]>::len),
    );
    buf.extend_from_slice(&meta.len().to_le_bytes());
    buf.extend_from_slice(&mtime_nanos.to_le_bytes());
    buf.extend_from_slice(&(executable.len() as u64).to_le_bytes());
    buf.extend_from_slice(executable.as_bytes());
    buf.extend_from_slice(&(bundle_id.len() as u64).to_le_bytes());
    buf.extend_from_slice(bundle_id.as_bytes());
    buf.extend_from_slice(&(plist_xml.len() as u64).to_le_bytes());
    buf.extend_from_slice(plist_xml.as_bytes());
    if let Some(ent) = ent_xml {
        buf.push(1);
        buf.extend_from_slice(&(ent.len() as u64).to_le_bytes());
        buf.extend_from_slice(ent.as_bytes());
    } else {
        buf.push(0);
    }
    if let Some(sig) = signing_stamp {
        buf.push(1);
        buf.extend_from_slice(&(sig.len() as u64).to_le_bytes());
        buf.extend_from_slice(sig);
    } else {
        buf.push(0);
    }
    Ok(format!("{:016x}", xxh64(&buf, DEV_BUNDLE_STAMP_SEED)))
}

/// Packages or reuses a cached dev-only macOS `.app` bundle (without copying `libnv_app.dylib`,
/// since `nv dev --skia` always passes `--dylib <live_target_dylib>`).
/// Returns `(executable_path, reused_from_cache)`.
pub(crate) fn package_or_reuse_macos_dev_bundle(
    out_dir: &Path,
    manifest_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    shell: HostShell,
    shell_binary: &Path,
) -> Result<(PathBuf, bool), String> {
    let signing = resolve_apple_signing(
        manifest,
        &SigningCliArgs::default(),
        None,
        ApplePlatform::Macos,
        false,
        manifest_dir,
        &OsEnv,
    )
    .unwrap_or_else(|_| ResolvedAppleSigning {
        platform: ApplePlatform::Macos,
        mode: ResolvedAppleMode::Adhoc,
        team_id: manifest.apple.team_id.clone(),
        provisioning_profile: None,
        entitlements_file: None,
        notarize: None,
    });
    let executable = manifest.resolved_executable(info);
    let bundle_id = macos_bundle_id(manifest, info, shell);
    let plist_xml = manifest.emit_macos_info_plist(info, Some(&bundle_id));
    let ent_xml = manifest.emit_apple_entitlements_plist_with_team(signing.team_id.as_deref());
    let mut signing_bytes = apple_signing_stamp_bytes(&signing)?;
    let mut artwork = Artwork::new(manifest_dir);
    artwork.append_stamp(&manifest.app, &mut signing_bytes)?;
    let stamp = compute_dev_bundle_stamp(
        &executable,
        &bundle_id,
        shell_binary,
        &plist_xml,
        ent_xml.as_deref(),
        Some(&signing_bytes),
    )?;

    let app_bundle = out_dir.join(format!("{executable}.app"));
    let executable_path = app_bundle.join("Contents").join("MacOS").join(&executable);
    let plist_path = app_bundle.join("Contents").join("Info.plist");
    let stamp_path = out_dir.join(".bundle-stamp");
    if executable_path.is_file()
        && plist_path.is_file()
        && (manifest.app.icon.is_none()
            || app_bundle.join("Contents/Resources").join(nativeview_cli::manifest::MACOS_ICON_FILE).is_file())
        && fs::read_to_string(&stamp_path)
            .ok()
            .is_some_and(|cached| cached.trim() == stamp)
    {
        return Ok((executable_path, true));
    }

    // A rebuild replaces the bundle in place. If artwork compilation or signing
    // fails, the previous stamp must not validate the partially staged app.
    if let Err(e) = fs::remove_file(&stamp_path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(format!("failed to invalidate '{}': {e}", stamp_path.display()));
    }
    let bundle = package_macos_app_bundle_inner(&MacosBundleSpec {
        out_dir,
        manifest_dir,
        manifest,
        info,
        shell,
        shell_binary,
        app_dylib: None,
        runtime_libs: &[],
        host_modules: &[],
        build_number: None,
        strip_symbols: false,
        signing: &signing,
        auto_install_from_dmg: false,
        skip_notarize: false,
    }, &mut artwork)?;
    fs::write(&stamp_path, format!("{stamp}\n"))
        .map_err(|e| format!("failed to write '{}': {e}", stamp_path.display()))?;
    Ok((bundle.executable_path, false))
}

fn package_macos_app_bundle_inner(
    spec: &MacosBundleSpec<'_>,
    artwork: &mut Artwork<'_>,
) -> Result<MacosBundleOutput, String> {
    let MacosBundleSpec {
        out_dir,
        manifest_dir,
        manifest,
        info,
        shell,
        shell_binary,
        app_dylib,
        runtime_libs,
        host_modules,
        build_number,
        strip_symbols,
        signing,
        auto_install_from_dmg,
        skip_notarize,
    } = *spec;
    let executable = manifest.resolved_executable(info);
    let bundle_id = macos_bundle_id(manifest, info, shell);
    let app_bundle = out_dir.join(format!("{executable}.app"));
    let contents_dir = app_bundle.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    let frameworks_dir = contents_dir.join("Frameworks");

    if app_bundle.exists() {
        fs::remove_dir_all(&app_bundle).map_err(|e| {
            format!("failed to clean previous bundle '{}': {e}", app_bundle.display())
        })?;
    }
    fs::create_dir_all(&macos_dir)
        .map_err(|e| format!("failed to create '{}': {e}", macos_dir.display()))?;
    if app_dylib.is_some() || !runtime_libs.is_empty() {
        fs::create_dir_all(&frameworks_dir)
            .map_err(|e| format!("failed to create '{}': {e}", frameworks_dir.display()))?;
    }

    // 1. Copy real Mach-O host binary to Contents/MacOS/<Executable>.
    let executable_path = macos_dir.join(&executable);
    fs::copy(shell_binary, &executable_path).map_err(|e| {
        format!(
            "failed to copy shell binary '{}' -> '{}': {e}",
            shell_binary.display(),
            executable_path.display()
        )
    })?;
    set_mode(&executable_path, 0o755)?;

    // 2. Optionally copy app cdylib to Contents/Frameworks/libnv_app.dylib (omitted for `nv dev`
    //    bundles and statically linked release builds).
    let dylib_path = if let Some(src_dylib) = app_dylib {
        let dest = frameworks_dir.join("libnv_app.dylib");
        fs::copy(src_dylib, &dest).map_err(|e| {
            format!(
                "failed to copy app dylib '{}' -> '{}': {e}",
                src_dylib.display(),
                dest.display()
            )
        })?;
        set_mode(&dest, 0o755)?;
        if cfg!(target_os = "macos") && crate::build::package::macos_universal::is_macho_binary(&dest) {
            run_checked(
                "install_name_tool",
                &[
                    "-id".to_owned(),
                    "@rpath/libnv_app.dylib".to_owned(),
                    dest.display().to_string(),
                ],
            )?;
        }
        Some(dest)
    } else {
        // Remove any stale loose `libnv_app.dylib` from an earlier dynamic build so host
        // auto-discovery cannot load it over a statically linked executable.
        let stale = out_dir.join("libnv_app.dylib");
        if stale.exists() {
            let _ = fs::remove_file(&stale);
        }
        None
    };

    // 2b. Copy additional runtime shared libraries (e.g. `libnativeview_updater.dylib`) into
    //     `Contents/Frameworks/` with `@rpath/<name>` install_name and ensure the executable
    //     carries `@executable_path/../Frameworks` in `LC_RPATH`.
    let mut runtime_lib_paths = Vec::with_capacity(runtime_libs.len());
    for src_lib in runtime_libs {
        let Some(name) = src_lib.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.eq_ignore_ascii_case("libnv_app.dylib") {
            continue;
        }
        let dest = frameworks_dir.join(name);
        if runtime_lib_paths.contains(&dest) {
            continue;
        }
        fs::copy(src_lib, &dest).map_err(|e| {
            format!(
                "failed to copy runtime library '{}' -> '{}': {e}",
                src_lib.display(),
                dest.display()
            )
        })?;
        set_mode(&dest, 0o755)?;
        if cfg!(target_os = "macos") && crate::build::package::macos_universal::is_macho_binary(&dest) {
            run_checked(
                "install_name_tool",
                &[
                    "-id".to_owned(),
                    format!("@rpath/{name}"),
                    dest.display().to_string(),
                ],
            )?;
        }
        runtime_lib_paths.push(dest);
    }
    if (!runtime_lib_paths.is_empty() || dylib_path.is_some())
        && cfg!(target_os = "macos")
        && crate::build::package::macos_universal::is_macho_binary(&executable_path)
    {
        ensure_macos_frameworks_rpath(&executable_path)?;
    }

    // 3. Emit and lint Contents/Info.plist, then stage app artwork.
    let plist_path = contents_dir.join("Info.plist");
    let plist_xml = apply_plist_build_number(
        &manifest.emit_macos_info_plist_with_dmg_install(
            info,
            Some(&bundle_id),
            auto_install_from_dmg,
        ),
        build_number,
    );
    fs::write(&plist_path, plist_xml)
        .map_err(|e| format!("failed to write '{}': {e}", plist_path.display()))?;
    run_checked("plutil", &["-lint".to_owned(), plist_path.display().to_string()])?;

    let resources_dir = contents_dir.join("Resources");
    super::assets::stage_macos_resources(artwork, &manifest.app, &resources_dir)?;
    crate::build::assets_stage::stage_assets(&crate::build::assets_stage::AssetStageSpec {
        manifest_dir,
        bundle_root: &resources_dir,
        cdn_out_dir: out_dir,
        assets: &manifest.assets,
        bundle_is_assets_dir: false,
    })?;
    let arch = crate::build::package::macos::macos_arch_label(Some(&executable_path));
    crate::build::package::updater_config::stage_updater_config_if_needed(
        manifest,
        info,
        Some("macos"),
        Some(arch),
        host_modules,
        &resources_dir,
    )?;

    // 4. Strip non-global symbols on release builds before code signing so `__LINKEDIT` shrinks
    //    while external symbols (`nv_get_interface`, ObjC metadata) stay intact.
    if strip_symbols && cfg!(target_os = "macos") {
        run_checked("strip", &["-x".to_owned(), executable_path.display().to_string()])?;
        if let Some(dylib) = dylib_path.as_deref() {
            run_checked("strip", &["-x".to_owned(), dylib.display().to_string()])?;
        }
        for rt_lib in &runtime_lib_paths {
            if crate::build::package::macos_universal::is_macho_binary(rt_lib) {
                run_checked("strip", &["-x".to_owned(), rt_lib.display().to_string()])?;
            }
        }
    }

    // 5. Sign bottom-up (nested frameworks/dylibs first, then `.app`), verify, and optionally notarize.
    let ent_xml = manifest.emit_apple_entitlements_plist_with_team(signing.team_id.as_deref());
    let mut bundle_signing = signing.clone();
    if skip_notarize {
        bundle_signing.notarize = None;
    }
    let outcome = sign_apple_bundle(
        out_dir,
        &app_bundle,
        &executable,
        &bundle_id,
        dylib_path.as_deref(),
        ent_xml.as_deref(),
        &bundle_signing,
    )?;
    for note in &outcome.notes {
        println!("==> Apple signing: {note}");
    }

    Ok(MacosBundleOutput {
        app_bundle,
        executable_path,
        dylib_path,
        runtime_lib_paths,
        plist_path,
        bundle_id,
    })
}

fn ensure_macos_frameworks_rpath(executable_path: &Path) -> Result<(), String> {
    let exe_str = executable_path.display().to_string();
    let out = Command::new("otool")
        .args(["-l", &exe_str])
        .output()
        .map_err(|e| format!("failed to run `otool -l`: {e}"))?;
    if !out.status.success() {
        return Ok(());
    }
    if String::from_utf8_lossy(&out.stdout).contains("@executable_path/../Frameworks") {
        return Ok(());
    }
    let add = Command::new("install_name_tool")
        .args(["-add_rpath", "@executable_path/../Frameworks", &exe_str])
        .output()
        .map_err(|e| format!("failed to run `install_name_tool`: {e}"))?;
    if add.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&add.stderr);
    // If the binary lacks Mach-O headerpad (e.g. a prebuilt system binary with zero @rpath
    // dependencies), only fail when the executable actually links `@rpath/` libraries.
    if stderr.contains("larger updated load commands do not fit") {
        let deps = Command::new("otool").args(["-L", &exe_str]).output().ok();
        let needs_rpath = deps.is_some_and(|d| {
            d.status.success() && String::from_utf8_lossy(&d.stdout).contains("@rpath/")
        });
        if !needs_rpath {
            return Ok(());
        }
    }
    Err(format!(
        "`install_name_tool -add_rpath @executable_path/../Frameworks {exe_str}` failed with {}: {}",
        add.status,
        stderr.trim()
    ))
}

/// Launches a packaged macOS `.app` bundle either directly (`Contents/MacOS/<Executable>`) or via
/// `open -W -n`.
pub(crate) fn launch_macos_app(
    app_bundle: &Path,
    executable: &Path,
    direct_exec: bool,
    shell_args: &[String],
) -> Result<(), String> {
    if direct_exec {
        println!("==> Running {} directly...", executable.display());
        let status = Command::new(executable)
            .args(shell_args)
            .status()
            .map_err(|e| format!("failed to spawn '{}': {e}", executable.display()))?;
        if !status.success() {
            return Err(format!("app exited with {status}"));
        }
    } else {
        let mut cmd = Command::new("open");
        cmd.args(["-W", "-n"]).arg(app_bundle);
        if !shell_args.is_empty() {
            cmd.arg("--args").args(shell_args);
        }
        println!("==> Launching {}...", app_bundle.display());
        let status = cmd.status().map_err(|e| format!("failed to spawn `open`: {e}"))?;
        if !status.success() {
            return Err(format!("app exited with {status}"));
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn release_macos_bundle_strips_local_symbols_preserving_nv_get_interface() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("stub.c");
        let bin = dir.path().join("nv_macos_shell");
        fs::write(
            &src,
            "static int local_helper_symbol(int x) { return x + 41; }\n\
             void *nv_get_interface(unsigned id) { return (void *)(long)(id + local_helper_symbol(1)); }\n\
             int main(void) { return nv_get_interface(0) != 0 ? 0 : 1; }\n",
        )
        .unwrap();
        let compile = Command::new("/usr/bin/clang")
            .args([
                "-g",
                "-O0",
                "-Wl,-dead_strip",
                "-Wl,-u,_nv_get_interface",
                "-o",
                bin.to_str().unwrap(),
                src.to_str().unwrap(),
            ])
            .status()
            .expect("invoke clang");
        assert!(compile.success(), "clang failed to compile test Mach-O");

        let unstripped_nm = Command::new("nm").arg(&bin).output().expect("nm unstripped");
        assert!(
            String::from_utf8_lossy(&unstripped_nm.stdout).contains("_local_helper_symbol"),
            "pre-strip binary should contain local symbol"
        );

        let manifest = NvManifest::parse_toml("[app]\nname = \"StripCheck\"\n").unwrap();
        let info = ManifestAppInfo::new("strip-check", "0.1.0", "strip_check");
        let signing = ResolvedAppleSigning {
            platform: ApplePlatform::Macos,
            mode: ResolvedAppleMode::Adhoc,
            team_id: None,
            provisioning_profile: None,
            entitlements_file: None,
            notarize: None,
        };
        let out_dir = dir.path().join("out");
        let bundle = package_macos_app_bundle(&MacosBundleSpec {
            out_dir: &out_dir,
            manifest_dir: dir.path(),
            manifest: &manifest,
            info: &info,
            shell: HostShell::Macos,
            shell_binary: &bin,
            app_dylib: None,
            runtime_libs: &[],
            host_modules: &[],
            build_number: None,
            strip_symbols: true,
            signing: &signing,
            auto_install_from_dmg: false,
            skip_notarize: false,
        })
        .expect("package stripped macos .app bundle");

        let stripped_nm =
            Command::new("nm").arg(&bundle.executable_path).output().expect("nm stripped");
        let syms = String::from_utf8_lossy(&stripped_nm.stdout);
        assert!(
            !syms.contains("_local_helper_symbol"),
            "strip -x must remove local symbols; got:\n{syms}"
        );
        assert!(
            syms.contains(" T _nv_get_interface"),
            "strip -x must preserve exported _nv_get_interface; got:\n{syms}"
        );
        assert!(
            bundle.dylib_path.is_none()
                && !bundle.app_bundle.join("Contents/Frameworks").exists(),
            "static release bundle must omit Contents/Frameworks"
        );
    }
}
