//! Deterministic pure-Rust `.xcodeproj/project.pbxproj` generator for physical iPhone & Simulator
//! `hosts/ios-shell` apps (zero external `xcodegen` dependency).

mod clip_pbx;
mod emit;
#[cfg(test)]
mod tests;

use super::assets::IOS_APP_ICON;
use super::xcode_script::{pbx_id, pbx_quote, IosXcodeProjectSpec};
use crate::build::package::updater_config::UPDATER_CONFIG_FILENAME;

use clip_pbx::{append_app_clip_pbx, ClipPbxInput, PbxSections};
pub(crate) use emit::emit_ios_xcode_project;

/// Renders the deterministic NeXTSTEP `project.pbxproj` contents and returns
/// `(pbxproj, main_target_id, optional_clip_target_id)`.
pub(crate) fn render_pbxproj(spec: &IosXcodeProjectSpec<'_>) -> (String, String, Option<String>) {
    let exe = spec.executable;
    let project_id = pbx_id(&format!("project:{exe}"));
    let target_id = pbx_id(&format!("target:{exe}"));
    let main_group_id = pbx_id(&format!("group:main:{exe}"));
    let products_group_id = pbx_id(&format!("group:products:{exe}"));
    let sources_group_id = pbx_id(&format!("group:sources:{exe}"));
    let frameworks_group_id = pbx_id(&format!("group:frameworks:{exe}"));

    let app_ref_id = pbx_id(&format!("fileref:app:{exe}"));
    let main_m_ref_id = pbx_id(&format!("fileref:main.m:{exe}"));
    let main_m_build_id = pbx_id(&format!("buildfile:main.m:{exe}"));
    let plist_ref_id = pbx_id(&format!("fileref:Info.plist:{exe}"));
    let ent_ref_id = pbx_id(&format!("fileref:entitlements:{exe}"));
    let assets_ref_id = pbx_id(&format!("fileref:Assets.xcassets:{exe}"));
    let assets_build_id = pbx_id(&format!("buildfile:resources:Assets.xcassets:{exe}"));
    let app_assets_ref_id = pbx_id(&format!("fileref:assets:{exe}"));
    let app_assets_build_id = pbx_id(&format!("buildfile:resources:assets:{exe}"));
    let asset_manifest_ref_id = pbx_id(&format!("fileref:assets.nvmanifest:{exe}"));
    let asset_manifest_build_id = pbx_id(&format!("buildfile:resources:assets.nvmanifest:{exe}"));
    let updater_cfg_ref_id = pbx_id(&format!("fileref:{UPDATER_CONFIG_FILENAME}:{exe}"));
    let updater_cfg_build_id =
        pbx_id(&format!("buildfile:resources:{UPDATER_CONFIG_FILENAME}:{exe}"));
    let privacy_ref_id = pbx_id(&format!("fileref:PrivacyInfo.xcprivacy:{exe}"));
    let privacy_build_id = pbx_id(&format!("buildfile:resources:PrivacyInfo.xcprivacy:{exe}"));
    let fw_ref_id = pbx_id(&format!("fileref:NvApp.framework:{exe}"));
    let fw_embed_build_id = pbx_id(&format!("buildfile:embed:NvApp.framework:{exe}"));

    let script_phase_id = pbx_id(&format!("phase:rust-script:{exe}"));
    let sources_phase_id = pbx_id(&format!("phase:sources:{exe}"));
    let frameworks_phase_id = pbx_id(&format!("phase:frameworks:{exe}"));
    let resources_phase_id = pbx_id(&format!("phase:resources:{exe}"));
    let embed_phase_id = pbx_id(&format!("phase:embed-frameworks:{exe}"));

    let proj_cfg_list_id = pbx_id(&format!("cfglist:project:{exe}"));
    let proj_debug_id = pbx_id(&format!("cfg:project:debug:{exe}"));
    let proj_release_id = pbx_id(&format!("cfg:project:release:{exe}"));
    let tgt_cfg_list_id = pbx_id(&format!("cfglist:target:{exe}"));
    let tgt_debug_id = pbx_id(&format!("cfg:target:debug:{exe}"));
    let tgt_release_id = pbx_id(&format!("cfg:target:release:{exe}"));

    let has_ent = spec.entitlements_xml.is_some();
    let has_assets = spec.app.has_package_artwork();
    let has_bundled_assets = spec.out_dir.join(nativeview_resources::APP_ASSET_DIR).is_dir();
    let has_asset_manifest =
        spec.out_dir.join(nativeview_assets::ASSET_MANIFEST_FILENAME).is_file();
    let has_updater_config = spec.out_dir.join(UPDATER_CONFIG_FILENAME).is_file();
    let has_privacy_manifest = spec.privacy_manifest_xml.is_some();
    let has_any_resources = has_assets
        || has_bundled_assets
        || has_asset_manifest
        || has_updater_config
        || has_privacy_manifest;
    let extra_frameworks: Vec<&str> = spec
        .extra_framework_bundles
        .iter()
        .map(String::as_str)
        .filter(|n| n.ends_with(".framework") && *n != "NvApp.framework")
        .collect();
    let has_app_fw = !spec.pair_only && !spec.static_app;
    let has_any_embed_frameworks = has_app_fw || !extra_frameworks.is_empty();
    let icon_setting = if spec.app.icon.is_some() {
        format!("\t\t\t\tASSETCATALOG_COMPILER_APPICON_NAME = {IOS_APP_ICON};\n")
    } else {
        String::new()
    };
    let ent_filename = format!("{exe}.entitlements");

    let mut ldflags: Vec<String> = vec![
        "$(inherited)".to_owned(),
        "-ObjC".to_owned(),
        "-lc++".to_owned(),
        "$(PROJECT_DIR)/HostLibs/$(PLATFORM_NAME)/libnv_ios_host.a".to_owned(),
    ];
    if spec.static_app {
        ldflags.push("-Wl,-u,_nv_get_interface".to_owned());
    }
    for fw in spec.frameworks {
        ldflags.push("-framework".to_owned());
        ldflags.push(fw.clone());
    }
    for fl in spec.link_flags {
        ldflags.push(fl.clone());
    }
    let ldflags_pbx: String = ldflags
        .iter()
        .map(|f| format!("\t\t\t\t\t{},\n", pbx_quote(f)))
        .collect();

    let team_line = match spec.team_id {
        Some(t) if !t.trim().is_empty() => format!("\t\t\t\tDEVELOPMENT_TEAM = {};\n", pbx_quote(t)),
        _ => "\t\t\t\tDEVELOPMENT_TEAM = \"\";\n".to_owned(),
    };
    let ent_line = if has_ent {
        format!("\t\t\t\tCODE_SIGN_ENTITLEMENTS = {};\n", pbx_quote(&ent_filename))
    } else {
        String::new()
    };

    let mut sec = PbxSections::new(exe, &target_id, &app_ref_id, &main_m_ref_id, &main_m_build_id, &plist_ref_id, &sources_group_id);

    if has_assets {
        sec.build_files.push_str(&format!(
            "\t\t{assets_build_id} /* Assets.xcassets in Resources */ = {{isa = PBXBuildFile; fileRef = {assets_ref_id} /* Assets.xcassets */; }};\n"
        ));
        sec.file_refs.push_str(&format!(
            "\t\t{assets_ref_id} /* Assets.xcassets */ = {{isa = PBXFileReference; lastKnownFileType = folder.assetcatalog; path = Assets.xcassets; sourceTree = \"<group>\"; }};\n"
        ));
        sec.main_group_children
            .push_str(&format!("\t\t\t\t{assets_ref_id} /* Assets.xcassets */,\n"));
    }
    if has_bundled_assets {
        sec.build_files.push_str(&format!(
            "\t\t{app_assets_build_id} /* assets in Resources */ = {{isa = PBXBuildFile; fileRef = {app_assets_ref_id} /* assets */; }};\n"
        ));
        sec.file_refs.push_str(&format!(
            "\t\t{app_assets_ref_id} /* assets */ = {{isa = PBXFileReference; lastKnownFileType = folder; path = assets; sourceTree = \"<group>\"; }};\n"
        ));
        sec.main_group_children
            .push_str(&format!("\t\t\t\t{app_assets_ref_id} /* assets */,\n"));
    }
    if has_asset_manifest {
        sec.build_files.push_str(&format!(
            "\t\t{asset_manifest_build_id} /* assets.nvmanifest in Resources */ = {{isa = PBXBuildFile; fileRef = {asset_manifest_ref_id} /* assets.nvmanifest */; }};\n"
        ));
        sec.file_refs.push_str(&format!(
            "\t\t{asset_manifest_ref_id} /* assets.nvmanifest */ = {{isa = PBXFileReference; lastKnownFileType = file; path = assets.nvmanifest; sourceTree = \"<group>\"; }};\n"
        ));
        sec.main_group_children.push_str(&format!(
            "\t\t\t\t{asset_manifest_ref_id} /* assets.nvmanifest */,\n"
        ));
    }
    if has_updater_config {
        sec.build_files.push_str(&format!(
            "\t\t{updater_cfg_build_id} /* {UPDATER_CONFIG_FILENAME} in Resources */ = {{isa = PBXBuildFile; fileRef = {updater_cfg_ref_id} /* {UPDATER_CONFIG_FILENAME} */; }};\n"
        ));
        sec.file_refs.push_str(&format!(
            "\t\t{updater_cfg_ref_id} /* {UPDATER_CONFIG_FILENAME} */ = {{isa = PBXFileReference; lastKnownFileType = text.json; path = {UPDATER_CONFIG_FILENAME}; sourceTree = \"<group>\"; }};\n"
        ));
        sec.main_group_children.push_str(&format!(
            "\t\t\t\t{updater_cfg_ref_id} /* {UPDATER_CONFIG_FILENAME} */,\n"
        ));
    }
    if has_privacy_manifest {
        sec.build_files.push_str(&format!(
            "\t\t{privacy_build_id} /* PrivacyInfo.xcprivacy in Resources */ = {{isa = PBXBuildFile; fileRef = {privacy_ref_id} /* PrivacyInfo.xcprivacy */; }};\n"
        ));
        sec.file_refs.push_str(&format!(
            "\t\t{privacy_ref_id} /* PrivacyInfo.xcprivacy */ = {{isa = PBXFileReference; lastKnownFileType = text.plist.xml; path = PrivacyInfo.xcprivacy; sourceTree = \"<group>\"; }};\n"
        ));
        sec.main_group_children.push_str(&format!(
            "\t\t\t\t{privacy_ref_id} /* PrivacyInfo.xcprivacy */,\n"
        ));
    }
    if has_ent {
        sec.file_refs.push_str(&format!(
            "\t\t{ent_ref_id} /* {ent_filename} */ = {{isa = PBXFileReference; lastKnownFileType = text.plist.entitlements; path = {}; sourceTree = \"<group>\"; }};\n",
            pbx_quote(&ent_filename)
        ));
        sec.main_group_children
            .push_str(&format!("\t\t\t\t{ent_ref_id} /* {ent_filename} */,\n"));
    }

    let mut fw_group_children = String::new();
    let mut embed_fw_files = String::new();
    let mut link_fw_files = String::new();
    if has_app_fw {
        sec.build_files.push_str(&format!(
            "\t\t{fw_embed_build_id} /* NvApp.framework in Embed Frameworks */ = {{isa = PBXBuildFile; fileRef = {fw_ref_id} /* NvApp.framework */; settings = {{ATTRIBUTES = (CodeSignOnCopy, RemoveHeadersOnCopy, ); }}; }};\n"
        ));
        sec.file_refs.push_str(&format!(
            "\t\t{fw_ref_id} /* NvApp.framework */ = {{isa = PBXFileReference; lastKnownFileType = wrapper.framework; path = NvApp.framework; sourceTree = \"<group>\"; }};\n"
        ));
        fw_group_children.push_str(&format!("\t\t\t\t{fw_ref_id} /* NvApp.framework */,\n"));
        embed_fw_files.push_str(&format!(
            "\t\t\t\t{fw_embed_build_id} /* NvApp.framework in Embed Frameworks */,\n"
        ));
    }
    for fw_bundle in &extra_frameworks {
        let ref_id = pbx_id(&format!("fileref:framework:{fw_bundle}:{exe}"));
        let link_id = pbx_id(&format!("buildfile:link:{fw_bundle}:{exe}"));
        let embed_id = pbx_id(&format!("buildfile:embed:{fw_bundle}:{exe}"));
        let q = pbx_quote(fw_bundle);
        sec.build_files.push_str(&format!(
            "\t\t{link_id} /* {fw_bundle} in Frameworks */ = {{isa = PBXBuildFile; fileRef = {ref_id} /* {fw_bundle} */; }};\n\
             \t\t{embed_id} /* {fw_bundle} in Embed Frameworks */ = {{isa = PBXBuildFile; fileRef = {ref_id} /* {fw_bundle} */; settings = {{ATTRIBUTES = (CodeSignOnCopy, RemoveHeadersOnCopy, ); }}; }};\n"
        ));
        sec.file_refs.push_str(&format!(
            "\t\t{ref_id} /* {fw_bundle} */ = {{isa = PBXFileReference; lastKnownFileType = wrapper.framework; path = {q}; sourceTree = \"<group>\"; }};\n"
        ));
        fw_group_children.push_str(&format!("\t\t\t\t{ref_id} /* {fw_bundle} */,\n"));
        link_fw_files.push_str(&format!("\t\t\t\t{link_id} /* {fw_bundle} in Frameworks */,\n"));
        embed_fw_files.push_str(&format!(
            "\t\t\t\t{embed_id} /* {fw_bundle} in Embed Frameworks */,\n"
        ));
    }
    if has_any_embed_frameworks {
        sec.main_group_children
            .push_str(&format!("\t\t\t\t{frameworks_group_id} /* Frameworks */,\n"));
        sec.extra_groups.push_str(&format!(
            "\t\t{frameworks_group_id} /* Frameworks */ = {{\n\
             \t\t\tisa = PBXGroup;\n\
             \t\t\tchildren = (\n\
             {fw_group_children}\
             \t\t\t);\n\
             \t\t\tpath = Frameworks;\n\
             \t\t\tsourceTree = \"<group>\";\n\
             \t\t}};\n"
        ));
    }

    if has_app_fw {
        sec.target_phases
            .push_str(&format!("\t\t\t\t{script_phase_id} /* [NV] Build Rust App */,\n"));
        sec.shell_script_entries.push_str(&format!(
            "\t\t{script_phase_id} /* [NV] Build Rust App */ = {{\n\
             \t\t\tisa = PBXShellScriptBuildPhase;\n\
             \t\t\talwaysOutOfDate = 1;\n\
             \t\t\tbuildActionMask = 2147483647;\n\
             \t\t\tfiles = (\n\
             \t\t\t);\n\
             \t\t\tinputFileListPaths = (\n\
             \t\t\t);\n\
             \t\t\tinputPaths = (\n\
             \t\t\t);\n\
             \t\t\tname = \"[NV] Build Rust App\";\n\
             \t\t\toutputFileListPaths = (\n\
             \t\t\t);\n\
             \t\t\toutputPaths = (\n\
             \t\t\t);\n\
             \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
             \t\t\tshellPath = /bin/sh;\n\
             \t\t\tshellScript = \"\\\"$PROJECT_DIR/Scripts/build-rust-app.sh\\\"\\n\";\n\
             \t\t}};\n"
        ));
    }
    sec.target_phases.push_str(&format!(
        "\t\t\t\t{sources_phase_id} /* Sources */,\n\
         \t\t\t\t{frameworks_phase_id} /* Frameworks */,\n"
    ));
    if has_any_resources {
        sec.target_phases
            .push_str(&format!("\t\t\t\t{resources_phase_id} /* Resources */,\n"));
        let mut res_files = String::new();
        if has_assets {
            res_files.push_str(&format!(
                "\t\t\t\t{assets_build_id} /* Assets.xcassets in Resources */,\n"
            ));
        }
        if has_bundled_assets {
            res_files.push_str(&format!(
                "\t\t\t\t{app_assets_build_id} /* assets in Resources */,\n"
            ));
        }
        if has_asset_manifest {
            res_files.push_str(&format!(
                "\t\t\t\t{asset_manifest_build_id} /* assets.nvmanifest in Resources */,\n"
            ));
        }
        if has_updater_config {
            res_files.push_str(&format!(
                "\t\t\t\t{updater_cfg_build_id} /* {UPDATER_CONFIG_FILENAME} in Resources */,\n"
            ));
        }
        if has_privacy_manifest {
            res_files.push_str(&format!(
                "\t\t\t\t{privacy_build_id} /* PrivacyInfo.xcprivacy in Resources */,\n"
            ));
        }
        sec.resources_entries.push_str(&format!(
            "\t\t{resources_phase_id} /* Resources */ = {{\n\
             \t\t\tisa = PBXResourcesBuildPhase;\n\
             \t\t\tbuildActionMask = 2147483647;\n\
             \t\t\tfiles = (\n\
             {res_files}\
             \t\t\t);\n\
             \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
             \t\t}};\n"
        ));
    }
    if has_any_embed_frameworks {
        sec.target_phases
            .push_str(&format!("\t\t\t\t{embed_phase_id} /* Embed Frameworks */,\n"));
        sec.copy_files_entries.push_str(&format!(
            "\t\t{embed_phase_id} /* Embed Frameworks */ = {{\n\
             \t\t\tisa = PBXCopyFilesBuildPhase;\n\
             \t\t\tbuildActionMask = 2147483647;\n\
             \t\t\tdstPath = \"\";\n\
             \t\t\tdstSubfolderSpec = 10;\n\
             \t\t\tfiles = (\n\
             {embed_fw_files}\
             \t\t\t);\n\
             \t\t\tname = \"Embed Frameworks\";\n\
             \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
             \t\t}};\n"
        ));
    }

    sec.frameworks_phases.push_str(&format!(
        "\t\t{frameworks_phase_id} /* Frameworks */ = {{\n\
         \t\t\tisa = PBXFrameworksBuildPhase;\n\
         \t\t\tbuildActionMask = 2147483647;\n\
         \t\t\tfiles = (\n\
         {link_fw_files}\
         \t\t\t);\n\
         \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
         \t\t}};\n"
    ));
    sec.sources_phases.push_str(&format!(
        "\t\t{sources_phase_id} /* Sources */ = {{\n\
         \t\t\tisa = PBXSourcesBuildPhase;\n\
         \t\t\tbuildActionMask = 2147483647;\n\
         \t\t\tfiles = (\n\
         \t\t\t\t{main_m_build_id} /* main.m in Sources */,\n\
         \t\t\t);\n\
         \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
         \t\t}};\n"
    ));

    let clip_target_id_out = spec.app_clip.as_ref().map(|clip| {
        append_app_clip_pbx(
            spec,
            clip,
            &ClipPbxInput {
                project_id: &project_id,
                main_m_ref_id: &main_m_ref_id,
                assets_ref_id: &assets_ref_id,
                app_assets_ref_id: &app_assets_ref_id,
                asset_manifest_ref_id: &asset_manifest_ref_id,
                fw_ref_id: &fw_ref_id,
                has_assets,
                has_bundled_assets,
                has_asset_manifest,
                has_app_fw,
                icon_setting: &icon_setting,
                team_line: &team_line,
            },
            &mut sec,
        )
    });

    sec.main_group_children
        .push_str(&format!("\t\t\t\t{products_group_id} /* Products */,\n"));

    let resources_phase_section = wrap_section("PBXResourcesBuildPhase", &sec.resources_entries);
    let copy_files_section = wrap_section("PBXCopyFilesBuildPhase", &sec.copy_files_entries);
    let shell_script_section = wrap_section("PBXShellScriptBuildPhase", &sec.shell_script_entries);

    let main_build_ver = spec.build_number.unwrap_or(spec.version);
    let target_cfg_common = |is_release: bool| {
        let opt = if !is_release {
            "0"
        } else if spec.size_opt {
            "s"
        } else {
            "3"
        };
        let release_strip_lines = if is_release {
            "\t\t\t\tDEAD_CODE_STRIPPING = YES;\n\
             \t\t\t\tDEPLOYMENT_POSTPROCESSING = YES;\n\
             \t\t\t\tSTRIP_INSTALLED_PRODUCT = YES;\n\
             \t\t\t\tSTRIP_STYLE = \"non-global\";\n"
        } else {
            ""
        };
        let fw_search_lines = if !extra_frameworks.is_empty() {
            "\t\t\t\tFRAMEWORK_SEARCH_PATHS = (\n\
             \t\t\t\t\t\"$(inherited)\",\n\
             \t\t\t\t\t\"$(PROJECT_DIR)/Frameworks\",\n\
             \t\t\t\t);\n"
        } else {
            ""
        };
        format!(
            "{icon_setting}\t\t\t\tASSETCATALOG_COMPILER_INCLUDE_ALL_APPICON_ASSETS = NO;\n\
             \t\t\t\tCLANG_ENABLE_MODULES = YES;\n\
             \t\t\t\tCLANG_ENABLE_OBJC_ARC = YES;\n\
             {ent_line}\
             \t\t\t\tCODE_SIGN_STYLE = Automatic;\n\
             \t\t\t\tCURRENT_PROJECT_VERSION = {bver};\n\
             {release_strip_lines}\
             {team_line}\
             \t\t\t\tENABLE_USER_SCRIPT_SANDBOXING = NO;\n\
             \t\t\t\tGCC_OPTIMIZATION_LEVEL = {opt};\n\
             \t\t\t\tGENERATE_INFOPLIST_FILE = NO;\n\
             \t\t\t\tINFOPLIST_FILE = Info.plist;\n\
             \t\t\t\tINFOPLIST_KEY_CFBundleDisplayName = {disp};\n\
             \t\t\t\tIPHONEOS_DEPLOYMENT_TARGET = {min_ios};\n\
             \t\t\t\tLD_RUNPATH_SEARCH_PATHS = (\n\
             \t\t\t\t\t\"$(inherited)\",\n\
             \t\t\t\t\t\"@executable_path/Frameworks\",\n\
             \t\t\t\t);\n\
             {fw_search_lines}\
             \t\t\t\tMARKETING_VERSION = {ver};\n\
             \t\t\t\tOTHER_LDFLAGS = (\n\
             {ldflags_pbx}\
             \t\t\t\t);\n\
             \t\t\t\tPRODUCT_BUNDLE_IDENTIFIER = {bid};\n\
             \t\t\t\tPRODUCT_NAME = {exe_q};\n\
             \t\t\t\tSDKROOT = iphoneos;\n\
             \t\t\t\tSUPPORTED_PLATFORMS = \"iphoneos iphonesimulator\";\n\
             \t\t\t\tTARGETED_DEVICE_FAMILY = \"1,2\";\n",
            bver = pbx_quote(main_build_ver),
            ver = pbx_quote(spec.version),
            disp = pbx_quote(spec.display_name),
            min_ios = pbx_quote(spec.min_ios),
            bid = pbx_quote(spec.bundle_id),
            exe_q = pbx_quote(exe),
        )
    };

    let pbxproj = format!(
        "// !$*UTF8*$!\n\
{{\n\
\tarchiveVersion = 1;\n\
\tclasses = {{\n\
\t}};\n\
\tobjectVersion = 56;\n\
\tobjects = {{\n\n\
/* Begin PBXBuildFile section */\n\
{build_files}\
/* End PBXBuildFile section */\n\n\
{container_proxy_section}\
{copy_files_section}\
/* Begin PBXFileReference section */\n\
{file_refs}\
/* End PBXFileReference section */\n\n\
/* Begin PBXFrameworksBuildPhase section */\n\
{frameworks_phases}\
/* End PBXFrameworksBuildPhase section */\n\n\
/* Begin PBXGroup section */\n\
\t\t{main_group_id} = {{\n\
\t\t\tisa = PBXGroup;\n\
\t\t\tchildren = (\n\
{main_group_children}\
\t\t\t);\n\
\t\t\tsourceTree = \"<group>\";\n\
\t\t}};\n\
\t\t{sources_group_id} /* Sources */ = {{\n\
\t\t\tisa = PBXGroup;\n\
\t\t\tchildren = (\n\
\t\t\t\t{main_m_ref_id} /* main.m */,\n\
\t\t\t);\n\
\t\t\tpath = Sources;\n\
\t\t\tsourceTree = \"<group>\";\n\
\t\t}};\n\
{extra_groups}\
\t\t{products_group_id} /* Products */ = {{\n\
\t\t\tisa = PBXGroup;\n\
\t\t\tchildren = (\n\
{products_children}\
\t\t\t);\n\
\t\t\tname = Products;\n\
\t\t\tsourceTree = \"<group>\";\n\
\t\t}};\n\
/* End PBXGroup section */\n\n\
/* Begin PBXNativeTarget section */\n\
\t\t{target_id} /* {exe} */ = {{\n\
\t\t\tisa = PBXNativeTarget;\n\
\t\t\tbuildConfigurationList = {tgt_cfg_list_id} /* Build configuration list for PBXNativeTarget \"{exe}\" */;\n\
\t\t\tbuildPhases = (\n\
{target_phases}\
\t\t\t);\n\
\t\t\tbuildRules = (\n\
\t\t\t);\n\
\t\t\tdependencies = (\n\
{main_target_deps}\
\t\t\t);\n\
\t\t\tname = {exe_q};\n\
\t\t\tproductName = {exe_q};\n\
\t\t\tproductReference = {app_ref_id} /* {exe}.app */;\n\
\t\t\tproductType = \"com.apple.product-type.application\";\n\
\t\t}};\n\
{extra_targets}\
/* End PBXNativeTarget section */\n\n\
/* Begin PBXProject section */\n\
\t\t{project_id} /* Project object */ = {{\n\
\t\t\tisa = PBXProject;\n\
\t\t\tattributes = {{\n\
\t\t\t\tBuildIndependentTargetsInParallel = 1;\n\
\t\t\t\tLastUpgradeCheck = 1600;\n\
\t\t\t\tTargetAttributes = {{\n\
{target_attributes}\
\t\t\t\t}};\n\
\t\t\t}};\n\
\t\t\tbuildConfigurationList = {proj_cfg_list_id} /* Build configuration list for PBXProject \"{exe}\" */;\n\
\t\t\tcompatibilityVersion = \"Xcode 14.0\";\n\
\t\t\tdevelopmentRegion = en;\n\
\t\t\thasScannedForEncodings = 0;\n\
\t\t\tknownRegions = (\n\
\t\t\t\ten,\n\
\t\t\t\tBase,\n\
\t\t\t);\n\
\t\t\tmainGroup = {main_group_id};\n\
\t\t\tproductRefGroup = {products_group_id} /* Products */;\n\
\t\t\tprojectDirPath = \"\";\n\
\t\t\tprojectRoot = \"\";\n\
\t\t\ttargets = (\n\
{project_targets_list}\
\t\t\t);\n\
\t\t}};\n\
/* End PBXProject section */\n\n\
{resources_phase_section}\
{shell_script_section}\
/* Begin PBXSourcesBuildPhase section */\n\
{sources_phases}\
/* End PBXSourcesBuildPhase section */\n\n\
{target_dependency_section}\
/* Begin XCBuildConfiguration section */\n\
\t\t{proj_debug_id} /* Debug */ = {{\n\
\t\t\tisa = XCBuildConfiguration;\n\
\t\t\tbuildSettings = {{\n\
\t\t\t\tALWAYS_SEARCH_USER_PATHS = NO;\n\
\t\t\t\tCOPY_PHASE_STRIP = NO;\n\
\t\t\t\tDEBUG_INFORMATION_FORMAT = dwarf;\n\
\t\t\t\tENABLE_TESTABILITY = YES;\n\
\t\t\t\tIPHONEOS_DEPLOYMENT_TARGET = {min_ios_q};\n\
\t\t\t\tONLY_ACTIVE_ARCH = YES;\n\
\t\t\t\tSDKROOT = iphoneos;\n\
\t\t\t}};\n\
\t\t\tname = Debug;\n\
\t\t}};\n\
\t\t{proj_release_id} /* Release */ = {{\n\
\t\t\tisa = XCBuildConfiguration;\n\
\t\t\tbuildSettings = {{\n\
\t\t\t\tALWAYS_SEARCH_USER_PATHS = NO;\n\
\t\t\t\tCOPY_PHASE_STRIP = NO;\n\
\t\t\t\tDEBUG_INFORMATION_FORMAT = \"dwarf-with-dsym\";\n\
\t\t\t\tENABLE_NS_ASSERTIONS = NO;\n\
\t\t\t\tIPHONEOS_DEPLOYMENT_TARGET = {min_ios_q};\n\
\t\t\t\tSDKROOT = iphoneos;\n\
\t\t\t\tVALIDATE_PRODUCT = YES;\n\
\t\t\t}};\n\
\t\t\tname = Release;\n\
\t\t}};\n\
\t\t{tgt_debug_id} /* Debug */ = {{\n\
\t\t\tisa = XCBuildConfiguration;\n\
\t\t\tbuildSettings = {{\n\
{tgt_debug_settings}\
\t\t\t}};\n\
\t\t\tname = Debug;\n\
\t\t}};\n\
\t\t{tgt_release_id} /* Release */ = {{\n\
\t\t\tisa = XCBuildConfiguration;\n\
\t\t\tbuildSettings = {{\n\
{tgt_release_settings}\
\t\t\t}};\n\
\t\t\tname = Release;\n\
\t\t}};\n\
{extra_build_configs}\
/* End XCBuildConfiguration section */\n\n\
/* Begin XCConfigurationList section */\n\
\t\t{proj_cfg_list_id} /* Build configuration list for PBXProject \"{exe}\" */ = {{\n\
\t\t\tisa = XCConfigurationList;\n\
\t\t\tbuildConfigurations = (\n\
\t\t\t\t{proj_debug_id} /* Debug */,\n\
\t\t\t\t{proj_release_id} /* Release */,\n\
\t\t\t);\n\
\t\t\tdefaultConfigurationIsVisible = 0;\n\
\t\t\tdefaultConfigurationName = Debug;\n\
\t\t}};\n\
\t\t{tgt_cfg_list_id} /* Build configuration list for PBXNativeTarget \"{exe}\" */ = {{\n\
\t\t\tisa = XCConfigurationList;\n\
\t\t\tbuildConfigurations = (\n\
\t\t\t\t{tgt_debug_id} /* Debug */,\n\
\t\t\t\t{tgt_release_id} /* Release */,\n\
\t\t\t);\n\
\t\t\tdefaultConfigurationIsVisible = 0;\n\
\t\t\tdefaultConfigurationName = Debug;\n\
\t\t}};\n\
{extra_config_lists}\
/* End XCConfigurationList section */\n\
\t}};\n\
\trootObject = {project_id} /* Project object */;\n\
}}\n",
        build_files = sec.build_files,
        container_proxy_section = sec.container_proxy_section,
        file_refs = sec.file_refs,
        frameworks_phases = sec.frameworks_phases,
        main_group_children = sec.main_group_children,
        extra_groups = sec.extra_groups,
        products_children = sec.products_children,
        target_phases = sec.target_phases,
        main_target_deps = sec.main_target_deps,
        extra_targets = sec.extra_targets,
        target_attributes = sec.target_attributes,
        project_targets_list = sec.project_targets_list,
        sources_phases = sec.sources_phases,
        target_dependency_section = sec.target_dependency_section,
        extra_build_configs = sec.extra_build_configs,
        extra_config_lists = sec.extra_config_lists,
        exe_q = pbx_quote(exe),
        min_ios_q = pbx_quote(spec.min_ios),
        tgt_debug_settings = target_cfg_common(false),
        tgt_release_settings = target_cfg_common(true),
    );
    (pbxproj, target_id, clip_target_id_out)
}

fn wrap_section(name: &str, body: &str) -> String {
    if body.is_empty() {
        String::new()
    } else {
        format!("/* Begin {name} section */\n{body}/* End {name} section */\n\n")
    }
}
