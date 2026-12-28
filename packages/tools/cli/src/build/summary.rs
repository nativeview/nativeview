//! Post-build artifact summary formatting split from `target.rs` to stay under the 650-line cap.

use super::target::BuiltAppArtifact;

/// Formats the post-build artifact summary for non-export app targets.
pub(crate) fn format_built_app_summary(built: &BuiltAppArtifact) -> String {
    let mut summary = String::from("==> Build complete:\n");
    match built {
        BuiltAppArtifact::MacosApp { app_bundle, executable, dylib, bundle_id, dmg_path } => {
            summary.push_str(&format!(
                "    bundle:    {}\n    bundle_id: {bundle_id}\n    binary:    {}\n",
                app_bundle.display(),
                executable.display(),
            ));
            if let Some(d) = dylib {
                summary.push_str(&format!("    dylib:     {}\n", d.display()));
            } else {
                summary.push_str("    link:      static (embedded in binary)\n");
            }
            if let Some(dmg) = dmg_path {
                summary.push_str(&format!("    dmg:       {}\n", dmg.display()));
            }
        }
        BuiltAppArtifact::IosSimApp { app_bundle, executable, dylib, bundle_id } => {
            summary.push_str(&format!(
                "    bundle:    {}\n    bundle_id: {bundle_id}\n    binary:    {}\n",
                app_bundle.display(),
                executable.display(),
            ));
            if let Some(d) = dylib {
                summary.push_str(&format!("    dylib:     {}\n", d.display()));
            }
        }
        BuiltAppArtifact::IosDeviceApp {
            xcodeproj_dir,
            app_bundle,
            archive_path,
            export_dir,
            ipa_path,
            uploaded,
            submission_id,
            framework_dir,
            bundle_id,
            team_id,
        } => {
            summary.push_str(&format!(
                "    xcodeproj: {}\n    bundle_id: {bundle_id}\n",
                xcodeproj_dir.display(),
            ));
            if let Some(t) = team_id {
                summary.push_str(&format!("    team_id:   {t}\n"));
            }
            if let Some(fw) = framework_dir {
                summary.push_str(&format!("    framework: {}\n", fw.display()));
            }
            if let Some(b) = app_bundle {
                summary.push_str(&format!("    bundle:    {}\n", b.display()));
            }
            if let Some(arch) = archive_path {
                summary.push_str(&format!("    archive:   {}\n", arch.display()));
            }
            if let Some(exp) = export_dir {
                summary.push_str(&format!("    export:    {}\n", exp.display()));
            }
            if let Some(ipa) = ipa_path {
                summary.push_str(&format!("    ipa:       {}\n", ipa.display()));
            }
            if *uploaded {
                summary.push_str("    upload:    App Store Connect (uploaded)\n");
            }
            if let Some(sub_id) = submission_id {
                summary.push_str(&format!(
                    "    submit:    App Store Review (submission {sub_id})\n"
                ));
            }
        }
        BuiltAppArtifact::DesktopStaged { shell_binary, app_dylib, .. } => {
            summary.push_str(&format!("    shell: {}\n", shell_binary.display()));
            if let Some(d) = app_dylib {
                summary.push_str(&format!("    dylib: {}\n", d.display()));
            } else {
                summary.push_str("    link:  static (embedded in shell)\n");
            }
        }
        BuiltAppArtifact::WebBundle { pwa_dir, extension_dir } => {
            summary.push_str(&format!("    pwa: {}\n", pwa_dir.display()));
            if let Some(ext) = extension_dir {
                summary.push_str(&format!("    ext: {}\n", ext.display()));
            }
        }
        BuiltAppArtifact::WasmGuest {
            wasm_path,
            brotli_path,
            meta_path,
            sha256,
            size_bytes,
            brotli_size_bytes,
            optimized,
        } => {
            summary.push_str(&format!(
                "    wasm:      {} ({size_bytes} B, optimized={optimized})\n    sha256:    {sha256}\n",
                wasm_path.display(),
            ));
            if let (Some(br), Some(br_bytes)) = (brotli_path, brotli_size_bytes) {
                summary.push_str(&format!("    brotli:    {} ({br_bytes} B)\n", br.display()));
            }
            summary.push_str(&format!("    metadata:  {}\n", meta_path.display()));
        }
        BuiltAppArtifact::AndroidApk { apk_path, app_id, shell } => {
            summary.push_str(&format!(
                "    apk:    {}\n    app_id: {app_id}\n    shell:  {}\n",
                apk_path.display(),
                shell.as_str(),
            ));
        }
        BuiltAppArtifact::CompanionPackage {
            target,
            primary_artifact,
            secondary_artifacts,
            signed,
            signing_summary,
        } => {
            summary.push_str(&format!(
                "    target:   {} (companion)\n    artifact: {}\n    signed:   {signed} ({signing_summary})\n",
                target.as_str(),
                primary_artifact.display(),
            ));
            for extra in secondary_artifacts {
                summary.push_str(&format!("    extra:    {}\n", extra.display()));
            }
        }
    }
    summary
}
