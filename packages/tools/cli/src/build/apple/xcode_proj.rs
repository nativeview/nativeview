//! Deterministic pure-Rust `.xcodeproj/project.pbxproj` generator for physical iPhone & Simulator
//! `hosts/ios-shell` apps (zero external `xcodegen` dependency).

use std::fs;

use super::assets::{generate_ios_xcassets, IOS_APP_ICON};
use super::macos_bundle::{run_checked, set_mode};
use super::xcode_script::{
    pbx_id, pbx_quote, render_xcscheme, render_xcscheme_with_env,
    render_xcode_rust_build_script, render_xcode_rust_clip_build_script, IosXcodeProjectOutput,
    IosXcodeProjectSpec,
};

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
    let clip_frameworks_group_id = pbx_id(&format!("group:clip-frameworks:{exe}"));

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
    let fw_ref_id = pbx_id(&format!("fileref:NvApp.framework:{exe}"));
    let fw_embed_build_id = pbx_id(&format!("buildfile:embed:NvApp.framework:{exe}"));

    let script_phase_id = pbx_id(&format!("phase:rust-script:{exe}"));
    let sources_phase_id = pbx_id(&format!("phase:sources:{exe}"));
    let frameworks_phase_id = pbx_id(&format!("phase:frameworks:{exe}"));
    let resources_phase_id = pbx_id(&format!("phase:resources:{exe}"));
    let embed_phase_id = pbx_id(&format!("phase:embed-frameworks:{exe}"));
    let embed_clips_phase_id = pbx_id(&format!("phase:embed-app-clips:{exe}"));

    let proj_cfg_list_id = pbx_id(&format!("cfglist:project:{exe}"));
    let proj_debug_id = pbx_id(&format!("cfg:project:debug:{exe}"));
    let proj_release_id = pbx_id(&format!("cfg:project:release:{exe}"));
    let tgt_cfg_list_id = pbx_id(&format!("cfglist:target:{exe}"));
    let tgt_debug_id = pbx_id(&format!("cfg:target:debug:{exe}"));
    let tgt_release_id = pbx_id(&format!("cfg:target:release:{exe}"));

    let has_ent = spec.entitlements_xml.is_some();
    let has_assets = spec.app.has_package_artwork();
    let has_bundled_assets = spec.out_dir.join(nativeview_resources::APP_ASSET_DIR).is_dir();
    let has_asset_manifest = spec.out_dir.join(nativeview_assets::ASSET_MANIFEST_FILENAME).is_file();
    let has_any_resources = has_assets || has_bundled_assets || has_asset_manifest;
    let icon_setting = if spec.app.icon.is_some() {
        format!("\t\t\t\tASSETCATALOG_COMPILER_APPICON_NAME = {IOS_APP_ICON};\n")
    } else {
        String::new()
    };
    let has_app_fw = !spec.pair_only && !spec.static_app;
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

    let mut build_files = format!(
        "\t\t{main_m_build_id} /* main.m in Sources */ = {{isa = PBXBuildFile; fileRef = {main_m_ref_id} /* main.m */; }};\n"
    );
    if has_assets {
        build_files.push_str(&format!(
            "\t\t{assets_build_id} /* Assets.xcassets in Resources */ = {{isa = PBXBuildFile; fileRef = {assets_ref_id} /* Assets.xcassets */; }};\n"
        ));
    }
    if has_bundled_assets {
        build_files.push_str(&format!(
            "\t\t{app_assets_build_id} /* assets in Resources */ = {{isa = PBXBuildFile; fileRef = {app_assets_ref_id} /* assets */; }};\n"
        ));
    }
    if has_asset_manifest {
        build_files.push_str(&format!(
            "\t\t{asset_manifest_build_id} /* assets.nvmanifest in Resources */ = {{isa = PBXBuildFile; fileRef = {asset_manifest_ref_id} /* assets.nvmanifest */; }};\n"
        ));
    }
    if has_app_fw {
        build_files.push_str(&format!(
            "\t\t{fw_embed_build_id} /* NvApp.framework in Embed Frameworks */ = {{isa = PBXBuildFile; fileRef = {fw_ref_id} /* NvApp.framework */; settings = {{ATTRIBUTES = (CodeSignOnCopy, RemoveHeadersOnCopy, ); }}; }};\n"
        ));
    }

    let mut file_refs = format!(
        "\t\t{app_ref_id} /* {exe}.app */ = {{isa = PBXFileReference; explicitFileType = wrapper.application; includeInIndex = 0; path = {}; sourceTree = BUILT_PRODUCTS_DIR; }};\n\
         \t\t{main_m_ref_id} /* main.m */ = {{isa = PBXFileReference; lastKnownFileType = sourcecode.c.objc; path = main.m; sourceTree = \"<group>\"; }};\n\
         \t\t{plist_ref_id} /* Info.plist */ = {{isa = PBXFileReference; lastKnownFileType = text.plist.xml; path = Info.plist; sourceTree = \"<group>\"; }};\n",
        pbx_quote(&format!("{exe}.app"))
    );
    if has_assets {
        file_refs.push_str(&format!(
            "\t\t{assets_ref_id} /* Assets.xcassets */ = {{isa = PBXFileReference; lastKnownFileType = folder.assetcatalog; path = Assets.xcassets; sourceTree = \"<group>\"; }};\n"
        ));
    }
    if has_bundled_assets {
        file_refs.push_str(&format!(
            "\t\t{app_assets_ref_id} /* assets */ = {{isa = PBXFileReference; lastKnownFileType = folder; path = assets; sourceTree = \"<group>\"; }};\n"
        ));
    }
    if has_asset_manifest {
        file_refs.push_str(&format!(
            "\t\t{asset_manifest_ref_id} /* assets.nvmanifest */ = {{isa = PBXFileReference; lastKnownFileType = file; path = assets.nvmanifest; sourceTree = \"<group>\"; }};\n"
        ));
    }
    if has_ent {
        file_refs.push_str(&format!(
            "\t\t{ent_ref_id} /* {ent_filename} */ = {{isa = PBXFileReference; lastKnownFileType = text.plist.entitlements; path = {}; sourceTree = \"<group>\"; }};\n",
            pbx_quote(&ent_filename)
        ));
    }
    if has_app_fw {
        file_refs.push_str(&format!(
            "\t\t{fw_ref_id} /* NvApp.framework */ = {{isa = PBXFileReference; lastKnownFileType = wrapper.framework; path = NvApp.framework; sourceTree = \"<group>\"; }};\n"
        ));
    }

    let mut main_group_children = format!(
        "\t\t\t\t{sources_group_id} /* Sources */,\n\
         \t\t\t\t{plist_ref_id} /* Info.plist */,\n"
    );
    if has_assets {
        main_group_children.push_str(&format!("\t\t\t\t{assets_ref_id} /* Assets.xcassets */,\n"));
    }
    if has_bundled_assets {
        main_group_children.push_str(&format!("\t\t\t\t{app_assets_ref_id} /* assets */,\n"));
    }
    if has_asset_manifest {
        main_group_children.push_str(&format!(
            "\t\t\t\t{asset_manifest_ref_id} /* assets.nvmanifest */,\n"
        ));
    }
    if has_ent {
        main_group_children.push_str(&format!("\t\t\t\t{ent_ref_id} /* {ent_filename} */,\n"));
    }
    if has_app_fw {
        main_group_children.push_str(&format!("\t\t\t\t{frameworks_group_id} /* Frameworks */,\n"));
    }

    let mut products_children = format!("\t\t\t\t{app_ref_id} /* {exe}.app */,\n");

    let mut extra_groups = if has_app_fw {
        format!(
            "\t\t{frameworks_group_id} /* Frameworks */ = {{\n\
             \t\t\tisa = PBXGroup;\n\
             \t\t\tchildren = (\n\
             \t\t\t\t{fw_ref_id} /* NvApp.framework */,\n\
             \t\t\t);\n\
             \t\t\tpath = Frameworks;\n\
             \t\t\tsourceTree = \"<group>\";\n\
             \t\t}};\n"
        )
    } else {
        String::new()
    };

    let mut target_phases = String::new();
    if has_app_fw {
        target_phases.push_str(&format!("\t\t\t\t{script_phase_id} /* [NV] Build Rust App */,\n"));
    }
    target_phases.push_str(&format!(
        "\t\t\t\t{sources_phase_id} /* Sources */,\n\
         \t\t\t\t{frameworks_phase_id} /* Frameworks */,\n"
    ));
    if has_any_resources {
        target_phases.push_str(&format!("\t\t\t\t{resources_phase_id} /* Resources */,\n"));
    }
    if has_app_fw {
        target_phases.push_str(&format!("\t\t\t\t{embed_phase_id} /* Embed Frameworks */,\n"));
    }

    let mut copy_files_entries = String::new();
    if has_app_fw {
        copy_files_entries.push_str(&format!(
            "\t\t{embed_phase_id} /* Embed Frameworks */ = {{\n\
             \t\t\tisa = PBXCopyFilesBuildPhase;\n\
             \t\t\tbuildActionMask = 2147483647;\n\
             \t\t\tdstPath = \"\";\n\
             \t\t\tdstSubfolderSpec = 10;\n\
             \t\t\tfiles = (\n\
             \t\t\t\t{fw_embed_build_id} /* NvApp.framework in Embed Frameworks */,\n\
             \t\t\t);\n\
             \t\t\tname = \"Embed Frameworks\";\n\
             \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
             \t\t}};\n"
        ));
    }

    let mut resources_entries = String::new();
    if has_any_resources {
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
        resources_entries.push_str(&format!(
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

    let mut shell_script_entries = String::new();
    if has_app_fw {
        shell_script_entries.push_str(&format!(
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

    let mut frameworks_phases = format!(
        "\t\t{frameworks_phase_id} /* Frameworks */ = {{\n\
         \t\t\tisa = PBXFrameworksBuildPhase;\n\
         \t\t\tbuildActionMask = 2147483647;\n\
         \t\t\tfiles = (\n\
         \t\t\t);\n\
         \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
         \t\t}};\n"
    );
    let mut sources_phases = format!(
        "\t\t{sources_phase_id} /* Sources */ = {{\n\
         \t\t\tisa = PBXSourcesBuildPhase;\n\
         \t\t\tbuildActionMask = 2147483647;\n\
         \t\t\tfiles = (\n\
         \t\t\t\t{main_m_build_id} /* main.m in Sources */,\n\
         \t\t\t);\n\
         \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
         \t\t}};\n"
    );

    let mut container_proxy_section = String::new();
    let mut target_dependency_section = String::new();
    let mut main_target_deps = String::new();
    let mut extra_targets = String::new();
    let mut project_targets_list = format!("\t\t\t\t{target_id} /* {exe} */,\n");
    let mut target_attributes = format!(
        "\t\t\t\t\t{target_id} = {{\n\
         \t\t\t\t\t\tCreatedOnToolsVersion = 16.0;\n\
         \t\t\t\t\t\tProvisioningStyle = Automatic;\n\
         \t\t\t\t\t}};\n"
    );
    let mut extra_build_configs = String::new();
    let mut extra_config_lists = String::new();
    let mut clip_target_id_out = None;

    if let Some(clip) = &spec.app_clip {
        let cexe = clip.executable;
        let clip_target_id = pbx_id(&format!("target:clip:{cexe}"));
        clip_target_id_out = Some(clip_target_id.clone());
        let clip_app_ref_id = pbx_id(&format!("fileref:clip-app:{cexe}"));
        let clip_plist_ref_id = pbx_id(&format!("fileref:ClipInfo.plist:{cexe}"));
        let clip_ent_filename = format!("{cexe}.entitlements");
        let clip_ent_ref_id = pbx_id(&format!("fileref:clip-entitlements:{cexe}"));
        let clip_main_m_build_id = pbx_id(&format!("buildfile:clip:main.m:{cexe}"));
        let clip_assets_build_id = pbx_id(&format!("buildfile:clip:Assets.xcassets:{cexe}"));
        let clip_app_assets_build_id = pbx_id(&format!("buildfile:clip:assets:{cexe}"));
        let clip_asset_manifest_build_id =
            pbx_id(&format!("buildfile:clip:assets.nvmanifest:{cexe}"));
        let clip_embed_in_main_build_id = pbx_id(&format!("buildfile:embed-clip:{cexe}"));

        let clip_sources_phase_id = pbx_id(&format!("phase:clip:sources:{cexe}"));
        let clip_frameworks_phase_id = pbx_id(&format!("phase:clip:frameworks:{cexe}"));
        let clip_resources_phase_id = pbx_id(&format!("phase:clip:resources:{cexe}"));
        let clip_embed_fw_phase_id = pbx_id(&format!("phase:clip:embed-frameworks:{cexe}"));
        let clip_script_phase_id = pbx_id(&format!("phase:clip:rust-script:{cexe}"));

        let clip_proxy_id = pbx_id(&format!("proxy:clip:{cexe}"));
        let clip_dep_id = pbx_id(&format!("dep:clip:{cexe}"));

        let clip_cfg_list_id = pbx_id(&format!("cfglist:clip:{cexe}"));
        let clip_debug_id = pbx_id(&format!("cfg:clip:debug:{cexe}"));
        let clip_release_id = pbx_id(&format!("cfg:clip:release:{cexe}"));

        let clip_fw_ref_id = if clip.distinct_framework {
            pbx_id(&format!("fileref:clip:NvApp.framework:{cexe}"))
        } else {
            fw_ref_id.clone()
        };
        let clip_fw_embed_build_id = pbx_id(&format!("buildfile:clip:embed:NvApp.framework:{cexe}"));

        let clip_assets_group_id = pbx_id(&format!("group:clip-assets:{cexe}"));
        let (clip_has_bundled_assets, clip_has_asset_manifest, clip_app_assets_ref_id, clip_asset_manifest_ref_id) =
            if let Some(stage_rel) = clip.assets_stage_rel_dir {
                let stage_dir = spec.out_dir.join(stage_rel);
                (
                    stage_dir.join(nativeview_resources::APP_ASSET_DIR).is_dir(),
                    stage_dir.join(nativeview_assets::ASSET_MANIFEST_FILENAME).is_file(),
                    pbx_id(&format!("fileref:clip:assets:{cexe}")),
                    pbx_id(&format!("fileref:clip:assets.nvmanifest:{cexe}")),
                )
            } else {
                (
                    has_bundled_assets,
                    has_asset_manifest,
                    app_assets_ref_id.clone(),
                    asset_manifest_ref_id.clone(),
                )
            };
        let clip_has_any_resources = has_assets || clip_has_bundled_assets || clip_has_asset_manifest;

        build_files.push_str(&format!(
            "\t\t{clip_main_m_build_id} /* main.m in Sources */ = {{isa = PBXBuildFile; fileRef = {main_m_ref_id} /* main.m */; }};\n\
             \t\t{clip_embed_in_main_build_id} /* {cexe}.app in Embed App Clips */ = {{isa = PBXBuildFile; fileRef = {clip_app_ref_id} /* {cexe}.app */; settings = {{ATTRIBUTES = (RemoveHeadersOnCopy, ); }}; }};\n"
        ));
        if has_assets {
            build_files.push_str(&format!(
                "\t\t{clip_assets_build_id} /* Assets.xcassets in Resources */ = {{isa = PBXBuildFile; fileRef = {assets_ref_id} /* Assets.xcassets */; }};\n"
            ));
        }
        if clip_has_bundled_assets {
            build_files.push_str(&format!(
                "\t\t{clip_app_assets_build_id} /* assets in Resources */ = {{isa = PBXBuildFile; fileRef = {clip_app_assets_ref_id} /* assets */; }};\n"
            ));
        }
        if clip_has_asset_manifest {
            build_files.push_str(&format!(
                "\t\t{clip_asset_manifest_build_id} /* assets.nvmanifest in Resources */ = {{isa = PBXBuildFile; fileRef = {clip_asset_manifest_ref_id} /* assets.nvmanifest */; }};\n"
            ));
        }
        if has_app_fw {
            build_files.push_str(&format!(
                "\t\t{clip_fw_embed_build_id} /* NvApp.framework in Embed Frameworks */ = {{isa = PBXBuildFile; fileRef = {clip_fw_ref_id} /* NvApp.framework */; settings = {{ATTRIBUTES = (CodeSignOnCopy, RemoveHeadersOnCopy, ); }}; }};\n"
            ));
        }

        file_refs.push_str(&format!(
            "\t\t{clip_app_ref_id} /* {cexe}.app */ = {{isa = PBXFileReference; explicitFileType = wrapper.application; includeInIndex = 0; path = {}; sourceTree = BUILT_PRODUCTS_DIR; }};\n\
             \t\t{clip_plist_ref_id} /* ClipInfo.plist */ = {{isa = PBXFileReference; lastKnownFileType = text.plist.xml; path = ClipInfo.plist; sourceTree = \"<group>\"; }};\n\
             \t\t{clip_ent_ref_id} /* {clip_ent_filename} */ = {{isa = PBXFileReference; lastKnownFileType = text.plist.entitlements; path = {}; sourceTree = \"<group>\"; }};\n",
            pbx_quote(&format!("{cexe}.app")),
            pbx_quote(&clip_ent_filename),
        ));
        if let Some(stage_rel) = clip.assets_stage_rel_dir
            && (clip_has_bundled_assets || clip_has_asset_manifest)
        {
            let mut clip_asset_group_children = String::new();
            if clip_has_bundled_assets {
                file_refs.push_str(&format!(
                    "\t\t{clip_app_assets_ref_id} /* assets */ = {{isa = PBXFileReference; lastKnownFileType = folder; path = assets; sourceTree = \"<group>\"; }};\n"
                ));
                clip_asset_group_children.push_str(&format!(
                    "\t\t\t\t{clip_app_assets_ref_id} /* assets */,\n"
                ));
            }
            if clip_has_asset_manifest {
                file_refs.push_str(&format!(
                    "\t\t{clip_asset_manifest_ref_id} /* assets.nvmanifest */ = {{isa = PBXFileReference; lastKnownFileType = file; path = assets.nvmanifest; sourceTree = \"<group>\"; }};\n"
                ));
                clip_asset_group_children.push_str(&format!(
                    "\t\t\t\t{clip_asset_manifest_ref_id} /* assets.nvmanifest */,\n"
                ));
            }
            main_group_children.push_str(&format!(
                "\t\t\t\t{clip_assets_group_id} /* {stage_rel} */,\n"
            ));
            extra_groups.push_str(&format!(
                "\t\t{clip_assets_group_id} /* {stage_rel} */ = {{\n\
                 \t\t\tisa = PBXGroup;\n\
                 \t\t\tchildren = (\n\
                 {clip_asset_group_children}\
                 \t\t\t);\n\
                 \t\t\tpath = {stage_rel_q};\n\
                 \t\t\tsourceTree = \"<group>\";\n\
                 \t\t}};\n",
                stage_rel_q = pbx_quote(stage_rel),
            ));
        }
        if has_app_fw && clip.distinct_framework {
            file_refs.push_str(&format!(
                "\t\t{clip_fw_ref_id} /* NvApp.framework */ = {{isa = PBXFileReference; lastKnownFileType = wrapper.framework; path = NvApp.framework; sourceTree = \"<group>\"; }};\n"
            ));
            main_group_children.push_str(&format!(
                "\t\t\t\t{clip_frameworks_group_id} /* ClipFrameworks */,\n"
            ));
            extra_groups.push_str(&format!(
                "\t\t{clip_frameworks_group_id} /* ClipFrameworks */ = {{\n\
                 \t\t\tisa = PBXGroup;\n\
                 \t\t\tchildren = (\n\
                 \t\t\t\t{clip_fw_ref_id} /* NvApp.framework */,\n\
                 \t\t\t);\n\
                 \t\t\tpath = ClipFrameworks;\n\
                 \t\t\tsourceTree = \"<group>\";\n\
                 \t\t}};\n"
            ));
        }

        main_group_children.push_str(&format!(
            "\t\t\t\t{clip_plist_ref_id} /* ClipInfo.plist */,\n\
             \t\t\t\t{clip_ent_ref_id} /* {clip_ent_filename} */,\n"
        ));
        products_children.push_str(&format!("\t\t\t\t{clip_app_ref_id} /* {cexe}.app */,\n"));

        target_phases.push_str(&format!(
            "\t\t\t\t{embed_clips_phase_id} /* Embed App Clips */,\n"
        ));
        copy_files_entries.push_str(&format!(
            "\t\t{embed_clips_phase_id} /* Embed App Clips */ = {{\n\
             \t\t\tisa = PBXCopyFilesBuildPhase;\n\
             \t\t\tbuildActionMask = 2147483647;\n\
             \t\t\tdstPath = \"$(CONTENTS_FOLDER_PATH)/AppClips\";\n\
             \t\t\tdstSubfolderSpec = 16;\n\
             \t\t\tfiles = (\n\
             \t\t\t\t{clip_embed_in_main_build_id} /* {cexe}.app in Embed App Clips */,\n\
             \t\t\t);\n\
             \t\t\tname = \"Embed App Clips\";\n\
             \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
             \t\t}};\n"
        ));

        let mut clip_target_phases = String::new();
        if has_app_fw {
            let script_path = if clip.distinct_framework {
                "build-rust-app-clip.sh"
            } else {
                "build-rust-app.sh"
            };
            let script_name = if clip.distinct_framework {
                "[NV] Build Rust App Clip"
            } else {
                "[NV] Build Rust App"
            };
            clip_target_phases
                .push_str(&format!("\t\t\t\t{clip_script_phase_id} /* {script_name} */,\n"));
            shell_script_entries.push_str(&format!(
                "\t\t{clip_script_phase_id} /* {script_name} */ = {{\n\
                 \t\t\tisa = PBXShellScriptBuildPhase;\n\
                 \t\t\talwaysOutOfDate = 1;\n\
                 \t\t\tbuildActionMask = 2147483647;\n\
                 \t\t\tfiles = (\n\
                 \t\t\t);\n\
                 \t\t\tinputFileListPaths = (\n\
                 \t\t\t);\n\
                 \t\t\tinputPaths = (\n\
                 \t\t\t);\n\
                 \t\t\tname = {sname};\n\
                 \t\t\toutputFileListPaths = (\n\
                 \t\t\t);\n\
                 \t\t\toutputPaths = (\n\
                 \t\t\t);\n\
                 \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
                 \t\t\tshellPath = /bin/sh;\n\
                 \t\t\tshellScript = \"\\\"$PROJECT_DIR/Scripts/{script_path}\\\"\\n\";\n\
                 \t\t}};\n",
                sname = pbx_quote(script_name),
            ));
        }
        clip_target_phases.push_str(&format!(
            "\t\t\t\t{clip_sources_phase_id} /* Sources */,\n\
             \t\t\t\t{clip_frameworks_phase_id} /* Frameworks */,\n"
        ));
        if clip_has_any_resources {
            let mut clip_res_files = String::new();
            if has_assets {
                clip_res_files.push_str(&format!(
                    "\t\t\t\t{clip_assets_build_id} /* Assets.xcassets in Resources */,\n"
                ));
            }
            if clip_has_bundled_assets {
                clip_res_files.push_str(&format!(
                    "\t\t\t\t{clip_app_assets_build_id} /* assets in Resources */,\n"
                ));
            }
            if clip_has_asset_manifest {
                clip_res_files.push_str(&format!(
                    "\t\t\t\t{clip_asset_manifest_build_id} /* assets.nvmanifest in Resources */,\n"
                ));
            }
            clip_target_phases
                .push_str(&format!("\t\t\t\t{clip_resources_phase_id} /* Resources */,\n"));
            resources_entries.push_str(&format!(
                "\t\t{clip_resources_phase_id} /* Resources */ = {{\n\
                 \t\t\tisa = PBXResourcesBuildPhase;\n\
                 \t\t\tbuildActionMask = 2147483647;\n\
                 \t\t\tfiles = (\n\
                 {clip_res_files}\
                 \t\t\t);\n\
                 \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
                 \t\t}};\n"
            ));
        }
        if has_app_fw {
            clip_target_phases.push_str(&format!(
                "\t\t\t\t{clip_embed_fw_phase_id} /* Embed Frameworks */,\n"
            ));
            copy_files_entries.push_str(&format!(
                "\t\t{clip_embed_fw_phase_id} /* Embed Frameworks */ = {{\n\
                 \t\t\tisa = PBXCopyFilesBuildPhase;\n\
                 \t\t\tbuildActionMask = 2147483647;\n\
                 \t\t\tdstPath = \"\";\n\
                 \t\t\tdstSubfolderSpec = 10;\n\
                 \t\t\tfiles = (\n\
                 \t\t\t\t{clip_fw_embed_build_id} /* NvApp.framework in Embed Frameworks */,\n\
                 \t\t\t);\n\
                 \t\t\tname = \"Embed Frameworks\";\n\
                 \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
                 \t\t}};\n"
            ));
        }

        sources_phases.push_str(&format!(
            "\t\t{clip_sources_phase_id} /* Sources */ = {{\n\
             \t\t\tisa = PBXSourcesBuildPhase;\n\
             \t\t\tbuildActionMask = 2147483647;\n\
             \t\t\tfiles = (\n\
             \t\t\t\t{clip_main_m_build_id} /* main.m in Sources */,\n\
             \t\t\t);\n\
             \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
             \t\t}};\n"
        ));
        frameworks_phases.push_str(&format!(
            "\t\t{clip_frameworks_phase_id} /* Frameworks */ = {{\n\
             \t\t\tisa = PBXFrameworksBuildPhase;\n\
             \t\t\tbuildActionMask = 2147483647;\n\
             \t\t\tfiles = (\n\
             \t\t\t);\n\
             \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
             \t\t}};\n"
        ));

        container_proxy_section = format!(
            "/* Begin PBXContainerItemProxy section */\n\
             \t\t{clip_proxy_id} /* PBXContainerItemProxy */ = {{\n\
             \t\t\tisa = PBXContainerItemProxy;\n\
             \t\t\tcontainerPortal = {project_id} /* Project object */;\n\
             \t\t\tproxyType = 1;\n\
             \t\t\tremoteGlobalIDString = {clip_target_id};\n\
             \t\t\tremoteInfo = {cexe_q};\n\
             \t\t}};\n\
             /* End PBXContainerItemProxy section */\n\n",
            cexe_q = pbx_quote(cexe),
        );
        target_dependency_section = format!(
            "/* Begin PBXTargetDependency section */\n\
             \t\t{clip_dep_id} /* PBXTargetDependency */ = {{\n\
             \t\t\tisa = PBXTargetDependency;\n\
             \t\t\ttarget = {clip_target_id} /* {cexe} */;\n\
             \t\t\ttargetProxy = {clip_proxy_id} /* PBXContainerItemProxy */;\n\
             \t\t}};\n\
             /* End PBXTargetDependency section */\n\n"
        );
        main_target_deps.push_str(&format!(
            "\t\t\t\t{clip_dep_id} /* PBXTargetDependency */,\n"
        ));

        extra_targets.push_str(&format!(
            "\t\t{clip_target_id} /* {cexe} */ = {{\n\
             \t\t\tisa = PBXNativeTarget;\n\
             \t\t\tbuildConfigurationList = {clip_cfg_list_id} /* Build configuration list for PBXNativeTarget \"{cexe}\" */;\n\
             \t\t\tbuildPhases = (\n\
             {clip_target_phases}\
             \t\t\t);\n\
             \t\t\tbuildRules = (\n\
             \t\t\t);\n\
             \t\t\tdependencies = (\n\
             \t\t\t);\n\
             \t\t\tname = {cexe_q};\n\
             \t\t\tproductName = {cexe_q};\n\
             \t\t\tproductReference = {clip_app_ref_id} /* {cexe}.app */;\n\
             \t\t\tproductType = \"com.apple.product-type.application.on-demand-install-capable\";\n\
             \t\t}};\n",
            cexe_q = pbx_quote(cexe),
        ));
        project_targets_list.push_str(&format!("\t\t\t\t{clip_target_id} /* {cexe} */,\n"));
        target_attributes.push_str(&format!(
            "\t\t\t\t\t{clip_target_id} = {{\n\
             \t\t\t\t\t\tCreatedOnToolsVersion = 16.0;\n\
             \t\t\t\t\t\tProvisioningStyle = Automatic;\n\
             \t\t\t\t\t}};\n"
        ));

        let mut clip_ldflags: Vec<String> = vec![
            "$(inherited)".to_owned(),
            "-ObjC".to_owned(),
            "-lc++".to_owned(),
            format!("$(PROJECT_DIR)/HostLibs/$(PLATFORM_NAME)/{}", clip.host_lib_name),
        ];
        if spec.static_app {
            clip_ldflags.push("-Wl,-u,_nv_get_interface".to_owned());
        }
        for fw in clip.frameworks {
            clip_ldflags.push("-framework".to_owned());
            clip_ldflags.push(fw.clone());
        }
        for fl in clip.link_flags {
            clip_ldflags.push(fl.clone());
        }
        let clip_ldflags_pbx: String = clip_ldflags
            .iter()
            .map(|f| format!("\t\t\t\t\t{},\n", pbx_quote(f)))
            .collect();

        let build_ver = spec.build_number.unwrap_or(spec.version);
        let clip_cfg_common = |is_release: bool| {
            let opt = if !is_release { "0" } else if spec.size_opt { "s" } else { "3" };
            let release_strip_lines = if is_release {
                "\t\t\t\tDEAD_CODE_STRIPPING = YES;\n\
                 \t\t\t\tDEPLOYMENT_POSTPROCESSING = YES;\n\
                 \t\t\t\tSTRIP_INSTALLED_PRODUCT = YES;\n\
                 \t\t\t\tSTRIP_STYLE = \"non-global\";\n"
            } else {
                ""
            };
            format!(
                "{icon_setting}\t\t\t\tASSETCATALOG_COMPILER_INCLUDE_ALL_APPICON_ASSETS = NO;\n\
                 \t\t\t\tCLANG_ENABLE_MODULES = YES;\n\
                 \t\t\t\tCLANG_ENABLE_OBJC_ARC = YES;\n\
                 \t\t\t\tCODE_SIGN_ENTITLEMENTS = {cent};\n\
                 \t\t\t\tCODE_SIGN_STYLE = Automatic;\n\
                 \t\t\t\tCURRENT_PROJECT_VERSION = {bver};\n\
                 {release_strip_lines}\
                 {team_line}\
                 \t\t\t\tENABLE_USER_SCRIPT_SANDBOXING = NO;\n\
                 \t\t\t\tGCC_OPTIMIZATION_LEVEL = {opt};\n\
                 \t\t\t\tGENERATE_INFOPLIST_FILE = NO;\n\
                 \t\t\t\tINFOPLIST_FILE = ClipInfo.plist;\n\
                 \t\t\t\tINFOPLIST_KEY_CFBundleDisplayName = {disp};\n\
                 \t\t\t\tIPHONEOS_DEPLOYMENT_TARGET = {min_ios};\n\
                 \t\t\t\tLD_RUNPATH_SEARCH_PATHS = (\n\
                 \t\t\t\t\t\"$(inherited)\",\n\
                 \t\t\t\t\t\"@executable_path/Frameworks\",\n\
                 \t\t\t\t);\n\
                 \t\t\t\tMARKETING_VERSION = {ver};\n\
                 \t\t\t\tOTHER_LDFLAGS = (\n\
                 {clip_ldflags_pbx}\
                 \t\t\t\t);\n\
                 \t\t\t\tPRODUCT_BUNDLE_IDENTIFIER = {bid};\n\
                 \t\t\t\tPRODUCT_NAME = {cexe_q};\n\
                 \t\t\t\tSDKROOT = iphoneos;\n\
                 \t\t\t\tSKIP_INSTALL = YES;\n\
                 \t\t\t\tSUPPORTED_PLATFORMS = \"iphoneos iphonesimulator\";\n\
                 \t\t\t\tTARGETED_DEVICE_FAMILY = \"1,2\";\n",
                cent = pbx_quote(&clip_ent_filename),
                bver = pbx_quote(build_ver),
                ver = pbx_quote(spec.version),
                disp = pbx_quote(clip.display_name),
                min_ios = pbx_quote(spec.min_ios),
                bid = pbx_quote(clip.bundle_id),
                cexe_q = pbx_quote(cexe),
            )
        };
        extra_build_configs.push_str(&format!(
            "\t\t{clip_debug_id} /* Debug */ = {{\n\
             \t\t\tisa = XCBuildConfiguration;\n\
             \t\t\tbuildSettings = {{\n\
             {dbg}\
             \t\t\t}};\n\
             \t\t\tname = Debug;\n\
             \t\t}};\n\
             \t\t{clip_release_id} /* Release */ = {{\n\
             \t\t\tisa = XCBuildConfiguration;\n\
             \t\t\tbuildSettings = {{\n\
             {rel}\
             \t\t\t}};\n\
             \t\t\tname = Release;\n\
             \t\t}};\n",
            dbg = clip_cfg_common(false),
            rel = clip_cfg_common(true),
        ));
        extra_config_lists.push_str(&format!(
            "\t\t{clip_cfg_list_id} /* Build configuration list for PBXNativeTarget \"{cexe}\" */ = {{\n\
             \t\t\tisa = XCConfigurationList;\n\
             \t\t\tbuildConfigurations = (\n\
             \t\t\t\t{clip_debug_id} /* Debug */,\n\
             \t\t\t\t{clip_release_id} /* Release */,\n\
             \t\t\t);\n\
             \t\t\tdefaultConfigurationIsVisible = 0;\n\
             \t\t\tdefaultConfigurationName = Debug;\n\
             \t\t}};\n"
        ));
    }

    main_group_children.push_str(&format!("\t\t\t\t{products_group_id} /* Products */,\n"));

    let resources_phase_section = if resources_entries.is_empty() {
        String::new()
    } else {
        format!(
            "/* Begin PBXResourcesBuildPhase section */\n\
             {resources_entries}\
             /* End PBXResourcesBuildPhase section */\n\n"
        )
    };

    let copy_files_section = if copy_files_entries.is_empty() {
        String::new()
    } else {
        format!(
            "/* Begin PBXCopyFilesBuildPhase section */\n\
             {copy_files_entries}\
             /* End PBXCopyFilesBuildPhase section */\n\n"
        )
    };

    let shell_script_section = if shell_script_entries.is_empty() {
        String::new()
    } else {
        format!(
            "/* Begin PBXShellScriptBuildPhase section */\n\
             {shell_script_entries}\
             /* End PBXShellScriptBuildPhase section */\n\n"
        )
    };

    let main_build_ver = spec.build_number.unwrap_or(spec.version);
    let target_cfg_common = |is_release: bool| {
        let opt = if !is_release { "0" } else if spec.size_opt { "s" } else { "3" };
        let release_strip_lines = if is_release {
            "\t\t\t\tDEAD_CODE_STRIPPING = YES;\n\
             \t\t\t\tDEPLOYMENT_POSTPROCESSING = YES;\n\
             \t\t\t\tSTRIP_INSTALLED_PRODUCT = YES;\n\
             \t\t\t\tSTRIP_STYLE = \"non-global\";\n"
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
        exe_q = pbx_quote(exe),
        min_ios_q = pbx_quote(spec.min_ios),
        tgt_debug_settings = target_cfg_common(false),
        tgt_release_settings = target_cfg_common(true),
    );
    (pbxproj, target_id, clip_target_id_out)
}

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

    let manifest_dir = spec.app_manifest_path.parent()
        .ok_or_else(|| format!("invalid manifest path '{}'", spec.app_manifest_path.display()))?;
    generate_ios_xcassets(manifest_dir, spec.app, &spec.out_dir.join("Assets.xcassets"))?;
    let (pbxproj, target_id, clip_target_id) = render_pbxproj(spec);
    let pbxproj_path = xcodeproj_dir.join("project.pbxproj");
    fs::write(&pbxproj_path, pbxproj)
        .map_err(|e| format!("failed to write '{}': {e}", pbxproj_path.display()))?;
    if cfg!(target_os = "macos") {
        run_checked("plutil", &["-lint".to_owned(), pbxproj_path.display().to_string()])?;
    }

    let scheme_path = schemes_dir.join(format!("{exe}.xcscheme"));
    fs::write(&scheme_path, render_xcscheme(exe, exe, &target_id))
        .map_err(|e| format!("failed to write '{}': {e}", scheme_path.display()))?;

    let clip_scheme_path = if let (Some(clip), Some(cid)) = (&spec.app_clip, clip_target_id.as_deref()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn emits_valid_deterministic_ios_xcodeproj_with_rust_phase_and_embed_framework() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("nv-xcode-proj-test-{nanos}"));
        let frameworks = vec!["UIKit".to_owned(), "Foundation".to_owned(), "Security".to_owned()];
        let link_flags = vec!["-liconv".to_owned()];
        let info_plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key>\n  <string>StudioApp</string>\n</dict>\n</plist>\n";
        let ent = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>com.apple.security.application-groups</key>\n  <array><string>group.io.nativeview.studio</string></array>\n</dict>\n</plist>\n";

        let spec = IosXcodeProjectSpec {
            out_dir: &dir,
            executable: "StudioApp",
            display_name: "Studio App",
            bundle_id: "io.github.nativeview.studio",
            version: "0.1.0",
            build_number: None,
            min_ios: "17.0",
            team_id: Some("A1B2C3D4E5"),
            info_plist_xml: info_plist,
            entitlements_xml: Some(ent),
            pair_only: false,
            static_app: false,
            frameworks: &frameworks,
            link_flags: &link_flags,
            app_manifest_path: Path::new("/repo/examples/studio/Cargo.toml"),
            app_package_name: "nativeview-studio-workspace",
            app_lib_name: "nativeview_studio_workspace",
            cargo_target_dir: Path::new("/repo/target"),
            framework_bundle_id: "io.github.nativeview.studio.nvapp",
            app: &Default::default(),
            app_clip: None,
            size_opt: false,
        };
        let out = emit_ios_xcode_project(&spec).expect("emit xcodeproj");
        assert!(out.pbxproj_path.is_file());
        assert!(out.scheme_path.is_file());
        assert!(out.main_m_path.is_file());
        assert!(out.entitlements_path.as_ref().is_some_and(|p| p.is_file()));
        assert!(out.build_script_path.as_ref().is_some_and(|p| p.is_file()));

        let pbx = fs::read_to_string(&out.pbxproj_path).unwrap();
        assert!(pbx.contains("CODE_SIGN_STYLE = Automatic;"));
        assert!(pbx.contains("DEVELOPMENT_TEAM = \"A1B2C3D4E5\";"));
        assert!(pbx.contains("ENABLE_USER_SCRIPT_SANDBOXING = NO;"));
        assert!(pbx.contains("CodeSignOnCopy"));
        assert!(pbx.contains("NvApp.framework"));
        assert!(pbx.contains("[NV] Build Rust App"));
        assert!(pbx.contains("\"-framework\",\n\t\t\t\t\t\"UIKit\","));
        assert!(pbx.contains("\"-liconv\""));

        let script = fs::read_to_string(out.build_script_path.unwrap()).unwrap();
        assert!(script.contains("NV_SKIP_CARGO_PHASE"));
        assert!(script.contains("<string>io.github.nativeview.studio.nvapp</string>"));
        assert!(script.contains("@rpath/NvApp.framework/NvApp"));

        let (pbx2, _, _) = render_pbxproj(&spec);
        assert_eq!(pbx, pbx2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pair_only_xcodeproj_omits_rust_build_phase_and_nvapp_framework() {
        let spec = IosXcodeProjectSpec {
            out_dir: Path::new("/tmp/unused"),
            executable: "NvPairShell",
            display_name: "NV Pair Shell",
            bundle_id: "io.github.nativeview.pair",
            version: "0.1.0",
            build_number: None,
            min_ios: "17.0",
            team_id: None,
            info_plist_xml: "",
            entitlements_xml: None,
            pair_only: true,
            static_app: false,
            frameworks: &["UIKit".to_owned()],
            link_flags: &[],
            app_manifest_path: Path::new("/repo/Cargo.toml"),
            app_package_name: "app",
            app_lib_name: "app",
            cargo_target_dir: Path::new("/repo/target"),
            framework_bundle_id: "io.github.nativeview.pair.nvapp",
            app: &Default::default(),
            app_clip: None,
            size_opt: false,
        };
        let (pbx, _, clip_id) = render_pbxproj(&spec);
        assert!(clip_id.is_none());
        assert!(!pbx.contains("NvApp.framework"));
        assert!(!pbx.contains("[NV] Build Rust App"));
        assert!(pbx.contains("DEVELOPMENT_TEAM = \"\";"));
    }

    #[test]
    fn emits_valid_xcodeproj_with_embedded_app_clip_target_and_scheme() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("nv-xcode-clip-test-{nanos}"));
        let frameworks = vec!["UIKit".to_owned(), "Foundation".to_owned()];
        let clip_features = vec!["native-clip".to_owned()];
        let info_plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key>\n  <string>Demo</string>\n</dict>\n</plist>\n";
        let clip_plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key>\n  <string>DemoClip</string>\n  <key>NSAppClip</key>\n  <dict/>\n</dict>\n</plist>\n";
        let clip_ent = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>com.apple.developer.parent-application-identifiers</key>\n  <array><string>A1B2C3D4E5.io.example.demo</string></array>\n</dict>\n</plist>\n";

        let spec = IosXcodeProjectSpec {
            out_dir: &dir,
            executable: "Demo",
            display_name: "Demo",
            bundle_id: "io.example.demo",
            version: "0.1.0",
            build_number: Some("42"),
            min_ios: "17.0",
            team_id: Some("A1B2C3D4E5"),
            info_plist_xml: info_plist,
            entitlements_xml: None,
            pair_only: false,
            static_app: false,
            frameworks: &frameworks,
            link_flags: &[],
            app_manifest_path: Path::new("/repo/Cargo.toml"),
            app_package_name: "demo",
            app_lib_name: "demo",
            cargo_target_dir: Path::new("/repo/target"),
            framework_bundle_id: "io.example.demo.nvapp",
            app: &Default::default(),
            app_clip: Some(super::super::xcode_script::IosAppClipXcodeSpec {
                executable: "DemoClip",
                display_name: "Demo",
                bundle_id: "io.example.demo.Clip",
                info_plist_xml: clip_plist,
                entitlements_xml: clip_ent,
                invocation_url: Some("https://example.com/demo"),
                app_manifest_path: Path::new("/repo/Cargo.toml"),
                app_package_name: "demo",
                app_lib_name: "demo",
                no_default_features: true,
                features: &clip_features,
                profile: None,
                distinct_framework: true,
                framework_bundle_id: "io.example.demo.Clip.nvapp",
                host_lib_name: "libnv_ios_host.a",
                frameworks: &frameworks,
                link_flags: &[],
                assets_stage_rel_dir: None,
            }),
            size_opt: false,
        };
        let out = emit_ios_xcode_project(&spec).expect("emit clip xcodeproj");
        assert!(out.clip_info_plist_path.as_ref().is_some_and(|p| p.is_file()));
        assert!(out.clip_entitlements_path.as_ref().is_some_and(|p| p.is_file()));
        assert!(out.clip_build_script_path.as_ref().is_some_and(|p| p.is_file()));
        assert!(out.clip_scheme_path.as_ref().is_some_and(|p| p.is_file()));

        let pbx = fs::read_to_string(&out.pbxproj_path).unwrap();
        assert!(pbx.contains("com.apple.product-type.application.on-demand-install-capable"));
        assert!(pbx.contains("$(CONTENTS_FOLDER_PATH)/AppClips"));
        assert!(pbx.contains("Embed App Clips"));
        assert!(pbx.contains("ClipFrameworks"));
        assert!(pbx.contains("SKIP_INSTALL = YES;"));
        assert!(pbx.contains("INFOPLIST_FILE = ClipInfo.plist;"));
        assert!(pbx.contains("CURRENT_PROJECT_VERSION = \"42\";"));
        assert!(pbx.contains("MARKETING_VERSION = \"0.1.0\";"));

        let clip_scheme = fs::read_to_string(out.clip_scheme_path.unwrap()).unwrap();
        assert!(clip_scheme.contains("_XCAppClipURL"));
        assert!(clip_scheme.contains("https://example.com/demo"));

        let clip_script = fs::read_to_string(out.clip_build_script_path.unwrap()).unwrap();
        assert!(clip_script.contains("--no-default-features"));
        assert!(clip_script.contains("--features 'native-clip'"));
        assert!(clip_script.contains("ClipFrameworks/NvApp.framework"));
        assert!(clip_script.contains("<key>CFBundleVersion</key>\n  <string>42</string>"));
        assert!(clip_script.contains("<key>CFBundleShortVersionString</key>\n  <string>0.1.0</string>"));
        assert!(clip_script.contains("-C strip=symbols -C opt-level=s"));
        assert!(clip_script.contains("strip -x \"$FW_DIR/NvApp\""));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn emits_clip_target_with_distinct_host_archive_and_custom_profile() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("nv-xcode-clip-opt-test-{nanos}"));
        let main_frameworks = vec!["UIKit".to_owned(), "AVFoundation".to_owned(), "Charts".to_owned()];
        let clip_frameworks = vec!["UIKit".to_owned(), "Foundation".to_owned()];
        let clip_link_flags = vec!["-lz".to_owned()];
        let info_plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key>\n  <string>Demo</string>\n</dict>\n</plist>\n";
        let clip_plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key>\n  <string>DemoClip</string>\n  <key>NSAppClip</key>\n  <dict/>\n</dict>\n</plist>\n";
        let clip_ent = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>com.apple.developer.parent-application-identifiers</key>\n  <array><string>A1B2C3D4E5.io.example.demo</string></array>\n</dict>\n</plist>\n";

        let spec = IosXcodeProjectSpec {
            out_dir: &dir,
            executable: "Demo",
            display_name: "Demo",
            bundle_id: "io.example.demo",
            version: "0.1.0",
            build_number: None,
            min_ios: "17.0",
            team_id: Some("A1B2C3D4E5"),
            info_plist_xml: info_plist,
            entitlements_xml: None,
            pair_only: false,
            static_app: false,
            frameworks: &main_frameworks,
            link_flags: &[],
            app_manifest_path: Path::new("/repo/Cargo.toml"),
            app_package_name: "demo",
            app_lib_name: "demo",
            cargo_target_dir: Path::new("/repo/target"),
            framework_bundle_id: "io.example.demo.nvapp",
            app: &Default::default(),
            app_clip: Some(super::super::xcode_script::IosAppClipXcodeSpec {
                executable: "DemoClip",
                display_name: "Demo",
                bundle_id: "io.example.demo.Clip",
                info_plist_xml: clip_plist,
                entitlements_xml: clip_ent,
                invocation_url: None,
                app_manifest_path: Path::new("/repo/Cargo.toml"),
                app_package_name: "demo",
                app_lib_name: "demo",
                no_default_features: false,
                features: &[],
                profile: Some("clip"),
                distinct_framework: true,
                framework_bundle_id: "io.example.demo.Clip.nvapp",
                host_lib_name: "libnv_ios_clip_host.a",
                frameworks: &clip_frameworks,
                link_flags: &clip_link_flags,
                assets_stage_rel_dir: None,
            }),
            size_opt: false,
        };
        let out = emit_ios_xcode_project(&spec).expect("emit clip opt xcodeproj");
        let pbx = fs::read_to_string(&out.pbxproj_path).unwrap();
        assert!(pbx.contains("$(PROJECT_DIR)/HostLibs/$(PLATFORM_NAME)/libnv_ios_host.a"));
        assert!(pbx.contains("$(PROJECT_DIR)/HostLibs/$(PLATFORM_NAME)/libnv_ios_clip_host.a"));
        assert!(pbx.contains("\"-lz\""));

        let clip_script = fs::read_to_string(out.clip_build_script_path.unwrap()).unwrap();
        assert!(clip_script.contains("HostLibs/$PLATFORM/libnv_ios_clip_host.a"));
        assert!(clip_script.contains("PROFILE='clip'"));
        assert!(clip_script.contains("CARGO_PROFILE_FLAG=\"--profile clip\""));
        assert!(!clip_script.contains("-C opt-level=s"));
        assert!(clip_script.contains("strip -x \"$FW_DIR/NvApp\""));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn emits_distinct_main_and_clip_asset_refs_when_clip_overrides_assets() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("nv-xcode-clip-assets-test-{nanos}"));
        // Main app: bundle mode (assets/ only, no assets.nvmanifest).
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(dir.join("assets/logo.png"), b"main-logo").unwrap();
        // App Clip override: hybrid mode in clip-assets-stage/ (subset assets/ + assets.nvmanifest).
        let clip_stage = dir.join("clip-assets-stage");
        fs::create_dir_all(clip_stage.join("assets")).unwrap();
        fs::write(clip_stage.join("assets/logo.png"), b"clip-logo").unwrap();
        fs::write(clip_stage.join("assets.nvmanifest"), b"NVAM0001").unwrap();

        let frameworks = vec!["UIKit".to_owned()];
        let spec = IosXcodeProjectSpec {
            out_dir: &dir,
            executable: "Demo",
            display_name: "Demo",
            bundle_id: "io.example.demo",
            version: "0.1.0",
            build_number: None,
            min_ios: "17.0",
            team_id: Some("A1B2C3D4E5"),
            info_plist_xml: "",
            entitlements_xml: None,
            pair_only: true,
            static_app: false,
            frameworks: &frameworks,
            link_flags: &[],
            app_manifest_path: Path::new("/repo/Cargo.toml"),
            app_package_name: "demo",
            app_lib_name: "demo",
            cargo_target_dir: Path::new("/repo/target"),
            framework_bundle_id: "io.example.demo.nvapp",
            app: &Default::default(),
            app_clip: Some(super::super::xcode_script::IosAppClipXcodeSpec {
                executable: "DemoClip",
                display_name: "Demo",
                bundle_id: "io.example.demo.Clip",
                info_plist_xml: "",
                entitlements_xml: "",
                invocation_url: None,
                app_manifest_path: Path::new("/repo/Cargo.toml"),
                app_package_name: "demo",
                app_lib_name: "demo",
                no_default_features: false,
                features: &[],
                profile: None,
                distinct_framework: false,
                framework_bundle_id: "io.example.demo.Clip.nvapp",
                host_lib_name: "libnv_ios_host.a",
                frameworks: &frameworks,
                link_flags: &[],
                assets_stage_rel_dir: Some("clip-assets-stage"),
            }),
            size_opt: false,
        };
        let (pbx, _, _) = render_pbxproj(&spec);
        let main_assets_ref = pbx_id("fileref:assets:Demo");
        let clip_assets_ref = pbx_id("fileref:clip:assets:DemoClip");
        let clip_manifest_ref = pbx_id("fileref:clip:assets.nvmanifest:DemoClip");
        let main_assets_build = pbx_id("buildfile:resources:assets:Demo");
        let clip_assets_build = pbx_id("buildfile:clip:assets:DemoClip");
        let clip_manifest_build = pbx_id("buildfile:clip:assets.nvmanifest:DemoClip");

        assert_ne!(main_assets_ref, clip_assets_ref);
        assert!(pbx.contains("path = \"clip-assets-stage\";"));
        assert!(pbx.contains(&format!("{main_assets_build} /* assets in Resources */ = {{isa = PBXBuildFile; fileRef = {main_assets_ref} /* assets */; }};")));
        assert!(pbx.contains(&format!("{clip_assets_build} /* assets in Resources */ = {{isa = PBXBuildFile; fileRef = {clip_assets_ref} /* assets */; }};")));
        assert!(pbx.contains(&format!("{clip_manifest_build} /* assets.nvmanifest in Resources */ = {{isa = PBXBuildFile; fileRef = {clip_manifest_ref} /* assets.nvmanifest */; }};")));

        let _ = fs::remove_dir_all(&dir);
    }
}
