//! `xcodebuild` archive, export, upload, App Store Connect submission, and device build execution.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::asc_api::{submit_ios_build_to_app_store, AscSubmitRequest};
use super::super::ios_bundle::report_app_clip_size;
use super::super::macos_bundle::run_checked;
use super::config::{render_export_options_plist, AscAuthKey, IosExportMethod};
use super::{IosDeviceBuildOptions, IosDeviceBuildOutput};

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

fn find_exported_ipa_optional(export_dir: &Path, scheme_name: &str) -> Option<PathBuf> {
    let preferred = export_dir.join(format!("{scheme_name}.ipa"));
    if preferred.is_file() {
        return Some(preferred);
    }
    let mut ipas: Vec<PathBuf> = fs::read_dir(export_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("ipa"))
        .collect();
    ipas.sort();
    ipas.into_iter().next()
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
    let archive_path = out_dir.join(format!("{scheme_name}.xcarchive"));
    if archive_path.exists() {
        fs::remove_dir_all(&archive_path).map_err(|e| {
            format!("failed to clean previous archive '{}': {e}", archive_path.display())
        })?;
    }
    println!(
        "==> Archiving {scheme_name}.xcarchive via xcodebuild ({config}, team={resolved_team})..."
    );
    let mut archive_args = vec![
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
        "-archivePath".to_owned(),
        archive_path.display().to_string(),
        "-allowProvisioningUpdates".to_owned(),
    ];
    push_asc_auth_args(&mut archive_args, opts.asc_auth.as_ref());
    archive_args.push(format!("DEVELOPMENT_TEAM={resolved_team}"));
    archive_args.push("NV_SKIP_CARGO_PHASE=1".to_owned());
    archive_args.push("archive".to_owned());

    let status = Command::new("xcodebuild")
        .args(&archive_args)
        .status()
        .map_err(|e| format!("failed to run `xcodebuild archive`: {e}"))?;
    if !status.success() {
        return Err(format!(
            "`xcodebuild archive` failed with {status}.\n\
             Tip: open '{}' in Xcode to inspect signing/provisioning or verify your Apple Team & Bundle ID ('{result_bundle_id}').",
            xcodeproj_dir.display()
        ));
    }

    if !archive_path.is_dir() {
        return Err(format!(
            "`xcodebuild archive` succeeded but expected archive was not found at '{}'",
            archive_path.display()
        ));
    }
    let archived_app = archive_path
        .join("Products")
        .join("Applications")
        .join(format!("{scheme_name}.app"));
    if !archived_app.is_dir() {
        return Err(format!(
            "`xcodebuild archive` succeeded but expected app bundle was not found at '{}'",
            archived_app.display()
        ));
    }
    if let Some(cexe) = clip_exe {
        let clip_bundle = if opts.app_clip {
            archived_app.clone()
        } else {
            archived_app.join("AppClips").join(format!("{cexe}.app"))
        };
        if clip_bundle.is_dir() {
            report_app_clip_size(&clip_bundle);
        }
    }

    let mut export_dir_out = None;
    let mut ipa_path_out = None;
    let mut uploaded = false;
    let mut submission_id = None;
    if let Some(method) = effective_export_method {
        let export_plist = out_dir.join("ExportOptions.plist");
        let plist_xml = render_export_options_plist(method, effective_upload, Some(resolved_team));
        fs::write(&export_plist, plist_xml)
            .map_err(|e| format!("failed to write '{}': {e}", export_plist.display()))?;
        if cfg!(target_os = "macos") {
            run_checked("plutil", &["-lint".to_owned(), export_plist.display().to_string()])?;
        }

        let mut export_args = vec![
            "-exportArchive".to_owned(),
            "-archivePath".to_owned(),
            archive_path.display().to_string(),
            "-exportOptionsPlist".to_owned(),
            export_plist.display().to_string(),
        ];
        let export_dir = out_dir.join("export");
        if effective_upload {
            println!("==> Uploading {scheme_name}.xcarchive to App Store Connect via xcodebuild -exportArchive...");
        } else {
            if export_dir.exists() {
                fs::remove_dir_all(&export_dir).map_err(|e| {
                    format!("failed to clean previous export '{}': {e}", export_dir.display())
                })?;
            }
            println!(
                "==> Exporting {scheme_name}.xcarchive (method={}) to {}...",
                method.as_str(),
                export_dir.display()
            );
            export_args.push("-exportPath".to_owned());
            export_args.push(export_dir.display().to_string());
        }
        export_args.push("-allowProvisioningUpdates".to_owned());
        push_asc_auth_args(&mut export_args, opts.asc_auth.as_ref());

        let exp_status = Command::new("xcodebuild")
            .args(&export_args)
            .status()
            .map_err(|e| format!("failed to run `xcodebuild -exportArchive`: {e}"))?;
        if !exp_status.success() {
            return Err(format!(
                "`xcodebuild -exportArchive` failed with {exp_status} (ExportOptions: '{}').",
                export_plist.display()
            ));
        }
        if effective_upload {
            uploaded = true;
        } else {
            ipa_path_out = find_exported_ipa_optional(&export_dir, scheme_name);
            export_dir_out = Some(export_dir);
        }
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
    }

    Ok(IosDeviceBuildOutput {
        xcodeproj_dir: xcodeproj_dir.to_path_buf(),
        app_bundle: Some(archived_app),
        archive_path: Some(archive_path),
        export_dir: export_dir_out,
        ipa_path: ipa_path_out,
        uploaded,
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
