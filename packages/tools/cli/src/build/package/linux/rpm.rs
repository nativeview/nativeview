//! Linux `.rpm` packager: deterministic `.spec` generator honoring `[package.linux]`
//! (`maintainer`, `license`, `homepage`, `summary`, `depends_rpm`), safe `%` macro escaping,
//! `[assets]` staging under `/usr/lib/<pkg>/assets`, `LD_LIBRARY_PATH` wrapper when bundling
//! shared libraries, and `rpmbuild -bb` execution.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};

use super::deb::debian_package_name;
use super::{
    maybe_sign_linux_artifact, render_linux_bin_wrapper, sanitize_single_line,
    validate_linux_filename_segment, validate_linux_rel_path, LinuxPackageSpec,
};
use crate::build::apple::macos_bundle::set_mode;
use crate::build::artwork::linux_icon_png;
use crate::build::assets_stage::{stage_assets, AssetStageSpec};
use crate::build::package::updater_config::{
    stage_updater_config_if_needed, UPDATER_CONFIG_FILENAME,
};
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

/// Escapes RPM macro expansion markers (`%` -> `%%`) and normalizes to a single trimmed line.
fn escape_rpm_macros(raw: &str) -> String {
    sanitize_single_line(raw).replace('%', "%%")
}

/// Escapes a filesystem path for placement inside single quotes in an RPM `%install` shell script
/// (both `%` macro expansion and `'` single-quote termination).
fn escape_rpm_single_quoted_path(raw: &str) -> String {
    raw.replace('%', "%%").replace('\'', "'\\''")
}

fn collect_staged_rel_files(root: &Path) -> Result<Vec<String>, String> {
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut children: Vec<PathBuf> = fs::read_dir(&dir)
            .map_err(|e| format!("failed to read '{}': {e}", dir.display()))?
            .flatten()
            .map(|e| e.path())
            .collect();
        children.sort();
        for path in children {
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|e| format!("failed relative path for '{}': {e}", path.display()))?;
                let rel_str = rel
                    .components()
                    .map(|c| {
                        c.as_os_str()
                            .to_str()
                            .ok_or_else(|| format!("non-UTF-8 staged asset path '{}'", rel.display()))
                    })
                    .collect::<Result<Vec<_>, _>>()?
                    .join("/");
                out.push(rel_str);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Renders a deterministic RPM `.spec` file honoring `[package.linux]` (`maintainer`, `license`,
/// `homepage`, `summary`, `depends_rpm`), escaping all `%` macros in metadata/description,
/// single-quoting all paths in `%install`, and staging libraries, wrapped binaries, and assets
/// under `/usr/lib/<pkg>/`.
pub(crate) fn render_linux_rpm_spec(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    stage_root: &Path,
    lib_filenames: &[String],
    asset_rel_paths: &[String],
    has_wrapped_binary: bool,
) -> Result<String, String> {
    let stem = resolved_artifact_stem(manifest, info);
    let pkg = debian_package_name(&stem);
    let executable = manifest.resolved_executable(info);
    let app_id = manifest.resolved_id(info);

    validate_linux_filename_segment("package name", &pkg)?;
    validate_linux_filename_segment("executable", &executable)?;
    validate_linux_filename_segment("app_id", &app_id)?;
    for file in lib_filenames {
        validate_linux_filename_segment("library", file)?;
    }
    for rel in asset_rel_paths {
        validate_linux_rel_path("asset", rel)?;
    }

    let stage_raw = stage_root.display().to_string();
    if stage_raw.chars().any(char::is_control) {
        return Err("RPM stage_root path must not contain control characters".to_owned());
    }
    let stage_esc = escape_rpm_single_quoted_path(&stage_raw);

    let version = escape_rpm_macros(&info.package_version).replace('-', "~");
    let app_name = escape_rpm_macros(&manifest.resolved_name(info));
    let summary = manifest
        .package
        .linux
        .summary
        .as_deref()
        .or(manifest.linux.comment.as_deref())
        .map(escape_rpm_macros)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| app_name.clone());
    let license = manifest
        .package
        .linux
        .license
        .as_deref()
        .map(escape_rpm_macros)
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
        let escaped = escape_rpm_macros(url);
        if !escaped.is_empty() {
            out.push_str(&format!("URL: {escaped}\n"));
        }
    }
    if let Some(packager) = manifest.package.linux.maintainer.as_deref() {
        let escaped = escape_rpm_macros(packager);
        if !escaped.is_empty() {
            out.push_str(&format!("Packager: {escaped}\n"));
        }
    }
    for req in &manifest.package.linux.depends_rpm {
        let escaped = escape_rpm_macros(req);
        if !escaped.is_empty() {
            out.push_str(&format!("Requires: {escaped}\n"));
        }
    }

    out.push_str(&format!(
        "\n%description\n{summary}\n\n\
         %install\n\
         mkdir -p '%{{buildroot}}/usr/bin'\n\
         mkdir -p '%{{buildroot}}/usr/share/applications'\n\
         mkdir -p '%{{buildroot}}/usr/share/icons/hicolor/256x256/apps'\n\
         install -m 0755 '{stage_esc}/usr/bin/{executable}' '%{{buildroot}}/usr/bin/{executable}'\n\
         install -m 0644 '{stage_esc}/usr/share/applications/{app_id}.desktop' '%{{buildroot}}/usr/share/applications/{app_id}.desktop'\n\
         install -m 0644 '{stage_esc}/usr/share/icons/hicolor/256x256/apps/{app_id}.png' '%{{buildroot}}/usr/share/icons/hicolor/256x256/apps/{app_id}.png'\n"
    ));

    let has_lib_dir = has_wrapped_binary || !lib_filenames.is_empty() || !asset_rel_paths.is_empty();
    if has_lib_dir {
        out.push_str(&format!("mkdir -p '%{{buildroot}}/usr/lib/{pkg}'\n"));
    }
    if has_wrapped_binary {
        out.push_str(&format!(
            "install -m 0755 '{stage_esc}/usr/lib/{pkg}/{executable}' '%{{buildroot}}/usr/lib/{pkg}/{executable}'\n"
        ));
    }
    for file in lib_filenames {
        out.push_str(&format!(
            "install -m 0644 '{stage_esc}/usr/lib/{pkg}/{file}' '%{{buildroot}}/usr/lib/{pkg}/{file}'\n"
        ));
    }

    let mut asset_dirs = BTreeSet::new();
    for rel in asset_rel_paths {
        if let Some((parent, _)) = rel.rsplit_once('/') {
            asset_dirs.insert(parent);
        }
    }
    for dir in asset_dirs {
        out.push_str(&format!("mkdir -p '%{{buildroot}}/usr/lib/{pkg}/{dir}'\n"));
    }
    for rel in asset_rel_paths {
        out.push_str(&format!(
            "install -m 0644 '{stage_esc}/usr/lib/{pkg}/{rel}' '%{{buildroot}}/usr/lib/{pkg}/{rel}'\n"
        ));
    }

    out.push_str(&format!(
        "\n%files\n\
         %attr(0755, root, root) /usr/bin/{executable}\n\
         %attr(0644, root, root) /usr/share/applications/{app_id}.desktop\n\
         %attr(0644, root, root) /usr/share/icons/hicolor/256x256/apps/{app_id}.png\n"
    ));
    if has_wrapped_binary {
        out.push_str(&format!("%attr(0755, root, root) /usr/lib/{pkg}/{executable}\n"));
    }
    for file in lib_filenames {
        out.push_str(&format!("%attr(0644, root, root) /usr/lib/{pkg}/{file}\n"));
    }
    for rel in asset_rel_paths {
        out.push_str(&format!("%attr(0644, root, root) /usr/lib/{pkg}/{rel}\n"));
    }
    Ok(out)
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

    validate_linux_filename_segment("package name", &pkg)?;
    validate_linux_filename_segment("executable", &executable)?;
    validate_linux_filename_segment("app_id", &app_id)?;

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

    let staged_updater_cfg = stage_updater_config_if_needed(
        spec.manifest,
        spec.info,
        Some("linux"),
        Some(spec.arch),
        spec.host_modules,
        &stage_root.join(format!("usr/lib/{pkg}")),
    )?;
    let has_wrapped_binary =
        spec.app_dylib.is_some() || !spec.runtime_libs.is_empty() || staged_updater_cfg.is_some();
    let usr_bin_path = stage_root.join("usr/bin").join(&executable);
    if has_wrapped_binary {
        let real_bin_path = stage_root.join(format!("usr/lib/{pkg}/{executable}"));
        copy_file_ensuring_parent(spec.shell_binary, &real_bin_path)?;
        set_mode(&real_bin_path, 0o755)?;
        if let Some(parent) = usr_bin_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        let wrapper = render_linux_bin_wrapper(&pkg, &executable)?;
        fs::write(&usr_bin_path, wrapper)
            .map_err(|e| format!("failed to write '{}': {e}", usr_bin_path.display()))?;
        set_mode(&usr_bin_path, 0o755)?;
    } else {
        copy_file_ensuring_parent(spec.shell_binary, &usr_bin_path)?;
        set_mode(&usr_bin_path, 0o755)?;
    }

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
    let mut seen_libs = BTreeSet::new();
    if staged_updater_cfg.is_some() {
        seen_libs.insert(UPDATER_CONFIG_FILENAME.to_owned());
        lib_filenames.push(UPDATER_CONFIG_FILENAME.to_owned());
    }
    for extra in spec
        .app_dylib
        .into_iter()
        .chain(spec.runtime_libs.iter().map(PathBuf::as_path))
        .chain(spec.extra_files.iter().map(PathBuf::as_path))
    {
        if let Some(name) = extra.file_name().and_then(|n| n.to_str()) {
            validate_linux_filename_segment("library", name)?;
            if seen_libs.insert(name.to_owned()) {
                copy_file_ensuring_parent(extra, &stage_root.join(format!("usr/lib/{pkg}/{name}")))?;
                lib_filenames.push(name.to_owned());
            }
        }
    }
    lib_filenames.sort();

    let asset_rel_paths = if spec.include_assets {
        let lib_stage = stage_root.join(format!("usr/lib/{pkg}"));
        let tmp_assets = topdir.join("ASSETS_STAGE");
        if tmp_assets.exists() {
            let _ = fs::remove_dir_all(&tmp_assets);
        }
        stage_assets(&AssetStageSpec {
            manifest_dir: spec.manifest_dir,
            bundle_root: &tmp_assets,
            cdn_out_dir: spec.out_dir,
            assets: &spec.manifest.assets,
            bundle_is_assets_dir: false,
        })?;
        let rels = collect_staged_rel_files(&tmp_assets)?;
        for rel in &rels {
            validate_linux_rel_path("asset", rel)?;
            copy_file_ensuring_parent(&tmp_assets.join(rel), &lib_stage.join(rel))?;
        }
        let _ = fs::remove_dir_all(&tmp_assets);
        rels
    } else {
        Vec::new()
    };

    let spec_path = topdir.join("SPECS").join(format!("{pkg}.spec"));
    let spec_text = render_linux_rpm_spec(
        spec.manifest,
        spec.info,
        &stage_root,
        &lib_filenames,
        &asset_rel_paths,
        has_wrapped_binary,
    )?;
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
