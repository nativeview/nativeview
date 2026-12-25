//! Linux `.rpm` packager: deterministic `.spec` generator honoring `[package.linux]`
//! (`maintainer`, `license`, `homepage`, `summary`, `depends_rpm`) + `rpmbuild -bb` command
//! builder and execution.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};

use super::deb::debian_package_name;
use super::{maybe_sign_linux_artifact, sanitize_single_line, LinuxPackageSpec};
use crate::build::apple::macos_bundle::set_mode;
use crate::build::artwork::linux_icon_png;
use crate::build::package::{resolved_artifact_stem, PackageArtifact, PackageFormat};
use crate::build::signing::{find_tool_on_path, run_resolved_command, ResolvedCommand};
use crate::build::web_bundle::copy_file_ensuring_parent;

/// Output `.rpm` path for Linux packaging.
pub(crate) fn linux_rpm_path(
    out_dir: &Path,
    stem: &str,
    version: &str,
    rpm_arch: &str,
) -> PathBuf {
    out_dir.join(format!("{stem}-v{version}-{rpm_arch}.rpm"))
}

/// Maps a Rust `ARCH` string to its RPM target architecture identifier.
pub(crate) fn rpm_arch_from_rust(arch: &str) -> Result<&'static str, String> {
    match arch {
        "x86_64" | "amd64" => Ok("x86_64"),
        "aarch64" | "arm64" => Ok("aarch64"),
        "arm" | "armhfp" => Ok("armhfp"),
        "x86" | "i386" | "i686" => Ok("i686"),
        "riscv64" => Ok("riscv64"),
        other => Err(format!("unsupported RPM architecture '{other}'")),
    }
}

/// Builds the `rpmbuild -bb` command compiling a generated `.spec` into an `.rpm`.
pub(crate) fn build_rpmbuild_command(
    topdir: &Path,
    spec_path: &Path,
    rpm_arch: &str,
) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("rpmbuild");
    cmd.args([
        "-bb",
        "--define",
        &format!("_topdir {}", topdir.display()),
        "--target",
        rpm_arch,
        &spec_path.display().to_string(),
    ]);
    cmd
}

/// Renders a deterministic RPM `.spec` file honoring `[package.linux]` (`maintainer`, `license`,
/// `homepage`, `summary`, `depends_rpm`).
pub(crate) fn render_linux_rpm_spec(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    stage_root: &Path,
    lib_filenames: &[String],
) -> String {
    let stem = resolved_artifact_stem(manifest, info);
    let pkg = debian_package_name(&stem);
    let executable = manifest.resolved_executable(info);
    let app_id = manifest.resolved_id(info);
    let version = sanitize_single_line(&info.package_version).replace('-', "~");
    let app_name = sanitize_single_line(&manifest.resolved_name(info));
    let summary = manifest
        .package
        .linux
        .summary
        .as_deref()
        .or(manifest.linux.comment.as_deref())
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| app_name.clone());
    let license = manifest
        .package
        .linux
        .license
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Proprietary".to_owned());

    let mut out = format!(
        "%global debug_package %{{nil}}\n\
         Name: {pkg}\n\
         Version: {version}\n\
         Release: 1\n\
         Summary: {summary}\n\
         License: {license}\n"
    );
    if let Some(url) = manifest.package.linux.homepage.as_deref() {
        out.push_str(&format!("URL: {}\n", sanitize_single_line(url)));
    }
    if let Some(packager) = manifest.package.linux.maintainer.as_deref() {
        out.push_str(&format!("Packager: {}\n", sanitize_single_line(packager)));
    }
    for req in &manifest.package.linux.depends_rpm {
        out.push_str(&format!("Requires: {}\n", sanitize_single_line(req)));
    }

    let stage_esc = stage_root.display().to_string().replace('\'', "'\\''");
    out.push_str(&format!(
        "\n%description\n{summary}\n\n\
         %install\n\
         mkdir -p %{{buildroot}}/usr/bin\n\
         mkdir -p %{{buildroot}}/usr/share/applications\n\
         mkdir -p %{{buildroot}}/usr/share/icons/hicolor/256x256/apps\n\
         install -m 0755 '{stage_esc}/usr/bin/{executable}' %{{buildroot}}/usr/bin/{executable}\n\
         install -m 0644 '{stage_esc}/usr/share/applications/{app_id}.desktop' %{{buildroot}}/usr/share/applications/{app_id}.desktop\n\
         install -m 0644 '{stage_esc}/usr/share/icons/hicolor/256x256/apps/{app_id}.png' %{{buildroot}}/usr/share/icons/hicolor/256x256/apps/{app_id}.png\n"
    ));
    if !lib_filenames.is_empty() {
        out.push_str(&format!("mkdir -p %{{buildroot}}/usr/lib/{pkg}\n"));
        for file in lib_filenames {
            out.push_str(&format!(
                "install -m 0644 '{stage_esc}/usr/lib/{pkg}/{file}' %{{buildroot}}/usr/lib/{pkg}/{file}\n"
            ));
        }
    }

    out.push_str(&format!(
        "\n%files\n\
         %attr(0755, root, root) /usr/bin/{executable}\n\
         %attr(0644, root, root) /usr/share/applications/{app_id}.desktop\n\
         %attr(0644, root, root) /usr/share/icons/hicolor/256x256/apps/{app_id}.png\n"
    ));
    for file in lib_filenames {
        out.push_str(&format!("%attr(0644, root, root) /usr/lib/{pkg}/{file}\n"));
    }
    out
}

/// Packages a Linux `.rpm` by staging payload files, rendering a deterministic `.spec`, and
/// executing `rpmbuild -bb`, followed by optional Linux signing.
pub(crate) fn package_linux_rpm(
    spec: &LinuxPackageSpec<'_>,
) -> Result<(PackageArtifact, Option<PathBuf>), String> {
    if find_tool_on_path("rpmbuild").is_none() {
        return Err(
            "Linux .rpm packaging requires `rpmbuild` on PATH (install `rpm` / `rpm-build`)"
                .to_owned(),
        );
    }
    let rpm_arch = rpm_arch_from_rust(spec.arch)?;
    let stem = resolved_artifact_stem(spec.manifest, spec.info);
    let pkg = debian_package_name(&stem);
    let executable = spec.manifest.resolved_executable(spec.info);
    let app_id = spec.manifest.resolved_id(spec.info);

    let topdir = spec.out_dir.join(".rpmbuild");
    if topdir.exists() {
        fs::remove_dir_all(&topdir)
            .map_err(|e| format!("failed to clean '{}': {e}", topdir.display()))?;
    }
    let stage_root = topdir.join("STAGE");
    for sub in ["BUILD", "RPMS", "SOURCES", "SPECS", "SRPMS"] {
        fs::create_dir_all(topdir.join(sub))
            .map_err(|e| format!("failed to create rpmbuild subdir '{sub}': {e}"))?;
    }
    copy_file_ensuring_parent(spec.shell_binary, &stage_root.join("usr/bin").join(&executable))?;
    set_mode(&stage_root.join("usr/bin").join(&executable), 0o755)?;

    let desktop_dst = stage_root.join(format!("usr/share/applications/{app_id}.desktop"));
    if let Some(parent) = desktop_dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(
        &desktop_dst,
        spec.manifest.emit_linux_desktop_entry(spec.info, &executable, &app_id),
    )
    .map_err(|e| format!("failed to write '{}': {e}", desktop_dst.display()))?;

    let icon_dst = stage_root.join(format!("usr/share/icons/hicolor/256x256/apps/{app_id}.png"));
    if let Some(parent) = icon_dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(&icon_dst, linux_icon_png(spec.manifest_dir, &spec.manifest.app)?)
        .map_err(|e| format!("failed to write '{}': {e}", icon_dst.display()))?;

    let mut lib_filenames = Vec::new();
    for extra in spec.app_dylib.into_iter().chain(spec.extra_files.iter().map(PathBuf::as_path)) {
        if let Some(name) = extra.file_name().and_then(|n| n.to_str()) {
            copy_file_ensuring_parent(extra, &stage_root.join(format!("usr/lib/{pkg}/{name}")))?;
            lib_filenames.push(name.to_owned());
        }
    }
    lib_filenames.sort();

    let spec_path = topdir.join("SPECS").join(format!("{pkg}.spec"));
    let spec_text = render_linux_rpm_spec(spec.manifest, spec.info, &stage_root, &lib_filenames);
    fs::write(&spec_path, spec_text)
        .map_err(|e| format!("failed to write '{}': {e}", spec_path.display()))?;

    run_resolved_command(&build_rpmbuild_command(&topdir, &spec_path, rpm_arch), &BTreeMap::new())?;

    let rpms_arch_dir = topdir.join("RPMS").join(rpm_arch);
    let built_rpm = fs::read_dir(&rpms_arch_dir)
        .map_err(|e| format!("failed to read '{}': {e}", rpms_arch_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().and_then(|e| e.to_str()) == Some("rpm"))
        .ok_or_else(|| {
            format!("rpmbuild succeeded but no .rpm file found in '{}'", rpms_arch_dir.display())
        })?;
    let final_rpm = linux_rpm_path(spec.out_dir, &stem, &spec.info.package_version, rpm_arch);
    copy_file_ensuring_parent(&built_rpm, &final_rpm)?;

    let (signed, sig_path) = maybe_sign_linux_artifact(spec.signing, &final_rpm)?;
    let artifact = PackageArtifact::from_file(
        PackageFormat::Rpm,
        "linux",
        rpm_arch,
        &final_rpm,
        signed,
        sig_path.clone(),
        Some("application/x-rpm"),
    )?;
    Ok((artifact, sig_path))
}
