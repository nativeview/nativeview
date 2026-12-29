//! Unified iOS archive, export, App Clip validation, and simulator `.app.zip` packager
//! shared by `nv build -t ios`, `nv package -t ios`, and `--companion`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};
use nativeview_codegen::xml_escape;

use super::archive::{collect_dir_entries_recursive, ArchiveEntryKind};
use super::zip::{write_zip_entries, ZipCompression, ZipEntryInput};
use super::{
    resolved_artifact_stem, PackageArtifact, PackageFormat, PackageManifest,
    PACKAGE_ARTIFACTS_FILENAME,
};
use crate::build::apple::ios_bundle::{directory_size_bytes, report_app_clip_size};
use crate::build::apple::ios_device::{AscAuthKey, IosExportMethod};
use crate::build::apple::macos_bundle::run_checked;
use crate::build::signing::{resolve_first_env, run_resolved_command, EnvLookup, ResolvedCommand};

/// Apple's uncompressed App Clip limit for physical invocations (QR, NFC, App Clip Codes).
pub(crate) const APP_CLIP_PHYSICAL_LIMIT_BYTES: u64 = 15 * 1024 * 1024;
/// Apple's uncompressed App Clip limit for digital invocations (Safari, Messages, Maps).
pub(crate) const APP_CLIP_DIGITAL_LIMIT_BYTES: u64 = 50 * 1024 * 1024;

/// Resolved signing inputs for `xcodebuild archive` and `xcodebuild -exportArchive`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosArchiveSigningOptions {
    pub team_id: String,
    pub export_method: IosExportMethod,
    /// Provisioning profile specifier (UUID or Name) for Manual signing when a
    /// `.mobileprovision` profile is supplied (`NV_SIGN_APPLE_PROVISIONING_PROFILE`).
    pub provisioning_profile_specifier: Option<String>,
    /// Optional code-signing identity (e.g. `"Apple Distribution: ..."`) for Manual signing.
    pub code_sign_identity: Option<String>,
    /// Optional App Store Connect API key for Automatic signing in headless CI.
    pub asc_auth_key: Option<AscAuthKey>,
}

impl IosArchiveSigningOptions {
    /// Returns `true` when archiving should defer Apple signing to `xcodebuild -exportArchive`
    /// (Automatic Cloud Signing via an App Store Connect API key). Archiving unsigned with
    /// post-archive ad-hoc entitlement stamping avoids minting an ephemeral `"Apple Development:
    /// Created via API"` certificate on every CI run.
    #[must_use]
    pub(crate) fn defers_signing_to_export(&self) -> bool {
        self.provisioning_profile_specifier.is_none() && self.asc_auth_key.is_some()
    }
}
/// Output `.ipa` path (`<stem>-v<version>.ipa`).
pub(crate) fn ios_ipa_path(out_dir: &Path, stem: &str, version: &str) -> PathBuf {
    out_dir.join(format!("{stem}-v{version}.ipa"))
}

/// Output `.app.zip` path for `ios-sim` builds (`<stem>-v<version>-ios-sim.app.zip`).
pub(crate) fn ios_sim_zip_path(out_dir: &Path, stem: &str, version: &str) -> PathBuf {
    out_dir.join(format!("{stem}-v{version}-ios-sim.app.zip"))
}

pub(super) fn plist_string_value(xml: &str, key: &str) -> Option<String> {
    let key_tag = format!("<key>{key}</key>");
    let after_key = xml.split_once(&key_tag)?.1;
    let after_open = after_key.trim_start().strip_prefix("<string>")?;
    let val = after_open.split_once("</string>")?.0.trim();
    if val.is_empty() {
        return None;
    }
    Some(
        val.replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'"),
    )
}

/// Extracts the provisioning profile `UUID` (or `Name` fallback) from the embedded XML plist
/// inside a CMS-signed `.mobileprovision` file without shelling out to `security`.
pub(crate) fn parse_mobileprovision_specifier(bytes: &[u8]) -> Option<String> {
    let start = bytes.windows(6).position(|w| w == b"<plist")?;
    let end_tag = b"</plist>";
    let rel_end = bytes[start..].windows(end_tag.len()).position(|w| w == end_tag)?;
    let xml = std::str::from_utf8(&bytes[start..start + rel_end + end_tag.len()]).ok()?;
    plist_string_value(xml, "UUID").or_else(|| plist_string_value(xml, "Name"))
}

/// Resolves a Manual signing provisioning profile specifier from
/// `NV_SIGN_APPLE_PROVISIONING_PROFILE_SPECIFIER` or by parsing a `.mobileprovision` file.
pub(crate) fn resolve_provisioning_profile_specifier(
    profile_path: Option<&Path>,
    env: &dyn EnvLookup,
) -> Option<String> {
    if let Some((_, explicit)) =
        resolve_first_env(env, &["NV_SIGN_APPLE_PROVISIONING_PROFILE_SPECIFIER"])
    {
        return Some(explicit);
    }
    let path = profile_path?;
    if let Ok(bytes) = fs::read(path)
        && let Some(spec) = parse_mobileprovision_specifier(&bytes)
    {
        return Some(spec);
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("mobileprovision") || ext.eq_ignore_ascii_case("provisionprofile") {
        path.file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).map(str::to_owned)
    } else {
        Some(path.display().to_string())
    }
}

/// Resolves an App Store Connect API key from standard CLI/CI environment variables.
pub(crate) fn resolve_ios_asc_auth_key(env: &dyn EnvLookup) -> Option<AscAuthKey> {
    let (_, key_path) = resolve_first_env(
        env,
        &["NV_ASC_KEY_PATH", "APP_STORE_CONNECT_KEY_PATH", "APPLE_ASC_API_KEY_PATH", "NV_SIGN_APPLE_API_KEY_PATH"],
    )?;
    let (_, key_id) = resolve_first_env(
        env,
        &["NV_ASC_KEY_ID", "APP_STORE_CONNECT_KEY_ID", "APPLE_ASC_API_KEY_ID", "NV_SIGN_APPLE_API_KEY_ID"],
    )?;
    let (_, issuer_id) = resolve_first_env(
        env,
        &["NV_ASC_ISSUER_ID", "APP_STORE_CONNECT_ISSUER_ID", "APPLE_ASC_API_ISSUER", "NV_SIGN_APPLE_API_ISSUER"],
    )?;
    Some(AscAuthKey { key_path: PathBuf::from(key_path), key_id, issuer_id })
}

/// Renders an Apple `ExportOptions.plist` for `xcodebuild -exportArchive`, supporting both
/// Automatic and Manual signing (`provisioningProfiles`), `export`/`upload`, and TestFlight
/// internal-testing-only (`testFlightInternalTestingOnly`).
pub(crate) fn render_ios_export_options_plist(
    method: IosExportMethod,
    upload: bool,
    team_id: Option<&str>,
    bundle_id: Option<&str>,
    provisioning_profile_specifier: Option<&str>,
    testflight_internal_only: bool,
) -> String {
    let destination = if upload { "upload" } else { "export" };
    let manual = provisioning_profile_specifier.is_some();
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \x20 <key>destination</key>\n\
         \x20 <string>{destination}</string>\n\
         \x20 <key>method</key>\n\
         \x20 <string>{}</string>\n\
         \x20 <key>signingStyle</key>\n\
         \x20 <string>{}</string>\n\
         \x20 <key>stripSwiftSymbols</key>\n\
         \x20 <true/>\n",
        xml_escape(method.as_str()),
        if manual { "manual" } else { "automatic" },
    );
    if let Some(tid) = team_id.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("  <key>teamID</key>\n  <string>{}</string>\n", xml_escape(tid)));
    }
    if let (Some(bid), Some(profile)) = (
        bundle_id.map(str::trim).filter(|s| !s.is_empty()),
        provisioning_profile_specifier.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        out.push_str(&format!(
            "  <key>provisioningProfiles</key>\n\
             \x20 <dict>\n\
             \x20   <key>{}</key>\n\
             \x20   <string>{}</string>\n\
             \x20 </dict>\n",
            xml_escape(bid),
            xml_escape(profile),
        ));
    }
    if method == IosExportMethod::AppStoreConnect {
        out.push_str(
            "  <key>manageAppVersionAndBuildNumber</key>\n\
             \x20 <false/>\n\
             \x20 <key>uploadSymbols</key>\n\
             \x20 <true/>\n",
        );
        if testflight_internal_only {
            out.push_str("  <key>testFlightInternalTestingOnly</key>\n  <true/>\n");
        }
    }
    out.push_str("</dict>\n</plist>\n");
    out
}

pub(crate) fn push_asc_auth_flags(cmd: &mut ResolvedCommand, auth: Option<&AscAuthKey>) {
    if let Some(auth) = auth {
        cmd.args([
            "-authenticationKeyPath", &auth.key_path.display().to_string(),
            "-authenticationKeyID", &auth.key_id,
            "-authenticationKeyIssuerID", &auth.issuer_id,
        ]);
    }
}

/// Builds the `xcodebuild archive` command supporting Automatic (with optional ASC API key) and
/// Manual (`PROVISIONING_PROFILE_SPECIFIER` + `CODE_SIGN_IDENTITY`) signing.
pub(crate) fn build_ios_archive_command(
    xcodeproj: &Path, scheme: &str, configuration: &str, derived_data: Option<&Path>,
    archive_path: &Path, signing: &IosArchiveSigningOptions,
) -> ResolvedCommand {
    build_ios_archive_command_for(xcodeproj, scheme, configuration, derived_data, archive_path, signing, false)
}

/// Builds `xcodebuild archive`, adding `SKIP_INSTALL=NO` only when `standalone_app_clip` is true
/// (so Xcode installs `Products/Applications/<Clip>.app` while embedded Clips keep `SKIP_INSTALL = YES`).
pub(crate) fn build_ios_archive_command_for(
    xcodeproj: &Path, scheme: &str, configuration: &str, derived_data: Option<&Path>,
    archive_path: &Path, signing: &IosArchiveSigningOptions, standalone_app_clip: bool,
) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("xcodebuild");
    cmd.args([
        "-project", &xcodeproj.display().to_string(),
        "-scheme", scheme, "-configuration", configuration,
        "-sdk", "iphoneos", "-destination", "generic/platform=iOS",
    ]);
    if let Some(dd) = derived_data { cmd.args(["-derivedDataPath", &dd.display().to_string()]); }
    cmd.args(["-archivePath", &archive_path.display().to_string()]);
    if let Some(ref profile) = signing.provisioning_profile_specifier {
        let identity = signing.code_sign_identity.as_deref().unwrap_or("Apple Distribution");
        cmd.args([
            "CODE_SIGN_STYLE=Manual",
            &format!("PROVISIONING_PROFILE_SPECIFIER={profile}"),
            &format!("CODE_SIGN_IDENTITY={identity}"),
        ]);
    } else if signing.defers_signing_to_export() {
        cmd.arg("CODE_SIGNING_ALLOWED=NO");
    } else {
        cmd.arg("-allowProvisioningUpdates");
    }
    if standalone_app_clip { cmd.arg("SKIP_INSTALL=NO"); }
    cmd.args([&format!("DEVELOPMENT_TEAM={}", signing.team_id), "NV_SKIP_CARGO_PHASE=1", "archive"]);
    cmd
}

/// Builds the child environment for `xcodebuild` invocations with `/usr/bin` (and standard macOS
/// system directories) first in `PATH`, keeping user/Homebrew directories behind them.
/// Prevents Xcode's `/usr/bin/rsync -8aPhhE` during `-exportArchive` from spawning a non-system
/// GNU `rsync` (e.g. Homebrew) as its `--server` process, which rejects `--extended-attributes`
/// and fails packaging with `IDEDistributionCreateIPAStep: Copy failed`.
pub(crate) fn xcodebuild_child_env(current_path: Option<&str>) -> BTreeMap<String, String> {
    let mut dirs: Vec<&str> = vec!["/usr/bin", "/bin", "/usr/sbin", "/sbin"];
    if let Some(raw) = current_path {
        for entry in raw.split(':').filter(|s| !s.is_empty()) {
            if !dirs.contains(&entry) {
                dirs.push(entry);
            }
        }
    }
    BTreeMap::from([("PATH".to_owned(), dirs.join(":"))])
}

/// Builds the `xcodebuild -exportArchive` command emitting an `.ipa` (or uploading to ASC).
pub(crate) fn build_ios_export_archive_command(
    archive_path: &Path,
    export_options_plist: &Path,
    export_dir: Option<&Path>,
    signing: &IosArchiveSigningOptions,
) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("xcodebuild");
    cmd.args([
        "-exportArchive",
        "-archivePath", &archive_path.display().to_string(),
        "-exportOptionsPlist", &export_options_plist.display().to_string(),
    ]);
    if let Some(dir) = export_dir {
        cmd.args(["-exportPath", &dir.display().to_string()]);
    }
    if signing.provisioning_profile_specifier.is_none() {
        cmd.arg("-allowProvisioningUpdates");
        push_asc_auth_flags(&mut cmd, signing.asc_auth_key.as_ref());
    }
    cmd
}

/// Builds the macOS `ditto` command archiving an `ios-sim` `.app` bundle into `.app.zip`.
pub(crate) fn build_ios_sim_zip_command(app_bundle: &Path, zip_path: &Path) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("ditto");
    cmd.args([
        "-c", "-k", "--sequesterRsrc", "--keepParent",
        &app_bundle.display().to_string(),
        &zip_path.display().to_string(),
    ]);
    cmd
}

/// Packages an `ios-sim` `.app` bundle into a deterministic pure-Rust `.app.zip` preserving the
/// top-level `<Executable>.app/` directory, Unix permissions, and symlinks.
pub(crate) fn package_ios_sim_zip_pure_rust(
    app_bundle: &Path,
    zip_path: &Path,
) -> Result<PathBuf, String> {
    if !app_bundle.is_dir() {
        return Err(format!("ios-sim .app bundle does not exist: '{}'", app_bundle.display()));
    }
    let bundle_name = app_bundle
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("invalid ios-sim .app bundle path '{}'", app_bundle.display()))?;
    let mut raw = Vec::new();
    collect_dir_entries_recursive(app_bundle, app_bundle, &mut raw)?;
    let mut entries = Vec::with_capacity(raw.len() + 1);
    entries.push(ZipEntryInput {
        path: format!("{bundle_name}/"),
        data: Vec::new(),
        unix_mode: 0o040_755,
        compression: ZipCompression::Store,
    });
    for entry in raw {
        let rel = format!("{bundle_name}/{}", entry.path);
        match entry.kind {
            ArchiveEntryKind::File(data) => entries.push(ZipEntryInput {
                path: rel,
                data,
                unix_mode: 0o100_000 | (entry.mode & 0o777),
                compression: ZipCompression::Deflate,
            }),
            ArchiveEntryKind::Directory => entries.push(ZipEntryInput {
                path: format!("{rel}/"),
                data: Vec::new(),
                unix_mode: 0o040_000 | (entry.mode & 0o777),
                compression: ZipCompression::Store,
            }),
            ArchiveEntryKind::Symlink(target) => entries.push(ZipEntryInput {
                path: rel,
                data: target.into_bytes(),
                unix_mode: 0o120_777,
                compression: ZipCompression::Store,
            }),
        }
    }
    write_zip_entries(&entries, zip_path)?;
    Ok(zip_path.to_path_buf())
}

/// Locates the exported `.ipa` inside `export_dir`, preferring `<scheme_name>.ipa`.
pub(crate) fn find_exported_ipa(export_dir: &Path, scheme_name: &str) -> Result<PathBuf, String> {
    let preferred = export_dir.join(format!("{scheme_name}.ipa"));
    if preferred.is_file() {
        return Ok(preferred);
    }
    let mut ipas: Vec<PathBuf> = fs::read_dir(export_dir)
        .map_err(|e| format!("failed to read iOS export directory '{}': {e}", export_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("ipa"))
        .collect();
    ipas.sort();
    ipas.into_iter().next().ok_or_else(|| {
        format!(
            "xcodebuild -exportArchive succeeded but no .ipa file was found in '{}'",
            export_dir.display()
        )
    })
}

/// Structured result of validating an archived iOS App Clip bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppClipValidation {
    pub clip_bundle: PathBuf,
    pub uncompressed_bytes: u64,
    pub within_physical_limit: bool,
    pub within_digital_limit: bool,
}

/// Validates an archived iOS App Clip bundle (standalone `--app-clip` or embedded inside
/// `<Parent>.app/AppClips/<ClipExe>.app`), verifying `Info.plist` and reporting uncompressed size.
pub(crate) fn validate_archived_app_clip(
    archived_app: &Path,
    clip_exe: &str,
    standalone_clip: bool,
) -> Result<Option<AppClipValidation>, String> {
    let clip_bundle = if standalone_clip {
        archived_app.to_path_buf()
    } else {
        archived_app.join("AppClips").join(format!("{clip_exe}.app"))
    };
    if !clip_bundle.is_dir() {
        if standalone_clip {
            return Err(format!("App Clip bundle was not found in archive at '{}'", clip_bundle.display()));
        }
        return Ok(None);
    }
    if !clip_bundle.join("Info.plist").is_file() {
        return Err(format!("App Clip bundle '{}' is missing Info.plist", clip_bundle.display()));
    }
    let uncompressed_bytes = directory_size_bytes(&clip_bundle);
    report_app_clip_size(&clip_bundle);
    Ok(Some(AppClipValidation {
        clip_bundle,
        uncompressed_bytes,
        within_physical_limit: uncompressed_bytes <= APP_CLIP_PHYSICAL_LIMIT_BYTES,
        within_digital_limit: uncompressed_bytes <= APP_CLIP_DIGITAL_LIMIT_BYTES,
    }))
}

/// Inputs for unified `xcodebuild archive` + optional `-exportArchive`.
pub(crate) struct IosArchiveExportSpec<'a> {
    pub out_dir: &'a Path,
    pub xcodeproj_dir: &'a Path,
    pub scheme_name: &'a str,
    pub configuration: &'a str,
    pub derived_data: Option<&'a Path>,
    pub bundle_id: &'a str,
    pub clip_exe: Option<&'a str>,
    pub standalone_app_clip: bool,
    pub signing: &'a IosArchiveSigningOptions,
    /// When `true`, runs `-exportArchive` (to `export_dir` or uploading directly to ASC).
    pub run_export: bool,
    /// When `true` (and `run_export` is `true`), sets `destination = upload` in ExportOptions.plist.
    pub upload: bool,
    /// When `true` on `AppStoreConnect` exports, emits `testFlightInternalTestingOnly = true`.
    pub testflight_internal_only: bool,
    /// Directory name under `out_dir` where `.ipa` is exported when `upload == false`.
    pub export_dir_name: &'a str,
}

/// Output produced by [`execute_ios_archive_and_export`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosArchiveExportOutput {
    pub archive_path: PathBuf,
    pub archived_app: PathBuf,
    pub export_dir: Option<PathBuf>,
    pub ipa_path: Option<PathBuf>,
    pub uploaded: bool,
    pub app_clip: Option<AppClipValidation>,
}

/// Executes `xcodebuild archive`, verifies the archived `.app` and optional App Clip, and runs
/// `xcodebuild -exportArchive` when requested.
pub(crate) fn execute_ios_archive_and_export(
    spec: &IosArchiveExportSpec<'_>,
) -> Result<IosArchiveExportOutput, String> {
    let archive_path = spec.out_dir.join(format!("{}.xcarchive", spec.scheme_name));
    if archive_path.exists() {
        fs::remove_dir_all(&archive_path)
            .map_err(|e| format!("failed to clean previous archive '{}': {e}", archive_path.display()))?;
    }
    println!(
        "==> Archiving {}.xcarchive via xcodebuild ({}, team={})...",
        spec.scheme_name, spec.configuration, spec.signing.team_id
    );
    let archive_cmd = build_ios_archive_command_for(
        spec.xcodeproj_dir, spec.scheme_name, spec.configuration, spec.derived_data,
        &archive_path, spec.signing, spec.standalone_app_clip,
    );
    let xcode_env = xcodebuild_child_env(std::env::var("PATH").ok().as_deref());
    run_resolved_command(&archive_cmd, &xcode_env).map_err(|e| {
        format!(
            "{e}\nTip: open '{}' in Xcode to inspect signing/provisioning or verify your Apple Team & Bundle ID ('{}').",
            spec.xcodeproj_dir.display(),
            spec.bundle_id
        )
    })?;

    if !archive_path.is_dir() {
        return Err(format!(
            "`xcodebuild archive` succeeded but expected archive was not found at '{}'",
            archive_path.display()
        ));
    }
    let archived_app =
        archive_path.join("Products").join("Applications").join(format!("{}.app", spec.scheme_name));
    if !archived_app.is_dir() {
        return Err(format!(
            "`xcodebuild archive` succeeded but expected app bundle was not found at '{}'",
            archived_app.display()
        ));
    }
    crate::build::apple::ios_device::validate_ios_device_bundle_distribution_eligibility(
        &archived_app,
    )?;
    if spec.configuration.eq_ignore_ascii_case("Release") {
        crate::build::hygiene::privacy::stage_framework_dsyms_into_xcarchive(
            spec.out_dir,
            &archive_path,
        )?;
        crate::build::hygiene::privacy::verify_archive_dsym_uuids(&archive_path)?;
    }
    let app_clip = if let Some(cexe) = spec.clip_exe {
        validate_archived_app_clip(&archived_app, cexe, spec.standalone_app_clip)?
    } else {
        None
    };
    if spec.signing.defers_signing_to_export() {
        super::ios_cloud_archive::stamp_archived_bundles_for_export(
            spec,
            &archived_app,
            app_clip.as_ref(),
        )?;
    }

    let mut export_dir_out = None;
    let mut ipa_path_out = None;
    let mut uploaded = false;
    if spec.run_export {
        let export_plist = spec.out_dir.join("ExportOptions.plist");
        let plist_xml = render_ios_export_options_plist(
            spec.signing.export_method,
            spec.upload,
            Some(&spec.signing.team_id),
            Some(spec.bundle_id),
            spec.signing.provisioning_profile_specifier.as_deref(),
            spec.testflight_internal_only,
        );
        fs::write(&export_plist, plist_xml)
            .map_err(|e| format!("failed to write '{}': {e}", export_plist.display()))?;
        if cfg!(target_os = "macos") {
            run_checked("plutil", &["-lint".to_owned(), export_plist.display().to_string()])?;
        }

        let export_dir = if spec.upload {
            println!("==> Uploading {}.xcarchive to App Store Connect via xcodebuild -exportArchive...", spec.scheme_name);
            None
        } else {
            let dir = spec.out_dir.join(spec.export_dir_name);
            if dir.exists() {
                fs::remove_dir_all(&dir)
                    .map_err(|e| format!("failed to clean previous export '{}': {e}", dir.display()))?;
            }
            println!(
                "==> Exporting {}.xcarchive (method={}) to {}...",
                spec.scheme_name,
                spec.signing.export_method.as_str(),
                dir.display()
            );
            Some(dir)
        };
        let export_cmd = build_ios_export_archive_command(
            &archive_path,
            &export_plist,
            export_dir.as_deref(),
            spec.signing,
        );
        run_resolved_command(&export_cmd, &xcode_env)
            .map_err(|e| format!("{e} (ExportOptions: '{}')", export_plist.display()))?;
        if spec.upload {
            uploaded = true;
        } else if let Some(dir) = export_dir {
            let ipa = find_exported_ipa(&dir, spec.scheme_name)?;
            crate::build::hygiene::privacy::validate_exported_ipa(&ipa)?;
            ipa_path_out = Some(ipa);
            export_dir_out = Some(dir);
        }
    }

    Ok(IosArchiveExportOutput {
        archive_path,
        archived_app,
        export_dir: export_dir_out,
        ipa_path: ipa_path_out,
        uploaded,
        app_clip,
    })
}

/// Optional iOS artifact paths passed to [`record_ios_package_manifest`].
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct IosManifestInputs<'a> {
    pub archive_path: Option<&'a Path>,
    pub ipa_path: Option<&'a Path>,
    pub sim_zip_path: Option<&'a Path>,
    pub signed: bool,
}

/// Emits `PackageArtifact` entries and updates `package-artifacts.json` for iOS outputs
/// (`.xcarchive`, `.ipa`, and/or `ios-sim` `.app.zip`).
pub(crate) fn record_ios_package_manifest(
    out_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    channel: &str,
    inputs: IosManifestInputs<'_>,
) -> Result<(Vec<PackageArtifact>, PathBuf), String> {
    let mut artifacts = Vec::new();
    if let Some(archive) = inputs.archive_path {
        artifacts.push(PackageArtifact::from_path(
            PackageFormat::Xcarchive, "ios", "arm64", archive, inputs.signed, None,
        )?);
    }
    if let Some(ipa) = inputs.ipa_path {
        artifacts.push(PackageArtifact::from_path(
            PackageFormat::Ipa, "ios", "arm64", ipa, inputs.signed, None,
        )?);
    }
    if let Some(zip) = inputs.sim_zip_path {
        artifacts.push(PackageArtifact::from_path(
            PackageFormat::SimZip, "ios-sim", std::env::consts::ARCH, zip, false, None,
        )?);
    }
    let manifest_path = PackageManifest::upsert_and_write(
        out_dir,
        &manifest.resolved_name(info),
        &manifest.resolved_id(info),
        &info.package_version,
        channel,
        &artifacts,
    )?;
    Ok((artifacts, manifest_path))
}

/// Formats a deterministic dry-run packaging plan for iOS (`.xcarchive`, `.ipa`, or `ios-sim` `.app.zip`).
pub(crate) fn format_ios_package_plan(
    out_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    xcodeproj: Option<&Path>,
    signing: Option<&IosArchiveSigningOptions>,
    sim_bundle: Option<&Path>,
) -> String {
    let exe = manifest.resolved_executable(info);
    let stem = resolved_artifact_stem(manifest, info);
    let mut out = format!("iOS Packaging Plan ({stem} v{})\n", info.package_version);
    if let (Some(proj), Some(sig)) = (xcodeproj, signing) {
        let archive = out_dir.join(format!("{exe}.xcarchive"));
        let plist = out_dir.join("ExportOptions.plist");
        let export_dir = out_dir.join("ipa-export");
        let ipa = ios_ipa_path(out_dir, &stem, &info.package_version);
        let style = if sig.provisioning_profile_specifier.is_some() { "manual" } else { "automatic" };
        let internal = if manifest.resolved_testflight_internal_only() { ", internal_only=true" } else { "" };
        out.push_str(&format!(
            "  signing   team={}, method={}, style={style}{internal}\n  archive   {}\n  ipa       {}\n  cmd       {}\n  cmd       {}\n",
            sig.team_id,
            sig.export_method.as_str(),
            archive.display(),
            ipa.display(),
            build_ios_archive_command(proj, &exe, "Release", None, &archive, sig).format_redacted(),
            build_ios_export_archive_command(&archive, &plist, Some(&export_dir), sig).format_redacted(),
        ));
    }
    if let Some(bundle) = sim_bundle {
        let zip = ios_sim_zip_path(out_dir, &stem, &info.package_version);
        out.push_str(&format!(
            "  sim-zip   {}\n  cmd       {}\n",
            zip.display(),
            build_ios_sim_zip_command(bundle, &zip).format_redacted(),
        ));
    }
    out.push_str(&format!("  manifest  {}\n", out_dir.join(PACKAGE_ARTIFACTS_FILENAME).display()));
    out
}
