//! Unified macOS universal packager (`.app`, `.dmg`, `.pkg`, `.tar.zst`, and universal `lipo`)
//! shared by general NVE applications (`nv package -t macos`) and `--companion`.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};
use nativeview_cli::net::url_encode_component;
use nativeview_codegen::xml_escape;

use super::archive::{
    collect_dir_entries_recursive, write_tar_zst_entries, ArchiveEntry, ArchiveEntryKind,
    DEFAULT_ZSTD_LEVEL,
};
use super::{
    resolved_artifact_stem, PackageArtifact, PackageFormat, PackageManifest,
    PACKAGE_ARTIFACTS_FILENAME,
};
use crate::build::apple::macos_bundle::{
    macos_bundle_id, package_macos_app_bundle, run_checked, set_mode, MacosBundleSpec,
};
use crate::build::apple::macos_dmg::{
    build_macos_dmg_convert_command, build_macos_dmg_create_command, package_macos_dmg,
    resolved_dmg_volume_name, should_enable_dmg_auto_install, MacosDmgSpec,
};
use crate::build::host_cache::HostShell;
use crate::build::signing::apple::{
    build_apple_dmg_notarize_commands, ResolvedAppleMode, ResolvedAppleSigning,
};
use crate::build::signing::{resolve_first_env, run_resolved_command, EnvLookup, ResolvedCommand};

/// Default environment variable holding the `Developer ID Installer` signing identity for `.pkg`.
pub(crate) const DEFAULT_MACOS_PKG_IDENTITY_ENV: &str = "NV_SIGN_APPLE_INSTALLER_IDENTITY";
/// Default macOS `.pkg` installation directory when `[package.macos].pkg_install_location` is unset.
pub(crate) const DEFAULT_MACOS_PKG_INSTALL_LOCATION: &str = "/Applications";

/// Returns `true` when `path` begins with a Mach-O universal ("fat") binary header magic.
pub(crate) fn is_macho_universal_binary(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else { return false };
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).is_ok()
        && matches!(
            magic,
            [0xCA, 0xFE, 0xBA, 0xBE]
                | [0xBE, 0xBA, 0xFE, 0xCA]
                | [0xCA, 0xFE, 0xBA, 0xBF]
                | [0xBF, 0xBA, 0xFE, 0xCA]
        )
}

/// Resolves the macOS artifact architecture label (`"universal"` when a universal binary or
/// not-yet-materialized prebuilt universal path is supplied, otherwise `std::env::consts::ARCH`).
pub(crate) fn macos_arch_label(binary: Option<&Path>) -> &'static str {
    if let Some(path) = binary
        && (!path.exists() || is_macho_universal_binary(path))
    {
        return "universal";
    }
    std::env::consts::ARCH
}

/// Builds the `lipo -create` command combining two or more single-arch Mach-O binaries.
pub(crate) fn build_lipo_create_command(
    inputs: &[PathBuf],
    output: &Path,
) -> Result<ResolvedCommand, String> {
    if inputs.len() < 2 {
        return Err(format!("lipo universal assembly requires at least 2 Mach-O slice binaries (got {})", inputs.len()));
    }
    let mut cmd = ResolvedCommand::new("lipo");
    cmd.arg("-create");
    for input in inputs {
        cmd.arg(input.display().to_string());
    }
    cmd.args(["-output", &output.display().to_string()]);
    Ok(cmd)
}

/// Assembles a universal Mach-O binary from `inputs` via `lipo -create`, sets mode `0755`, and
/// verifies the resulting file has a Mach-O fat header.
pub(crate) fn assemble_universal_binary(inputs: &[PathBuf], output: &Path) -> Result<PathBuf, String> {
    for input in inputs {
        if !input.is_file() {
            return Err(format!("lipo input binary does not exist: '{}'", input.display()));
        }
    }
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    run_resolved_command(&build_lipo_create_command(inputs, output)?, &BTreeMap::new())?;
    set_mode(output, 0o755)?;
    if !is_macho_universal_binary(output) {
        return Err(format!("lipo produced '{}' without a Mach-O universal header", output.display()));
    }
    Ok(output.to_path_buf())
}

/// Resolves the `Developer ID Installer` signing identity for `.pkg` from
/// `[package.macos].pkg_identity_env` (if configured) or `NV_SIGN_APPLE_INSTALLER_IDENTITY`.
pub(crate) fn resolve_macos_pkg_signing_identity(
    manifest: &NvManifest,
    env: &dyn EnvLookup,
) -> Option<String> {
    let mut vars = Vec::with_capacity(2);
    if let Some(custom) = manifest.package.macos.pkg_identity_env.as_deref() {
        vars.push(custom);
    }
    if !vars.contains(&DEFAULT_MACOS_PKG_IDENTITY_ENV) {
        vars.push(DEFAULT_MACOS_PKG_IDENTITY_ENV);
    }
    resolve_first_env(env, &vars).map(|(_, v)| v)
}

/// Resolves macOS packaging formats from explicit overrides or `[package.macos].formats`
/// (defaulting to `[App, Dmg]`).
pub(crate) fn resolve_macos_formats(
    manifest: &NvManifest,
    explicit: Option<&[PackageFormat]>,
) -> Result<Vec<PackageFormat>, String> {
    let raw: Vec<PackageFormat> = if let Some(list) = explicit {
        list.to_vec()
    } else if !manifest.package.macos.formats.is_empty() {
        manifest.package.macos.formats.iter().map(|f| PackageFormat::parse(f)).collect::<Result<_, _>>()?
    } else {
        vec![PackageFormat::App, PackageFormat::Dmg]
    };
    let mut dedup = Vec::with_capacity(raw.len());
    for fmt in raw {
        if !matches!(fmt, PackageFormat::App | PackageFormat::Dmg | PackageFormat::Pkg | PackageFormat::TarZst) {
            return Err(format!(
                "unsupported macOS package format '{}' (expected one of: app, dmg, pkg, tar.zst)",
                fmt.as_str()
            ));
        }
        if !dedup.contains(&fmt) {
            dedup.push(fmt);
        }
    }
    if dedup.is_empty() {
        dedup.push(PackageFormat::App);
    }
    Ok(dedup)
}

fn versioned_macos_path(
    out_dir: &Path, stem: &str, version: &str, arch_label: &str, unsigned: bool, ext: &str,
) -> PathBuf {
    let suffix = if unsigned { "-unsigned" } else { "" };
    out_dir.join(format!("{stem}-v{version}-{arch_label}{suffix}.{ext}"))
}

/// Versioned `.dmg` output path (`<stem>-v<version>-<arch>[-unsigned].dmg`).
pub(crate) fn macos_dmg_path(
    out_dir: &Path, stem: &str, version: &str, arch_label: &str, unsigned: bool,
) -> PathBuf {
    versioned_macos_path(out_dir, stem, version, arch_label, unsigned, "dmg")
}

/// Versioned `.pkg` output path (`<stem>-v<version>-<arch>[-unsigned].pkg`).
pub(crate) fn macos_pkg_path(
    out_dir: &Path, stem: &str, version: &str, arch_label: &str, unsigned: bool,
) -> PathBuf {
    versioned_macos_path(out_dir, stem, version, arch_label, unsigned, "pkg")
}

/// Versioned deterministic updater `.tar.zst` output path (`<stem>-v<version>-<arch>.tar.zst`).
pub(crate) fn macos_tar_zst_path(
    out_dir: &Path, stem: &str, version: &str, arch_label: &str,
) -> PathBuf {
    versioned_macos_path(out_dir, stem, version, arch_label, false, "tar.zst")
}

/// Maps Rust/NVE arch labels to Apple `Distribution.xml` `hostArchitectures` tokens.
pub(crate) fn distribution_host_architectures(arch_label: &str) -> &'static str {
    match arch_label {
        "universal" => "arm64,x86_64",
        "x86_64" => "x86_64",
        _ => "arm64",
    }
}

/// Renders a non-relocatable `--component-plist` for `pkgbuild` so macOS Installer never silently
/// relocates updates into `~/Downloads` or `target/`.
pub(crate) fn render_macos_pkg_component_plist(app_bundle_name: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <array>\n\
         \x20 <dict>\n\
         \x20   <key>BundleHasStrictIdentifier</key>\n\
         \x20   <true/>\n\
         \x20   <key>BundleIsRelocatable</key>\n\
         \x20   <false/>\n\
         \x20   <key>BundleIsVersionChecked</key>\n\
         \x20   <true/>\n\
         \x20   <key>BundleOverwriteAction</key>\n\
         \x20   <string>upgrade</string>\n\
         \x20   <key>RootRelativeBundlePath</key>\n\
         \x20   <string>{}</string>\n\
         \x20 </dict>\n\
         </array>\n\
         </plist>\n",
        xml_escape(app_bundle_name),
    )
}

/// Renders a dual-domain (`~/Applications` + `/Applications`) `Distribution.xml` for
/// `productbuild`, honoring `LSMinimumSystemVersion` and target host architectures.
pub(crate) fn render_macos_pkg_distribution_xml(
    display_name: &str, bundle_id: &str, version: &str,
    min_macos: &str, arch_label: &str, component_pkg_filename: &str,
) -> String {
    let host_arches = distribution_host_architectures(arch_label);
    let esc_id = xml_escape(bundle_id);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <installer-gui-script minSpecVersion=\"2\">\n\
         \x20 <title>{}</title>\n\
         \x20 <options customize=\"never\" require-scripts=\"false\" hostArchitectures=\"{host_arches}\"/>\n\
         \x20 <domains enable_anywhere=\"false\" enable_currentUserHome=\"true\" enable_localSystem=\"true\"/>\n\
         \x20 <volume-check><allowed-os-versions><os-version min=\"{}\"/></allowed-os-versions></volume-check>\n\
         \x20 <choices-outline><line choice=\"default\"><line choice=\"{esc_id}\"/></line></choices-outline>\n\
         \x20 <choice id=\"default\"/>\n\
         \x20 <choice id=\"{esc_id}\" visible=\"false\"><pkg-ref id=\"{esc_id}\"/></choice>\n\
         \x20 <pkg-ref id=\"{esc_id}\" version=\"{}\" onConclusion=\"none\">{}</pkg-ref>\n\
         </installer-gui-script>\n",
        xml_escape(display_name),
        xml_escape(min_macos),
        xml_escape(version),
        xml_escape(&url_encode_component(component_pkg_filename)),
    )
}

/// Builds the `pkgbuild` command creating the component `.pkg`.
pub(crate) fn build_macos_pkgbuild_command(
    stage_root: &Path, component_plist: &Path, bundle_id: &str, version: &str,
    install_location: &str, scripts_dir: Option<&Path>, component_pkg: &Path,
) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("pkgbuild");
    cmd.args([
        "--root", &stage_root.display().to_string(),
        "--component-plist", &component_plist.display().to_string(),
        "--identifier", bundle_id, "--version", version, "--install-location", install_location,
    ]);
    if let Some(scripts) = scripts_dir {
        cmd.args(["--scripts", &scripts.display().to_string()]);
    }
    cmd.arg(component_pkg.display().to_string());
    cmd
}

/// Builds the `productbuild` command wrapping the component `.pkg` with `Distribution.xml`.
pub(crate) fn build_macos_productbuild_command(
    distribution_xml: &Path, package_path: &Path, output_pkg: &Path,
) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("productbuild");
    cmd.args([
        "--distribution", &distribution_xml.display().to_string(),
        "--package-path", &package_path.display().to_string(),
        &output_pkg.display().to_string(),
    ]);
    cmd
}

/// Builds the `productsign` + `pkgutil --check-signature` commands for signed `.pkg` installers.
pub(crate) fn build_macos_productsign_commands(
    installer_identity: &str, timestamp: bool, keychain: Option<&Path>,
    unsigned_pkg: &Path, signed_pkg: &Path,
) -> Vec<ResolvedCommand> {
    let mut sign = ResolvedCommand::new("productsign");
    sign.args(["--sign", installer_identity]);
    if timestamp {
        sign.arg("--timestamp");
    }
    if let Some(kc) = keychain {
        sign.args(["--keychain", &kc.display().to_string()]);
    }
    sign.args([unsigned_pkg.display().to_string(), signed_pkg.display().to_string()]);
    let mut verify = ResolvedCommand::new("pkgutil");
    verify.args(["--check-signature", &signed_pkg.display().to_string()]);
    vec![sign, verify]
}

/// Inputs for packaging a macOS `.app` bundle into a `.pkg` product installer.
pub(crate) struct MacosPkgSpec<'a> {
    pub out_dir: &'a Path,
    pub manifest_dir: &'a Path,
    pub manifest: &'a NvManifest,
    pub info: &'a ManifestAppInfo,
    pub app_bundle: &'a Path,
    pub bundle_id: &'a str,
    pub arch_label: &'a str,
    pub pkg_path: &'a Path,
    pub signing: &'a ResolvedAppleSigning,
    pub installer_identity: Option<&'a str>,
}

/// Packages a macOS `.app` bundle into a non-relocatable dual-domain `.pkg` via `pkgbuild` +
/// `productbuild`, optionally signing with `productsign` and notarizing/stapling.
pub(crate) fn package_macos_pkg(spec: &MacosPkgSpec<'_>) -> Result<PathBuf, String> {
    let app_bundle_name = spec
        .app_bundle
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("invalid app bundle path '{}'", spec.app_bundle.display()))?;
    let install_location = spec
        .manifest
        .package
        .macos
        .pkg_install_location
        .as_deref()
        .unwrap_or(DEFAULT_MACOS_PKG_INSTALL_LOCATION);
    let scripts_dir =
        spec.manifest.package.macos.pkg_scripts_dir.as_deref().map(|r| spec.manifest_dir.join(r));
    if let Some(ref dir) = scripts_dir
        && !dir.is_dir()
    {
        return Err(format!("macOS .pkg scripts directory does not exist: '{}'", dir.display()));
    }
    if spec.signing.notarize.is_some() && spec.installer_identity.is_none() {
        return Err(format!(
            "macOS .pkg notarization requires a Developer ID Installer identity; configure `[package.macos].pkg_identity_env` or set `{DEFAULT_MACOS_PKG_IDENTITY_ENV}`"
        ));
    }

    let work_dir = spec.out_dir.join(format!(".pkg-work-{}", std::process::id()));
    let stage_root = work_dir.join("root");
    if work_dir.exists() {
        let _ = fs::remove_dir_all(&work_dir);
    }
    fs::create_dir_all(&stage_root)
        .map_err(|e| format!("failed to create '{}': {e}", stage_root.display()))?;

    let result = (|| -> Result<(), String> {
        let staged_app = stage_root.join(app_bundle_name);
        run_checked("ditto", &[spec.app_bundle.display().to_string(), staged_app.display().to_string()])?;

        let component_plist = work_dir.join("component.plist");
        fs::write(&component_plist, render_macos_pkg_component_plist(app_bundle_name))
            .map_err(|e| format!("failed to write '{}': {e}", component_plist.display()))?;
        if cfg!(target_os = "macos") {
            run_checked("plutil", &["-lint".to_owned(), component_plist.display().to_string()])?;
        }

        let comp_name = format!("{}-component.pkg", resolved_artifact_stem(spec.manifest, spec.info));
        let comp_pkg = work_dir.join(&comp_name);
        let empty_env = BTreeMap::new();
        let pb = build_macos_pkgbuild_command(
            &stage_root, &component_plist, spec.bundle_id, &spec.info.package_version,
            install_location, scripts_dir.as_deref(), &comp_pkg,
        );
        run_resolved_command(&pb, &empty_env)?;

        let dist_xml = work_dir.join("Distribution.xml");
        let dist_body = render_macos_pkg_distribution_xml(
            &spec.manifest.resolved_name(spec.info), spec.bundle_id, &spec.info.package_version,
            &spec.manifest.apple.min_macos, spec.arch_label, &comp_name,
        );
        fs::write(&dist_xml, dist_body)
            .map_err(|e| format!("failed to write '{}': {e}", dist_xml.display()))?;

        if let Some(parent) = spec.pkg_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        if spec.pkg_path.exists() {
            let _ = fs::remove_file(spec.pkg_path);
        }

        if let Some(installer_id) = spec.installer_identity {
            let unsigned_product = work_dir.join("product-unsigned.pkg");
            run_resolved_command(
                &build_macos_productbuild_command(&dist_xml, &work_dir, &unsigned_product),
                &empty_env,
            )?;
            let (timestamp, keychain) = match &spec.signing.mode {
                ResolvedAppleMode::Certificate { timestamp, keychain, .. } => {
                    (*timestamp, keychain.as_deref())
                }
                _ => (true, None),
            };
            for cmd in &build_macos_productsign_commands(
                installer_id, timestamp, keychain, &unsigned_product, spec.pkg_path,
            ) {
                run_resolved_command(cmd, &empty_env)?;
            }
            if let Some(ref notarize) = spec.signing.notarize {
                println!("==> Submitting {} for Apple notarization...", spec.pkg_path.display());
                for cmd in &build_apple_dmg_notarize_commands(notarize, spec.pkg_path) {
                    run_resolved_command(cmd, &empty_env)?;
                }
            }
        } else {
            run_resolved_command(
                &build_macos_productbuild_command(&dist_xml, &work_dir, spec.pkg_path),
                &empty_env,
            )?;
        }
        Ok(())
    })();

    let _ = fs::remove_dir_all(&work_dir);
    result?;
    Ok(spec.pkg_path.to_path_buf())
}

/// Writes a deterministic `.tar.zst` updater archive containing `<Executable>.app/...` so
/// `.nvdelta` zstd binary patches work bit-for-bit across releases.
pub(crate) fn package_macos_tar_zst(app_bundle: &Path, dest: &Path) -> Result<PathBuf, String> {
    if !app_bundle.is_dir() {
        return Err(format!("macOS .app bundle does not exist: '{}'", app_bundle.display()));
    }
    let bundle_name = app_bundle
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("invalid .app bundle path '{}'", app_bundle.display()))?;
    let mut inner = Vec::new();
    collect_dir_entries_recursive(app_bundle, app_bundle, &mut inner)?;
    let mut entries = Vec::with_capacity(inner.len() + 1);
    entries.push(ArchiveEntry { path: bundle_name.to_owned(), mode: 0o755, kind: ArchiveEntryKind::Directory });
    for entry in inner {
        entries.push(ArchiveEntry { path: format!("{bundle_name}/{}", entry.path), mode: entry.mode, kind: entry.kind });
    }
    write_tar_zst_entries(&entries, dest, DEFAULT_ZSTD_LEVEL)?;
    Ok(dest.to_path_buf())
}

/// Inputs for unified macOS packaging (`.app`, `.dmg`, `.pkg`, `.tar.zst`, optional `lipo`).
pub(crate) struct MacosPackageSpec<'a> {
    pub out_dir: &'a Path,
    pub manifest_dir: &'a Path,
    pub manifest: &'a NvManifest,
    pub info: &'a ManifestAppInfo,
    pub shell: HostShell,
    pub shell_binary: &'a Path,
    /// Optional multi-arch Mach-O slice binaries assembled via `lipo` before bundling.
    pub universal_inputs: Option<&'a [PathBuf]>,
    pub app_dylib: Option<&'a Path>,
    pub build_number: Option<&'a str>,
    pub strip_symbols: bool,
    pub formats: &'a [PackageFormat],
    pub signing: &'a ResolvedAppleSigning,
    pub pkg_installer_identity: Option<&'a str>,
    pub channel: &'a str,
}

/// Output produced by [`package_macos`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MacosPackageOutput {
    pub app_bundle: PathBuf,
    pub dmg_path: Option<PathBuf>,
    pub pkg_path: Option<PathBuf>,
    pub tar_zst_path: Option<PathBuf>,
    pub artifacts: Vec<PackageArtifact>,
    pub manifest_path: PathBuf,
}

/// Formats the deterministic dry-run plan for unified macOS packaging.
pub(crate) fn format_macos_package_plan(spec: &MacosPackageSpec<'_>) -> String {
    let exe = spec.manifest.resolved_executable(spec.info);
    let stem = resolved_artifact_stem(spec.manifest, spec.info);
    let bundle_id = macos_bundle_id(spec.manifest, spec.info, spec.shell);
    let arch = if spec.universal_inputs.is_some() {
        "universal"
    } else {
        macos_arch_label(Some(spec.shell_binary))
    };
    let app_signed = matches!(spec.signing.mode, ResolvedAppleMode::Certificate { .. });
    let app_bundle = spec.out_dir.join(format!("{exe}.app"));
    let auto_install =
        spec.formats.contains(&PackageFormat::Dmg) && should_enable_dmg_auto_install(spec.manifest);
    let mut out = format!(
        "macOS Packaging Plan ({stem} v{}, arch={arch})\n  bundle    {} (id={bundle_id}, auto_install_from_dmg={auto_install})\n",
        spec.info.package_version,
        app_bundle.display(),
    );
    if let Some(slices) = spec.universal_inputs
        && let Ok(cmd) = build_lipo_create_command(slices, &spec.out_dir.join(".lipo").join(&exe))
    {
        out.push_str(&format!("  lipo      {}\n", cmd.format_redacted()));
    }
    if spec.formats.contains(&PackageFormat::Dmg) {
        let dmg = macos_dmg_path(spec.out_dir, &stem, &spec.info.package_version, arch, !app_signed);
        let vol = resolved_dmg_volume_name(spec.manifest, spec.info);
        let rw = spec.out_dir.join(".dmg-work/rw.dmg");
        out.push_str(&format!(
            "  dmg       {} (volume={vol}, auto_install={auto_install})\n  cmd       {}\n  cmd       {}\n",
            dmg.display(),
            build_macos_dmg_create_command(&spec.out_dir.join(".dmg-work/stage"), &vol, &rw).format_redacted(),
            build_macos_dmg_convert_command(&rw, &dmg).format_redacted(),
        ));
    }
    if spec.formats.contains(&PackageFormat::Pkg) {
        let pkg_signed = spec.pkg_installer_identity.is_some();
        let pkg = macos_pkg_path(spec.out_dir, &stem, &spec.info.package_version, arch, !pkg_signed);
        let loc = spec
            .manifest
            .package
            .macos
            .pkg_install_location
            .as_deref()
            .unwrap_or(DEFAULT_MACOS_PKG_INSTALL_LOCATION);
        let scripts = spec.manifest.package.macos.pkg_scripts_dir.as_deref().map(|r| spec.manifest_dir.join(r));
        let work = spec.out_dir.join(".pkg-work");
        let comp = work.join(format!("{stem}-component.pkg"));
        let pb = build_macos_pkgbuild_command(
            &work.join("root"), &work.join("component.plist"), &bundle_id, &spec.info.package_version,
            loc, scripts.as_deref(), &comp,
        );
        let unsigned_target = if pkg_signed { work.join("product-unsigned.pkg") } else { pkg.clone() };
        let prod = build_macos_productbuild_command(&work.join("Distribution.xml"), &work, &unsigned_target);
        out.push_str(&format!(
            "  pkg       {} (install_location={loc}, min_macos={})\n  cmd       {}\n  cmd       {}\n",
            pkg.display(), spec.manifest.apple.min_macos, pb.format_redacted(), prod.format_redacted(),
        ));
        if let Some(id) = spec.pkg_installer_identity {
            for cmd in build_macos_productsign_commands(id, true, None, &unsigned_target, &pkg) {
                out.push_str(&format!("  cmd       {}\n", cmd.format_redacted()));
            }
        }
        if let Some(ref notarize) = spec.signing.notarize {
            for cmd in build_apple_dmg_notarize_commands(notarize, &pkg) {
                out.push_str(&format!("  cmd       {}\n", cmd.format_redacted()));
            }
        }
    }
    if spec.formats.contains(&PackageFormat::TarZst) {
        let tar_zst = macos_tar_zst_path(spec.out_dir, &stem, &spec.info.package_version, arch);
        out.push_str(&format!("  tar.zst   {} (deterministic zstd-{DEFAULT_ZSTD_LEVEL})\n", tar_zst.display()));
    }
    out.push_str(&format!("  manifest  {}\n", spec.out_dir.join(PACKAGE_ARTIFACTS_FILENAME).display()));
    out
}

/// Executes unified macOS packaging for all requested formats and updates `package-artifacts.json`.
pub(crate) fn package_macos(spec: &MacosPackageSpec<'_>) -> Result<MacosPackageOutput, String> {
    fs::create_dir_all(spec.out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", spec.out_dir.display()))?;
    let exe = spec.manifest.resolved_executable(spec.info);
    let stem = resolved_artifact_stem(spec.manifest, spec.info);
    let assembled_universal;
    let effective_binary: &Path = if let Some(slices) = spec.universal_inputs {
        let fat_path = spec.out_dir.join(format!(".lipo-{}", std::process::id())).join(&exe);
        assembled_universal = assemble_universal_binary(slices, &fat_path)?;
        &assembled_universal
    } else {
        spec.shell_binary
    };
    let arch = macos_arch_label(Some(effective_binary));
    let app_signed = matches!(spec.signing.mode, ResolvedAppleMode::Certificate { .. });
    let (has_dmg, has_pkg, has_tar_zst) = (
        spec.formats.contains(&PackageFormat::Dmg),
        spec.formats.contains(&PackageFormat::Pkg),
        spec.formats.contains(&PackageFormat::TarZst),
    );
    let auto_install = has_dmg && should_enable_dmg_auto_install(spec.manifest);

    let bundle = package_macos_app_bundle(&MacosBundleSpec {
        out_dir: spec.out_dir, manifest_dir: spec.manifest_dir, manifest: spec.manifest,
        info: spec.info, shell: spec.shell, shell_binary: effective_binary,
        app_dylib: spec.app_dylib, build_number: spec.build_number,
        strip_symbols: spec.strip_symbols, signing: spec.signing,
        auto_install_from_dmg: auto_install, skip_notarize: has_dmg || has_pkg,
    })?;
    if spec.universal_inputs.is_some()
        && let Some(parent) = effective_binary.parent()
    {
        let _ = fs::remove_dir_all(parent);
    }

    let mut artifacts = Vec::new();
    if spec.formats.contains(&PackageFormat::App) {
        artifacts.push(PackageArtifact::from_path(
            PackageFormat::App, "macos", arch, &bundle.app_bundle, app_signed, None,
        )?);
    }
    let dmg_path = if has_dmg {
        let target_dmg = macos_dmg_path(spec.out_dir, &stem, &spec.info.package_version, arch, !app_signed);
        let dmg = package_macos_dmg(&MacosDmgSpec {
            out_dir: spec.out_dir, manifest_dir: spec.manifest_dir, manifest: spec.manifest,
            info: spec.info, app_bundle: &bundle.app_bundle, signing: spec.signing,
            dmg_path: Some(&target_dmg), auto_install,
        })?;
        artifacts.push(PackageArtifact::from_path(
            PackageFormat::Dmg, "macos", arch, &dmg.dmg_path, app_signed, None,
        )?);
        Some(dmg.dmg_path)
    } else {
        None
    };
    let pkg_path = if has_pkg {
        let pkg_signed = spec.pkg_installer_identity.is_some();
        let target_pkg = macos_pkg_path(spec.out_dir, &stem, &spec.info.package_version, arch, !pkg_signed);
        let built = package_macos_pkg(&MacosPkgSpec {
            out_dir: spec.out_dir, manifest_dir: spec.manifest_dir, manifest: spec.manifest,
            info: spec.info, app_bundle: &bundle.app_bundle, bundle_id: &bundle.bundle_id,
            arch_label: arch, pkg_path: &target_pkg, signing: spec.signing,
            installer_identity: spec.pkg_installer_identity,
        })?;
        artifacts.push(PackageArtifact::from_path(
            PackageFormat::Pkg, "macos", arch, &built, pkg_signed, None,
        )?);
        Some(built)
    } else {
        None
    };
    let tar_zst_path = if has_tar_zst {
        let target_tar = macos_tar_zst_path(spec.out_dir, &stem, &spec.info.package_version, arch);
        let built = package_macos_tar_zst(&bundle.app_bundle, &target_tar)?;
        artifacts.push(PackageArtifact::from_path(
            PackageFormat::TarZst, "macos", arch, &built, app_signed, None,
        )?);
        Some(built)
    } else {
        None
    };

    let manifest_path = PackageManifest::upsert_and_write(
        spec.out_dir, &spec.manifest.resolved_name(spec.info), &bundle.bundle_id,
        &spec.info.package_version, spec.channel, &artifacts,
    )?;
    Ok(MacosPackageOutput {
        app_bundle: bundle.app_bundle, dmg_path, pkg_path, tar_zst_path, artifacts, manifest_path,
    })
}
