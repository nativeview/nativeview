//! `xcodebuild` archive, export, upload, App Store Connect submission, and device build execution.
//!
//! Archive and `-exportArchive` execution delegates to the unified iOS packager in
//! `crate::build::package::ios`.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::asc_api::{submit_ios_build_to_app_store, AscSubmitRequest};
use super::super::ios_bundle::report_app_clip_size;
use super::config::{AscAuthKey, IosExportMethod};
use super::{IosDeviceBuildOptions, IosDeviceBuildOutput};
use crate::build::package::ios::{
    execute_ios_archive_and_export, IosArchiveExportSpec, IosArchiveSigningOptions,
};

fn push_asc_auth_args(args: &mut Vec<String>, auth: Option<&AscAuthKey>) {
    if let Some(auth) = auth {
        args.push("-authenticationKeyPath".to_owned());
        args.push(auth.key_path.display().to_string());
        args.push("-authenticationKeyID".to_owned());
        args.push(auth.key_id.clone());
        args.push("-authenticationKeyIssuerID".to_owned());
        args.push(auth.issuer_id.clone());
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_xcodebuild_archive_and_export(
    out_dir: &Path,
    xcodeproj_dir: &Path,
    scheme_name: &str,
    config: &str,
    resolved_team: &str,
    parent_bundle_id: &str,
    result_bundle_id: &str,
    clip_exe: Option<&str>,
    package_version: &str,
    app_store_id: Option<String>,
    testflight_internal_only: bool,
    framework_dir: Option<PathBuf>,
    team_id: Option<String>,
    opts: &IosDeviceBuildOptions,
) -> Result<IosDeviceBuildOutput, String> {
    let derived_data = out_dir.join("DerivedData");
    let effective_upload = opts.upload || opts.submit;
    let effective_export_method = if effective_upload {
        Some(IosExportMethod::AppStoreConnect)
    } else {
        opts.export_method
    };
    let signing = IosArchiveSigningOptions {
        team_id: resolved_team.to_owned(),
        export_method: effective_export_method.unwrap_or(IosExportMethod::AppStoreConnect),
        provisioning_profile_specifier: None,
        code_sign_identity: None,
        asc_auth_key: opts.asc_auth.clone(),
    };
    let exported = execute_ios_archive_and_export(&IosArchiveExportSpec {
        out_dir,
        xcodeproj_dir,
        scheme_name,
        configuration: config,
        derived_data: Some(&derived_data),
        bundle_id: result_bundle_id,
        clip_exe,
        standalone_app_clip: opts.app_clip,
        signing: &signing,
        run_export: effective_export_method.is_some(),
        upload: effective_upload,
        testflight_internal_only,
        export_dir_name: "export",
    })?;

    let mut submission_id = None;
    if opts.submit {
        let auth = opts.asc_auth.as_ref().ok_or_else(|| {
            "--submit requires App Store Connect API credentials (--asc-key-path, --asc-key-id, --asc-issuer-id or NV_ASC_* / APP_STORE_CONNECT_* env vars)".to_owned()
        })?;
        let effective_build_num = opts.build_number.as_deref().unwrap_or(package_version);
        let req = AscSubmitRequest::new(
            parent_bundle_id.to_owned(),
            app_store_id,
            package_version.to_owned(),
            effective_build_num.to_owned(),
        );
        let outcome = submit_ios_build_to_app_store(auth, &req)?;
        submission_id = Some(outcome.submission_id);
    }

    Ok(IosDeviceBuildOutput {
        xcodeproj_dir: xcodeproj_dir.to_path_buf(),
        app_bundle: Some(exported.archived_app),
        archive_path: Some(exported.archive_path),
        export_dir: exported.export_dir,
        ipa_path: exported.ipa_path,
        uploaded: exported.uploaded,
        submission_id,
        framework_dir,
        bundle_id: result_bundle_id.to_owned(),
        team_id,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_xcodebuild_device_build(
    out_dir: &Path,
    xcodeproj_dir: &Path,
    scheme_name: &str,
    config: &str,
    resolved_team: &str,
    result_bundle_id: &str,
    clip_exe: Option<&str>,
    framework_dir: Option<PathBuf>,
    team_id: Option<String>,
    opts: &IosDeviceBuildOptions,
) -> Result<IosDeviceBuildOutput, String> {
    let derived_data = out_dir.join("DerivedData");
    println!(
        "==> Building & signing {scheme_name}.app via xcodebuild ({config}, team={resolved_team})..."
    );
    let mut build_args = vec![
        "-project".to_owned(),
        xcodeproj_dir.display().to_string(),
        "-scheme".to_owned(),
        scheme_name.to_owned(),
        "-configuration".to_owned(),
        config.to_owned(),
        "-sdk".to_owned(),
        "iphoneos".to_owned(),
        "-destination".to_owned(),
        "generic/platform=iOS".to_owned(),
        "-derivedDataPath".to_owned(),
        derived_data.display().to_string(),
        "-allowProvisioningUpdates".to_owned(),
    ];
    push_asc_auth_args(&mut build_args, opts.asc_auth.as_ref());
    build_args.push(format!("DEVELOPMENT_TEAM={resolved_team}"));
    build_args.push("NV_SKIP_CARGO_PHASE=1".to_owned());
    build_args.push("build".to_owned());

    let status = Command::new("xcodebuild")
        .args(&build_args)
        .status()
        .map_err(|e| format!("failed to run `xcodebuild`: {e}"))?;
    if !status.success() {
        return Err(format!(
            "`xcodebuild` failed with {status}.\n\
             Tip: open '{}' in Xcode to inspect signing/provisioning or verify your Apple Team & Bundle ID ('{result_bundle_id}').",
            xcodeproj_dir.display()
        ));
    }

    let products_dir = derived_data
        .join("Build")
        .join("Products")
        .join(format!("{config}-iphoneos"));
    let app_bundle = products_dir.join(format!("{scheme_name}.app"));
    if !app_bundle.is_dir() {
        return Err(format!(
            "`xcodebuild` succeeded but expected app bundle was not found at '{}'",
            app_bundle.display()
        ));
    }
    let validation_mode = if config.eq_ignore_ascii_case("Debug") {
        super::validate::IosBundleValidationMode::Development
    } else {
        super::validate::IosBundleValidationMode::Distribution
    };
    super::validate::validate_ios_device_bundle(&app_bundle, validation_mode)?;
    if let Some(cexe) = clip_exe {
        let clip_bundle = if opts.app_clip {
            app_bundle.clone()
        } else {
            app_bundle.join("AppClips").join(format!("{cexe}.app"))
        };
        if clip_bundle.is_dir() {
            report_app_clip_size(&clip_bundle);
        }
    }

    Ok(IosDeviceBuildOutput {
        xcodeproj_dir: xcodeproj_dir.to_path_buf(),
        app_bundle: Some(app_bundle),
        archive_path: None,
        export_dir: None,
        ipa_path: None,
        uploaded: false,
        submission_id: None,
        framework_dir,
        bundle_id: result_bundle_id.to_owned(),
        team_id,
    })
}
