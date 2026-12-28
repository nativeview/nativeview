//! Filesystem writer for `.xcodeproj` bundles, `Sources/main.m`, `Info.plist`, entitlements,
//! and build scripts (`emit_ios_xcode_project`).

use std::fs;

use super::super::assets::generate_ios_xcassets;
use super::super::macos_bundle::{run_checked, set_mode};
use super::super::xcode_script::{
    render_xcscheme, render_xcscheme_with_env, render_xcode_rust_build_script,
    render_xcode_rust_clip_build_script, IosXcodeProjectOutput, IosXcodeProjectSpec,
};
use super::render_pbxproj;

/// Writes the complete `.xcodeproj` bundle, `Sources/main.m`, `Info.plist`, optional entitlements,
/// and `Scripts/build-rust-app.sh` under `spec.out_dir`.
pub(crate) fn emit_ios_xcode_project(
    spec: &IosXcodeProjectSpec<'_>,
) -> Result<IosXcodeProjectOutput, String> {
    let exe = spec.executable;
    let xcodeproj_dir = spec.out_dir.join(format!("{exe}.xcodeproj"));
    let schemes_dir = xcodeproj_dir.join("xcshareddata").join("xcschemes");
    let sources_dir = spec.out_dir.join("Sources");

    fs::create_dir_all(&schemes_dir)
        .map_err(|e| format!("failed to create '{}': {e}", schemes_dir.display()))?;
    fs::create_dir_all(&sources_dir)
        .map_err(|e| format!("failed to create '{}': {e}", sources_dir.display()))?;

    let main_m_path = sources_dir.join("main.m");
    let main_m = "extern int nv_ios_shell_main(int argc, char *argv[]);\n\nint main(int argc, char *argv[]) {\n  return nv_ios_shell_main(argc, argv);\n}\n";
    fs::write(&main_m_path, main_m)
        .map_err(|e| format!("failed to write '{}': {e}", main_m_path.display()))?;

    let info_plist_path = spec.out_dir.join("Info.plist");
    fs::write(&info_plist_path, spec.info_plist_xml)
        .map_err(|e| format!("failed to write '{}': {e}", info_plist_path.display()))?;
    if cfg!(target_os = "macos") {
        run_checked("plutil", &["-lint".to_owned(), info_plist_path.display().to_string()])?;
    }

    if let Some(privacy_xml) = spec.privacy_manifest_xml {
        let p = spec.out_dir.join("PrivacyInfo.xcprivacy");
        fs::write(&p, privacy_xml)
            .map_err(|e| format!("failed to write '{}': {e}", p.display()))?;
        if cfg!(target_os = "macos") {
            run_checked("plutil", &["-lint".to_owned(), p.display().to_string()])?;
        }
    }

    let entitlements_path = if let Some(ent_xml) = spec.entitlements_xml {
        let p = spec.out_dir.join(format!("{exe}.entitlements"));
        fs::write(&p, ent_xml).map_err(|e| format!("failed to write '{}': {e}", p.display()))?;
        if cfg!(target_os = "macos") {
            run_checked("plutil", &["-lint".to_owned(), p.display().to_string()])?;
        }
        Some(p)
    } else {
        None
    };

    let build_script_path = if !spec.pair_only && !spec.static_app {
        let scripts_dir = spec.out_dir.join("Scripts");
        fs::create_dir_all(&scripts_dir)
            .map_err(|e| format!("failed to create '{}': {e}", scripts_dir.display()))?;
        let p = scripts_dir.join("build-rust-app.sh");
        fs::write(&p, render_xcode_rust_build_script(spec))
            .map_err(|e| format!("failed to write '{}': {e}", p.display()))?;
        set_mode(&p, 0o755)?;
        Some(p)
    } else {
        None
    };

    let mut clip_info_plist_path = None;
    let mut clip_entitlements_path = None;
    let mut clip_build_script_path = None;
    if let Some(clip) = &spec.app_clip {
        let clip_plist = spec.out_dir.join("ClipInfo.plist");
        fs::write(&clip_plist, clip.info_plist_xml)
            .map_err(|e| format!("failed to write '{}': {e}", clip_plist.display()))?;
        if cfg!(target_os = "macos") {
            run_checked("plutil", &["-lint".to_owned(), clip_plist.display().to_string()])?;
        }
        clip_info_plist_path = Some(clip_plist);

        let clip_ent = spec.out_dir.join(format!("{}.entitlements", clip.executable));
        fs::write(&clip_ent, clip.entitlements_xml)
            .map_err(|e| format!("failed to write '{}': {e}", clip_ent.display()))?;
        if cfg!(target_os = "macos") {
            run_checked("plutil", &["-lint".to_owned(), clip_ent.display().to_string()])?;
        }
        clip_entitlements_path = Some(clip_ent);

        if let Some(clip_privacy_xml) = clip.privacy_manifest_xml {
            let clip_priv_dir = spec.out_dir.join("clip-privacy");
            fs::create_dir_all(&clip_priv_dir)
                .map_err(|e| format!("failed to create '{}': {e}", clip_priv_dir.display()))?;
            let p = clip_priv_dir.join("PrivacyInfo.xcprivacy");
            fs::write(&p, clip_privacy_xml)
                .map_err(|e| format!("failed to write '{}': {e}", p.display()))?;
            if cfg!(target_os = "macos") {
                run_checked("plutil", &["-lint".to_owned(), p.display().to_string()])?;
            }
        }

        if !spec.pair_only && !spec.static_app && clip.distinct_framework {
            let scripts_dir = spec.out_dir.join("Scripts");
            fs::create_dir_all(&scripts_dir)
                .map_err(|e| format!("failed to create '{}': {e}", scripts_dir.display()))?;
            let p = scripts_dir.join("build-rust-app-clip.sh");
            fs::write(&p, render_xcode_rust_clip_build_script(spec, clip))
                .map_err(|e| format!("failed to write '{}': {e}", p.display()))?;
            set_mode(&p, 0o755)?;
            clip_build_script_path = Some(p);
        }
    }

    let manifest_dir = spec.app_manifest_path.parent().ok_or_else(|| {
        format!("invalid manifest path '{}'", spec.app_manifest_path.display())
    })?;
    generate_ios_xcassets(manifest_dir, spec.app, &spec.out_dir.join("Assets.xcassets"))?;
    let (pbxproj, target_id, clip_target_id) = render_pbxproj(spec);
    crate::build::apple::ios_device::validate_ios_device_xcodeproj_distribution_eligibility(
        &pbxproj,
        spec.out_dir,
    )?;
    let pbxproj_path = xcodeproj_dir.join("project.pbxproj");
    fs::write(&pbxproj_path, pbxproj)
        .map_err(|e| format!("failed to write '{}': {e}", pbxproj_path.display()))?;
    if cfg!(target_os = "macos") {
        run_checked("plutil", &["-lint".to_owned(), pbxproj_path.display().to_string()])?;
    }

    let scheme_path = schemes_dir.join(format!("{exe}.xcscheme"));
    fs::write(&scheme_path, render_xcscheme(exe, exe, &target_id))
        .map_err(|e| format!("failed to write '{}': {e}", scheme_path.display()))?;

    let clip_scheme_path =
        if let (Some(clip), Some(cid)) = (&spec.app_clip, clip_target_id.as_deref()) {
            let p = schemes_dir.join(format!("{}.xcscheme", clip.executable));
            let mut env_vars = Vec::new();
            if let Some(url) = clip.invocation_url {
                env_vars.push(("_XCAppClipURL", url));
            }
            fs::write(&p, render_xcscheme_with_env(exe, clip.executable, cid, &env_vars))
                .map_err(|e| format!("failed to write '{}': {e}", p.display()))?;
            Some(p)
        } else {
            None
        };

    Ok(IosXcodeProjectOutput {
        xcodeproj_dir,
        pbxproj_path,
        scheme_path,
        info_plist_path,
        entitlements_path,
        main_m_path,
        build_script_path,
        clip_scheme_path,
        clip_info_plist_path,
        clip_entitlements_path,
        clip_build_script_path,
    })
}
