//! Universal Linux application packaging: freedesktop `AppDir` + `.AppImage` (`appimagetool`),
//! pure-Rust cross-platform `.deb`, `.rpm` (`.spec` + `rpmbuild -bb`), and `.tar.zst` updater
//! archive with GPG / hook signing via `signing/linux.rs`.

pub(crate) mod deb;
pub(crate) mod rpm;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};

#[cfg(test)]
pub(crate) use deb::md5_hex;
pub(crate) use deb::{
    debian_arch_from_rust, debian_package_name, linux_deb_path, package_linux_deb,
};
#[cfg(test)]
pub(crate) use rpm::render_linux_rpm_spec;
pub(crate) use rpm::{
    build_rpmbuild_command, linux_rpm_path, package_linux_rpm, rpm_arch_from_rust,
};
use crate::build::apple::macos_bundle::set_mode;
use crate::build::artwork::linux_icon_png;
use crate::build::assets_stage::{stage_assets, AssetStageSpec};
use crate::build::package::archive::{write_tar_zst, DEFAULT_ZSTD_LEVEL};
use crate::build::package::{resolved_artifact_stem, PackageArtifact, PackageFormat};
use crate::build::signing::linux::{
    build_linux_sign_commands, sign_linux_artifacts, ResolvedLinuxSigning,
};
use crate::build::signing::{find_tool_on_path, run_resolved_command, ResolvedCommand};
use crate::build::web_bundle::copy_file_ensuring_parent;

/// Files staged inside a Linux `AppDir` prior to invoking `appimagetool`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StagedLinuxAppDir {
    pub appdir: PathBuf,
    pub binary_path: PathBuf,
    pub apprun_path: PathBuf,
    pub desktop_path: PathBuf,
    pub root_desktop_path: PathBuf,
    pub icon_path: PathBuf,
}

/// Inputs for universal Linux packaging (`nv package -t linux` and `nv build --companion`).
pub(crate) struct LinuxPackageSpec<'a> {
    pub out_dir: &'a Path,
    pub manifest_dir: &'a Path,
    pub manifest: &'a NvManifest,
    pub info: &'a ManifestAppInfo,
    pub shell_binary: &'a Path,
    pub app_dylib: Option<&'a Path>,
    /// Additional runtime shared libraries (e.g. `libnativeview_updater.so`, `libnv_runtime.so`)
    /// staged into `usr/lib/` (with `LD_LIBRARY_PATH` wired in `AppRun` / `/usr/bin` wrappers).
    pub runtime_libs: &'a [PathBuf],
    /// Enabled native host modules embedded into `nv_updater_config.json`.
    pub host_modules: &'a [String],
    pub extra_files: &'a [PathBuf],
    pub arch: &'a str,
    pub formats: &'a [PackageFormat],
    pub signing: &'a ResolvedLinuxSigning,
    pub include_assets: bool,
}

/// Packaged Linux outputs produced by [`package_linux_app`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxPackageOutput {
    pub appdir: Option<StagedLinuxAppDir>,
    pub artifacts: Vec<PackageArtifact>,
    pub signed: bool,
    pub signing_summary: String,
    pub detached_signatures: Vec<PathBuf>,
}

pub(super) fn sanitize_single_line(raw: &str) -> String {
    raw.replace(['\r', '\n'], " ").trim().to_owned()
}

/// Validates a single Linux package filename segment against path separators, traversal,
/// control characters, RPM macro markers (`%`), and POSIX shell metacharacters.
pub(super) fn validate_linux_filename_segment(label: &str, name: &str) -> Result<(), String> {
    if name.is_empty() || name == "." || name == ".." {
        return Err(format!("invalid Linux package {label}: '{name}'"));
    }
    if name.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '/' | '\\'
                    | '%'
                    | '\''
                    | '"'
                    | '`'
                    | '$'
                    | ';'
                    | '|'
                    | '&'
                    | '<'
                    | '>'
                    | '('
                    | ')'
                    | '*'
                    | '?'
                    | '['
                    | ']'
                    | '{'
                    | '}'
                    | '~'
                    | '!'
            )
    }) {
        return Err(format!(
            "Linux package {label} '{name}' contains disallowed control, path, or shell/RPM metacharacters"
        ));
    }
    Ok(())
}

/// Validates a `/`-separated relative path inside a Linux package by checking every segment.
pub(super) fn validate_linux_rel_path(label: &str, rel: &str) -> Result<(), String> {
    if rel.is_empty() || rel.starts_with('/') || rel.ends_with('/') {
        return Err(format!("invalid Linux package {label} relative path: '{rel}'"));
    }
    for seg in rel.split('/') {
        validate_linux_filename_segment(label, seg)?;
    }
    Ok(())
}

/// Renders a thin POSIX `/bin/sh` launcher installed at `/usr/bin/<exe>` when shared libraries
/// (such as `app_dylib`) are staged under `/usr/lib/<pkg>/`, ensuring `LD_LIBRARY_PATH` always
/// resolves bundled libraries after system installation.
pub(super) fn render_linux_bin_wrapper(pkg: &str, executable: &str) -> Result<String, String> {
    validate_linux_filename_segment("package name", pkg)?;
    validate_linux_filename_segment("executable", executable)?;
    Ok(format!(
        "#!/bin/sh\n\
         set -eu\n\
         export LD_LIBRARY_PATH=\"/usr/lib/{pkg}${{LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}}\"\n\
         exec '/usr/lib/{pkg}/{executable}' \"$@\"\n"
    ))
}

pub(super) fn maybe_sign_linux_artifact(
    signing: &ResolvedLinuxSigning,
    artifact: &Path,
) -> Result<(bool, Option<PathBuf>), String> {
    if matches!(signing, ResolvedLinuxSigning::Disabled) {
        return Ok((false, None));
    }
    let outcome = sign_linux_artifacts(signing, &[artifact.to_path_buf()])?;
    Ok((true, outcome.detached_signatures.into_iter().next()))
}

/// Output `.AppImage` path for Linux packaging.
pub(crate) fn linux_appimage_path(
    out_dir: &Path,
    stem: &str,
    version: &str,
    arch: &str,
) -> PathBuf {
    out_dir.join(format!("{stem}-v{version}-{arch}.AppImage"))
}

/// Output `.tar.zst` updater archive path for Linux packaging.
pub(crate) fn linux_tar_zst_path(
    out_dir: &Path,
    stem: &str,
    version: &str,
    arch: &str,
) -> PathBuf {
    out_dir.join(format!("{stem}-v{version}-linux-{arch}.tar.zst"))
}

/// Builds the `appimagetool` command packaging a Linux AppDir into an `.AppImage`.
pub(crate) fn build_appimagetool_command(appdir: &Path, appimage_path: &Path) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("appimagetool");
    cmd.args([appdir.display().to_string(), appimage_path.display().to_string()]);
    cmd
}

/// Stages a complete freedesktop `AppDir` (`usr/bin/<exe>`, `usr/lib/`, `AppRun`, `.desktop`,
/// and 256×256 icon PNG), with optional app dylib, runtime shared libraries, extra files, and
/// `[assets]`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stage_linux_appdir_with_extras(
    appdir: &Path,
    manifest_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    shell_binary: &Path,
    app_dylib: Option<&Path>,
    runtime_libs: &[PathBuf],
    host_modules: &[String],
    arch: &str,
    extra_files: &[PathBuf],
    include_assets: bool,
    cdn_out_dir: &Path,
) -> Result<StagedLinuxAppDir, String> {
    let executable = manifest.resolved_executable(info);
    let app_id = manifest.resolved_id(info);
    if appdir.exists() {
        fs::remove_dir_all(appdir)
            .map_err(|e| format!("failed to clean AppDir '{}': {e}", appdir.display()))?;
    }
    let bin_dir = appdir.join("usr/bin");
    let lib_dir = appdir.join("usr/lib");
    let apps_dir = appdir.join("usr/share/applications");
    let icons_dir = appdir.join("usr/share/icons/hicolor/256x256/apps");
    for d in [&bin_dir, &apps_dir, &icons_dir] {
        fs::create_dir_all(d).map_err(|e| format!("failed to create '{}': {e}", d.display()))?;
    }

    let binary_path = bin_dir.join(&executable);
    copy_file_ensuring_parent(shell_binary, &binary_path)?;
    set_mode(&binary_path, 0o755)?;

    let mut has_libs = false;
    for lib in app_dylib.into_iter().chain(runtime_libs.iter().map(PathBuf::as_path)) {
        if let Some(name) = lib.file_name() {
            fs::create_dir_all(&lib_dir)
                .map_err(|e| format!("failed to create '{}': {e}", lib_dir.display()))?;
            let dst = lib_dir.join(name);
            if !dst.exists() {
                copy_file_ensuring_parent(lib, &dst)?;
            }
            has_libs = true;
        }
    }
    for extra in extra_files {
        if let Some(name) = extra.file_name() {
            copy_file_ensuring_parent(extra, &bin_dir.join(name))?;
        }
    }
    if include_assets {
        stage_assets(&AssetStageSpec {
            manifest_dir,
            bundle_root: &bin_dir,
            cdn_out_dir,
            assets: &manifest.assets,
            bundle_is_assets_dir: false,
        })?;
    }
    crate::build::package::updater_config::stage_updater_config_for_binary_if_needed(
        manifest,
        info,
        Some("linux"),
        Some(arch),
        host_modules,
        Some(&binary_path),
        &bin_dir,
    )?;

    let apprun_path = appdir.join("AppRun");
    let exe_single_quoted = format!("'{}'", executable.replace('\'', "'\\''"));
    let ld_line = if has_libs {
        "export LD_LIBRARY_PATH=\"$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}\"\n"
    } else {
        ""
    };
    let apprun = format!(
        "#!/bin/sh\nset -eu\nHERE=\"$(dirname \"$(readlink -f \"$0\")\")\"\n{ld_line}exec \"$HERE/usr/bin/\"{exe_single_quoted} \"$@\"\n"
    );
    fs::write(&apprun_path, apprun)
        .map_err(|e| format!("failed to write '{}': {e}", apprun_path.display()))?;
    set_mode(&apprun_path, 0o755)?;

    let desktop_content = manifest.emit_linux_desktop_entry(info, &executable, &app_id);
    let desktop_name = format!("{app_id}.desktop");
    let desktop_path = apps_dir.join(&desktop_name);
    let root_desktop_path = appdir.join(&desktop_name);
    fs::write(&desktop_path, &desktop_content)
        .map_err(|e| format!("failed to write '{}': {e}", desktop_path.display()))?;
    fs::write(&root_desktop_path, &desktop_content)
        .map_err(|e| format!("failed to write '{}': {e}", root_desktop_path.display()))?;

    let icon_png_bytes = linux_icon_png(manifest_dir, &manifest.app)?;
    let icon_filename = format!("{app_id}.png");
    let icon_path = icons_dir.join(&icon_filename);
    let root_icon_path = appdir.join(&icon_filename);
    fs::write(&icon_path, &icon_png_bytes)
        .map_err(|e| format!("failed to write '{}': {e}", icon_path.display()))?;
    fs::write(&root_icon_path, &icon_png_bytes)
        .map_err(|e| format!("failed to write '{}': {e}", root_icon_path.display()))?;

    Ok(StagedLinuxAppDir {
        appdir: appdir.to_path_buf(),
        binary_path,
        apprun_path,
        desktop_path,
        root_desktop_path,
        icon_path,
    })
}

/// Stages a freedesktop `AppDir` (`usr/bin/<exe>`, `AppRun`, `.desktop`, and 256×256 icon PNG).
pub(crate) fn stage_linux_appdir(
    appdir: &Path,
    manifest_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    shell_binary: &Path,
) -> Result<StagedLinuxAppDir, String> {
    let arch = crate::build::package::inventory::detect_native_binary_arch(shell_binary)
        .unwrap_or(std::env::consts::ARCH);
    stage_linux_appdir_with_extras(
        appdir,
        manifest_dir,
        manifest,
        info,
        shell_binary,
        None,
        &[],
        &[],
        arch,
        &[],
        false,
        appdir,
    )
}

/// Packages a deterministic `.tar.zst` Linux updater archive via `build/package/archive.rs` +
/// GPG / hook signing via `signing/linux.rs`.
pub(crate) fn package_linux_tar_zst(
    spec: &LinuxPackageSpec<'_>,
) -> Result<(PackageArtifact, Option<PathBuf>), String> {
    let stem = resolved_artifact_stem(spec.manifest, spec.info);
    let executable = spec.manifest.resolved_executable(spec.info);
    let app_id = spec.manifest.resolved_id(spec.info);
    let stage = spec.out_dir.join(".tar-zst-stage");
    if stage.exists() {
        fs::remove_dir_all(&stage)
            .map_err(|e| format!("failed to clean '{}': {e}", stage.display()))?;
    }
    fs::create_dir_all(&stage)
        .map_err(|e| format!("failed to create '{}': {e}", stage.display()))?;

    let staged_bin = stage.join(&executable);
    copy_file_ensuring_parent(spec.shell_binary, &staged_bin)?;
    set_mode(&staged_bin, 0o755)?;
    let usr_lib = stage.join("usr/lib");
    for lib in spec.runtime_libs {
        if let Some(name) = lib.file_name() {
            copy_file_ensuring_parent(lib, &usr_lib.join(name))?;
        }
    }
    for extra in spec.app_dylib.into_iter().chain(spec.extra_files.iter().map(PathBuf::as_path)) {
        if let Some(name) = extra.file_name() {
            copy_file_ensuring_parent(extra, &stage.join(name))?;
        }
    }
    if spec.include_assets {
        stage_assets(&AssetStageSpec {
            manifest_dir: spec.manifest_dir,
            bundle_root: &stage,
            cdn_out_dir: spec.out_dir,
            assets: &spec.manifest.assets,
            bundle_is_assets_dir: false,
        })?;
    }
    crate::build::package::updater_config::stage_updater_config_for_binary_if_needed(
        spec.manifest,
        spec.info,
        Some("linux"),
        Some(spec.arch),
        spec.host_modules,
        Some(&staged_bin),
        &stage,
    )?;
    let install_root_desc = crate::build::package::updater_config::InstallRootDescriptor::new(
        app_id.clone(),
        spec.info.package_version.clone(),
        executable.clone(),
        Some("usr/lib".to_owned()),
        crate::build::package::updater_config::InstallRootTargetKind::LinuxInstallDir,
    )
    .map_err(|e| e.to_string())?;
    crate::build::package::updater_config::write_install_root_marker(&stage, &install_root_desc)?;
    fs::write(
        stage.join(format!("{app_id}.desktop")),
        spec.manifest.emit_linux_desktop_entry(spec.info, &executable, &app_id),
    )
    .map_err(|e| format!("failed to write .desktop in tar.zst stage: {e}"))?;
    fs::write(
        stage.join(format!("{app_id}.png")),
        linux_icon_png(spec.manifest_dir, &spec.manifest.app)?,
    )
    .map_err(|e| format!("failed to write icon in tar.zst stage: {e}"))?;

    let archive_path = linux_tar_zst_path(spec.out_dir, &stem, &spec.info.package_version, spec.arch);
    write_tar_zst(&stage, &archive_path, DEFAULT_ZSTD_LEVEL)?;
    let _ = fs::remove_dir_all(&stage);

    let (signed, sig_path) = maybe_sign_linux_artifact(spec.signing, &archive_path)?;
    let artifact = PackageArtifact::from_file(
        PackageFormat::TarZst,
        "linux",
        spec.arch,
        &archive_path,
        signed,
        sig_path.clone(),
        Some("application/zstd"),
    )?;
    Ok((artifact, sig_path))
}

/// Universal Linux packager producing any requested combination of `.AppImage`, pure-Rust `.deb`,
/// `.rpm`, and `.tar.zst` updater archives.
pub(crate) fn package_linux_app(spec: &LinuxPackageSpec<'_>) -> Result<LinuxPackageOutput, String> {
    let stem = resolved_artifact_stem(spec.manifest, spec.info);
    let executable = spec.manifest.resolved_executable(spec.info);
    let mut artifacts = Vec::new();
    let mut detached_signatures = Vec::new();
    let mut appdir_out = None;
    let mut any_signed = false;
    let mut signing_summary = spec.signing.mode_summary();

    if spec.formats.contains(&PackageFormat::AppImage) {
        let appdir_path = spec.out_dir.join(format!("{executable}.AppDir"));
        let staged = stage_linux_appdir_with_extras(
            &appdir_path,
            spec.manifest_dir,
            spec.manifest,
            spec.info,
            spec.shell_binary,
            spec.app_dylib,
            spec.runtime_libs,
            spec.host_modules,
            spec.arch,
            spec.extra_files,
            spec.include_assets,
            spec.out_dir,
        )?;
        let appimage_path =
            linux_appimage_path(spec.out_dir, &stem, &spec.info.package_version, spec.arch);
        if find_tool_on_path("appimagetool").is_some() {
            run_resolved_command(
                &build_appimagetool_command(&staged.appdir, &appimage_path),
                &BTreeMap::new(),
            )?;
            if !appimage_path.is_file() {
                return Err(format!(
                    "appimagetool succeeded but '{}' was not found",
                    appimage_path.display()
                ));
            }
            let (signed, sig_path) = maybe_sign_linux_artifact(spec.signing, &appimage_path)?;
            any_signed |= signed;
            if let Some(ref sp) = sig_path {
                detached_signatures.push(sp.clone());
            }
            artifacts.push(PackageArtifact::from_file(
                PackageFormat::AppImage,
                "linux",
                spec.arch,
                &appimage_path,
                signed,
                sig_path,
                Some("application/x-executable"),
            )?);
        } else if !matches!(spec.signing, ResolvedLinuxSigning::Disabled) {
            signing_summary = format!(
                "unsigned (appimagetool not on PATH; skipped {})",
                spec.signing.mode_summary()
            );
        }
        appdir_out = Some(staged);
    }

    if spec.formats.contains(&PackageFormat::Deb) {
        let (art, sig) = package_linux_deb(spec)?;
        any_signed |= art.signed;
        if let Some(sp) = sig {
            detached_signatures.push(sp);
        }
        artifacts.push(art);
    }

    if spec.formats.contains(&PackageFormat::Rpm) {
        let (art, sig) = package_linux_rpm(spec)?;
        any_signed |= art.signed;
        if let Some(sp) = sig {
            detached_signatures.push(sp);
        }
        artifacts.push(art);
    }

    if spec.formats.contains(&PackageFormat::TarZst) {
        let (art, sig) = package_linux_tar_zst(spec)?;
        any_signed |= art.signed;
        if let Some(sp) = sig {
            detached_signatures.push(sp);
        }
        artifacts.push(art);
    }

    Ok(LinuxPackageOutput {
        appdir: appdir_out,
        artifacts,
        signed: any_signed,
        signing_summary,
        detached_signatures,
    })
}

/// Deterministic `--dry-run` plan formatter for universal Linux packaging.
pub(crate) fn format_linux_package_plan(
    out_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    arch: &str,
    formats: &[PackageFormat],
    signing: &ResolvedLinuxSigning,
) -> Result<String, String> {
    let stem = resolved_artifact_stem(manifest, info);
    let executable = manifest.resolved_executable(info);
    let mut out = format!(
        "Linux Packaging Plan ({}, arch={arch})\n\
         \x20 signing  {}\n",
        manifest.resolved_name(info),
        signing.mode_summary(),
    );
    let mut planned_artifacts = Vec::new();
    if formats.contains(&PackageFormat::AppImage) {
        let appdir = out_dir.join(format!("{executable}.AppDir"));
        let appimage = linux_appimage_path(out_dir, &stem, &info.package_version, arch);
        out.push_str(&format!(
            "  appdir   {}\n  appimage {}\n  cmd      {}\n",
            appdir.display(),
            appimage.display(),
            build_appimagetool_command(&appdir, &appimage).format_redacted(),
        ));
        planned_artifacts.push(appimage);
    }
    if formats.contains(&PackageFormat::Deb) {
        let deb_arch = debian_arch_from_rust(arch)?;
        let deb = linux_deb_path(out_dir, &stem, &info.package_version, deb_arch);
        out.push_str(&format!(
            "  deb      {} (pure-Rust ar + control.tar.gz + data.tar.zst)\n",
            deb.display()
        ));
        planned_artifacts.push(deb);
    }
    if formats.contains(&PackageFormat::Rpm) {
        let rpm_arch = rpm_arch_from_rust(arch)?;
        let rpm = linux_rpm_path(out_dir, &stem, &info.package_version, rpm_arch);
        let topdir = out_dir.join(".rpmbuild");
        let spec_path = topdir.join("SPECS").join(format!("{}.spec", debian_package_name(&stem)));
        out.push_str(&format!(
            "  rpm      {}\n  cmd      {}\n",
            rpm.display(),
            build_rpmbuild_command(&topdir, &spec_path, rpm_arch).format_redacted(),
        ));
        planned_artifacts.push(rpm);
    }
    if formats.contains(&PackageFormat::TarZst) {
        let tar = linux_tar_zst_path(out_dir, &stem, &info.package_version, arch);
        out.push_str(&format!("  tar.zst  {} (pure-Rust deterministic zstd tar)\n", tar.display()));
        planned_artifacts.push(tar);
    }
    if !matches!(signing, ResolvedLinuxSigning::Disabled) {
        for art in &planned_artifacts {
            let (cmds, _) = build_linux_sign_commands(signing, art);
            for cmd in cmds {
                out.push_str(&format!("  sign     {}\n", cmd.format_redacted()));
            }
        }
    }
    Ok(out)
}
