//! App Clip `project.pbxproj` section emitter and shared section accumulator for `xcode_proj`.

use super::super::xcode_script::{pbx_id, pbx_quote, IosAppClipXcodeSpec, IosXcodeProjectSpec};

pub(super) struct PbxSections {
    pub(super) build_files: String,
    pub(super) file_refs: String,
    pub(super) main_group_children: String,
    pub(super) products_children: String,
    pub(super) extra_groups: String,
    pub(super) target_phases: String,
    pub(super) copy_files_entries: String,
    pub(super) resources_entries: String,
    pub(super) shell_script_entries: String,
    pub(super) frameworks_phases: String,
    pub(super) sources_phases: String,
    pub(super) container_proxy_section: String,
    pub(super) target_dependency_section: String,
    pub(super) main_target_deps: String,
    pub(super) extra_targets: String,
    pub(super) project_targets_list: String,
    pub(super) target_attributes: String,
    pub(super) extra_build_configs: String,
    pub(super) extra_config_lists: String,
}

impl PbxSections {
    pub(super) fn new(
        exe: &str,
        target_id: &str,
        app_ref_id: &str,
        main_m_ref_id: &str,
        main_m_build_id: &str,
        plist_ref_id: &str,
        sources_group_id: &str,
    ) -> Self {
        Self {
            build_files: format!(
                "\t\t{main_m_build_id} /* main.m in Sources */ = {{isa = PBXBuildFile; fileRef = {main_m_ref_id} /* main.m */; }};\n"
            ),
            file_refs: format!(
                "\t\t{app_ref_id} /* {exe}.app */ = {{isa = PBXFileReference; explicitFileType = wrapper.application; includeInIndex = 0; path = {}; sourceTree = BUILT_PRODUCTS_DIR; }};\n\
                 \t\t{main_m_ref_id} /* main.m */ = {{isa = PBXFileReference; lastKnownFileType = sourcecode.c.objc; path = main.m; sourceTree = \"<group>\"; }};\n\
                 \t\t{plist_ref_id} /* Info.plist */ = {{isa = PBXFileReference; lastKnownFileType = text.plist.xml; path = Info.plist; sourceTree = \"<group>\"; }};\n",
                pbx_quote(&format!("{exe}.app"))
            ),
            main_group_children: format!(
                "\t\t\t\t{sources_group_id} /* Sources */,\n\
                 \t\t\t\t{plist_ref_id} /* Info.plist */,\n"
            ),
            products_children: format!("\t\t\t\t{app_ref_id} /* {exe}.app */,\n"),
            extra_groups: String::new(),
            target_phases: String::new(),
            copy_files_entries: String::new(),
            resources_entries: String::new(),
            shell_script_entries: String::new(),
            frameworks_phases: String::new(),
            sources_phases: String::new(),
            container_proxy_section: String::new(),
            target_dependency_section: String::new(),
            main_target_deps: String::new(),
            extra_targets: String::new(),
            project_targets_list: format!("\t\t\t\t{target_id} /* {exe} */,\n"),
            target_attributes: format!(
                "\t\t\t\t\t{target_id} = {{\n\
                 \t\t\t\t\t\tCreatedOnToolsVersion = 16.0;\n\
                 \t\t\t\t\t\tProvisioningStyle = Automatic;\n\
                 \t\t\t\t\t}};\n"
            ),
            extra_build_configs: String::new(),
            extra_config_lists: String::new(),
        }
    }
}

pub(super) struct ClipPbxInput<'a> {
    pub(super) project_id: &'a str,
    pub(super) main_m_ref_id: &'a str,
    pub(super) assets_ref_id: &'a str,
    pub(super) app_assets_ref_id: &'a str,
    pub(super) asset_manifest_ref_id: &'a str,
    pub(super) fw_ref_id: &'a str,
    pub(super) has_assets: bool,
    pub(super) has_bundled_assets: bool,
    pub(super) has_asset_manifest: bool,
    pub(super) has_app_fw: bool,
    pub(super) icon_setting: &'a str,
    pub(super) team_line: &'a str,
}

pub(super) fn append_app_clip_pbx(
    spec: &IosXcodeProjectSpec<'_>,
    clip: &IosAppClipXcodeSpec<'_>,
    ctx: &ClipPbxInput<'_>,
    sec: &mut PbxSections,
) -> String {
    let exe = spec.executable;
    let cexe = clip.executable;
    let clip_target_id = pbx_id(&format!("target:clip:{cexe}"));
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
    let clip_frameworks_group_id = pbx_id(&format!("group:clip-frameworks:{exe}"));
    let embed_clips_phase_id = pbx_id(&format!("phase:embed-app-clips:{exe}"));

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
        ctx.fw_ref_id.to_owned()
    };
    let clip_fw_embed_build_id = pbx_id(&format!("buildfile:clip:embed:NvApp.framework:{cexe}"));
    let clip_privacy_ref_id = pbx_id(&format!("fileref:clip:PrivacyInfo.xcprivacy:{cexe}"));
    let clip_privacy_build_id = pbx_id(&format!("buildfile:clip:PrivacyInfo.xcprivacy:{cexe}"));
    let clip_has_privacy = clip.privacy_manifest_xml.is_some();
    let clip_extra_fws: Vec<&str> = clip
        .extra_framework_bundles
        .iter()
        .map(String::as_str)
        .filter(|n| n.ends_with(".framework") && *n != "NvApp.framework")
        .collect();
    let clip_has_embed_fws = ctx.has_app_fw || !clip_extra_fws.is_empty();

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
                ctx.has_bundled_assets,
                ctx.has_asset_manifest,
                ctx.app_assets_ref_id.to_owned(),
                ctx.asset_manifest_ref_id.to_owned(),
            )
        };
    let clip_has_any_resources =
        ctx.has_assets || clip_has_bundled_assets || clip_has_asset_manifest || clip_has_privacy;

    sec.build_files.push_str(&format!(
        "\t\t{clip_main_m_build_id} /* main.m in Sources */ = {{isa = PBXBuildFile; fileRef = {} /* main.m */; }};\n\
         \t\t{clip_embed_in_main_build_id} /* {cexe}.app in Embed App Clips */ = {{isa = PBXBuildFile; fileRef = {clip_app_ref_id} /* {cexe}.app */; settings = {{ATTRIBUTES = (RemoveHeadersOnCopy, ); }}; }};\n",
        ctx.main_m_ref_id
    ));
    if ctx.has_assets {
        sec.build_files.push_str(&format!(
            "\t\t{clip_assets_build_id} /* Assets.xcassets in Resources */ = {{isa = PBXBuildFile; fileRef = {} /* Assets.xcassets */; }};\n",
            ctx.assets_ref_id
        ));
    }
    if clip_has_bundled_assets {
        sec.build_files.push_str(&format!(
            "\t\t{clip_app_assets_build_id} /* assets in Resources */ = {{isa = PBXBuildFile; fileRef = {clip_app_assets_ref_id} /* assets */; }};\n"
        ));
    }
    if clip_has_asset_manifest {
        sec.build_files.push_str(&format!(
            "\t\t{clip_asset_manifest_build_id} /* assets.nvmanifest in Resources */ = {{isa = PBXBuildFile; fileRef = {clip_asset_manifest_ref_id} /* assets.nvmanifest */; }};\n"
        ));
    }
    if clip_has_privacy {
        sec.build_files.push_str(&format!(
            "\t\t{clip_privacy_build_id} /* PrivacyInfo.xcprivacy in Resources */ = {{isa = PBXBuildFile; fileRef = {clip_privacy_ref_id} /* PrivacyInfo.xcprivacy */; }};\n"
        ));
        sec.file_refs.push_str(&format!(
            "\t\t{clip_privacy_ref_id} /* PrivacyInfo.xcprivacy */ = {{isa = PBXFileReference; lastKnownFileType = text.plist.xml; path = \"clip-privacy/PrivacyInfo.xcprivacy\"; sourceTree = \"<group>\"; }};\n"
        ));
        sec.main_group_children.push_str(&format!(
            "\t\t\t\t{clip_privacy_ref_id} /* PrivacyInfo.xcprivacy */,\n"
        ));
    }
    let mut clip_fw_group_children = String::new();
    let mut clip_link_fw_files = String::new();
    let mut clip_embed_fw_files = String::new();
    if ctx.has_app_fw {
        sec.build_files.push_str(&format!(
            "\t\t{clip_fw_embed_build_id} /* NvApp.framework in Embed Frameworks */ = {{isa = PBXBuildFile; fileRef = {clip_fw_ref_id} /* NvApp.framework */; settings = {{ATTRIBUTES = (CodeSignOnCopy, RemoveHeadersOnCopy, ); }}; }};\n"
        ));
        clip_embed_fw_files.push_str(&format!(
            "\t\t\t\t{clip_fw_embed_build_id} /* NvApp.framework in Embed Frameworks */,\n"
        ));
    }
    for fw_bundle in &clip_extra_fws {
        let ref_id = pbx_id(&format!("fileref:clip:framework:{fw_bundle}:{cexe}"));
        let link_id = pbx_id(&format!("buildfile:clip:link:{fw_bundle}:{cexe}"));
        let embed_id = pbx_id(&format!("buildfile:clip:embed:{fw_bundle}:{cexe}"));
        let q = pbx_quote(fw_bundle);
        sec.build_files.push_str(&format!(
            "\t\t{link_id} /* {fw_bundle} in Frameworks */ = {{isa = PBXBuildFile; fileRef = {ref_id} /* {fw_bundle} */; }};\n\
             \t\t{embed_id} /* {fw_bundle} in Embed Frameworks */ = {{isa = PBXBuildFile; fileRef = {ref_id} /* {fw_bundle} */; settings = {{ATTRIBUTES = (CodeSignOnCopy, RemoveHeadersOnCopy, ); }}; }};\n"
        ));
        sec.file_refs.push_str(&format!(
            "\t\t{ref_id} /* {fw_bundle} */ = {{isa = PBXFileReference; lastKnownFileType = wrapper.framework; path = {q}; sourceTree = \"<group>\"; }};\n"
        ));
        clip_fw_group_children.push_str(&format!("\t\t\t\t{ref_id} /* {fw_bundle} */,\n"));
        clip_link_fw_files.push_str(&format!("\t\t\t\t{link_id} /* {fw_bundle} in Frameworks */,\n"));
        clip_embed_fw_files.push_str(&format!(
            "\t\t\t\t{embed_id} /* {fw_bundle} in Embed Frameworks */,\n"
        ));
    }

    sec.file_refs.push_str(&format!(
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
            sec.file_refs.push_str(&format!(
                "\t\t{clip_app_assets_ref_id} /* assets */ = {{isa = PBXFileReference; lastKnownFileType = folder; path = assets; sourceTree = \"<group>\"; }};\n"
            ));
            clip_asset_group_children
                .push_str(&format!("\t\t\t\t{clip_app_assets_ref_id} /* assets */,\n"));
        }
        if clip_has_asset_manifest {
            sec.file_refs.push_str(&format!(
                "\t\t{clip_asset_manifest_ref_id} /* assets.nvmanifest */ = {{isa = PBXFileReference; lastKnownFileType = file; path = assets.nvmanifest; sourceTree = \"<group>\"; }};\n"
            ));
            clip_asset_group_children.push_str(&format!(
                "\t\t\t\t{clip_asset_manifest_ref_id} /* assets.nvmanifest */,\n"
            ));
        }
        sec.main_group_children
            .push_str(&format!("\t\t\t\t{clip_assets_group_id} /* {stage_rel} */,\n"));
        sec.extra_groups.push_str(&format!(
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
    if (ctx.has_app_fw && clip.distinct_framework) || !clip_extra_fws.is_empty() {
        if ctx.has_app_fw && clip.distinct_framework {
            sec.file_refs.push_str(&format!(
                "\t\t{clip_fw_ref_id} /* NvApp.framework */ = {{isa = PBXFileReference; lastKnownFileType = wrapper.framework; path = NvApp.framework; sourceTree = \"<group>\"; }};\n"
            ));
            clip_fw_group_children = format!(
                "\t\t\t\t{clip_fw_ref_id} /* NvApp.framework */,\n{clip_fw_group_children}"
            );
        }
        sec.main_group_children
            .push_str(&format!("\t\t\t\t{clip_frameworks_group_id} /* ClipFrameworks */,\n"));
        sec.extra_groups.push_str(&format!(
            "\t\t{clip_frameworks_group_id} /* ClipFrameworks */ = {{\n\
             \t\t\tisa = PBXGroup;\n\
             \t\t\tchildren = (\n\
             {clip_fw_group_children}\
             \t\t\t);\n\
             \t\t\tpath = ClipFrameworks;\n\
             \t\t\tsourceTree = \"<group>\";\n\
             \t\t}};\n"
        ));
    }

    sec.main_group_children.push_str(&format!(
        "\t\t\t\t{clip_plist_ref_id} /* ClipInfo.plist */,\n\
         \t\t\t\t{clip_ent_ref_id} /* {clip_ent_filename} */,\n"
    ));
    sec.products_children
        .push_str(&format!("\t\t\t\t{clip_app_ref_id} /* {cexe}.app */,\n"));

    sec.target_phases
        .push_str(&format!("\t\t\t\t{embed_clips_phase_id} /* Embed App Clips */,\n"));
    sec.copy_files_entries.push_str(&format!(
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
    if ctx.has_app_fw {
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
        clip_target_phases.push_str(&format!("\t\t\t\t{clip_script_phase_id} /* {script_name} */,\n"));
        sec.shell_script_entries.push_str(&format!(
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
        if ctx.has_assets {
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
        if clip_has_privacy {
            clip_res_files.push_str(&format!(
                "\t\t\t\t{clip_privacy_build_id} /* PrivacyInfo.xcprivacy in Resources */,\n"
            ));
        }
        clip_target_phases.push_str(&format!("\t\t\t\t{clip_resources_phase_id} /* Resources */,\n"));
        sec.resources_entries.push_str(&format!(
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
    if clip_has_embed_fws {
        clip_target_phases
            .push_str(&format!("\t\t\t\t{clip_embed_fw_phase_id} /* Embed Frameworks */,\n"));
        sec.copy_files_entries.push_str(&format!(
            "\t\t{clip_embed_fw_phase_id} /* Embed Frameworks */ = {{\n\
             \t\t\tisa = PBXCopyFilesBuildPhase;\n\
             \t\t\tbuildActionMask = 2147483647;\n\
             \t\t\tdstPath = \"\";\n\
             \t\t\tdstSubfolderSpec = 10;\n\
             \t\t\tfiles = (\n\
             {clip_embed_fw_files}\
             \t\t\t);\n\
             \t\t\tname = \"Embed Frameworks\";\n\
             \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
             \t\t}};\n"
        ));
    }

    sec.sources_phases.push_str(&format!(
        "\t\t{clip_sources_phase_id} /* Sources */ = {{\n\
         \t\t\tisa = PBXSourcesBuildPhase;\n\
         \t\t\tbuildActionMask = 2147483647;\n\
         \t\t\tfiles = (\n\
         \t\t\t\t{clip_main_m_build_id} /* main.m in Sources */,\n\
         \t\t\t);\n\
         \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
         \t\t}};\n"
    ));
    sec.frameworks_phases.push_str(&format!(
        "\t\t{clip_frameworks_phase_id} /* Frameworks */ = {{\n\
         \t\t\tisa = PBXFrameworksBuildPhase;\n\
         \t\t\tbuildActionMask = 2147483647;\n\
         \t\t\tfiles = (\n\
         {clip_link_fw_files}\
         \t\t\t);\n\
         \t\t\trunOnlyForDeploymentPostprocessing = 0;\n\
         \t\t}};\n"
    ));

    sec.container_proxy_section = format!(
        "/* Begin PBXContainerItemProxy section */\n\
         \t\t{clip_proxy_id} /* PBXContainerItemProxy */ = {{\n\
         \t\t\tisa = PBXContainerItemProxy;\n\
         \t\t\tcontainerPortal = {} /* Project object */;\n\
         \t\t\tproxyType = 1;\n\
         \t\t\tremoteGlobalIDString = {clip_target_id};\n\
         \t\t\tremoteInfo = {cexe_q};\n\
         \t\t}};\n\
         /* End PBXContainerItemProxy section */\n\n",
        ctx.project_id,
        cexe_q = pbx_quote(cexe),
    );
    sec.target_dependency_section = format!(
        "/* Begin PBXTargetDependency section */\n\
         \t\t{clip_dep_id} /* PBXTargetDependency */ = {{\n\
         \t\t\tisa = PBXTargetDependency;\n\
         \t\t\ttarget = {clip_target_id} /* {cexe} */;\n\
         \t\t\ttargetProxy = {clip_proxy_id} /* PBXContainerItemProxy */;\n\
         \t\t}};\n\
         /* End PBXTargetDependency section */\n\n"
    );
    sec.main_target_deps
        .push_str(&format!("\t\t\t\t{clip_dep_id} /* PBXTargetDependency */,\n"));

    sec.extra_targets.push_str(&format!(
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
    sec.project_targets_list
        .push_str(&format!("\t\t\t\t{clip_target_id} /* {cexe} */,\n"));
    sec.target_attributes.push_str(&format!(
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
        format!(
            "{icon}\t\t\t\tASSETCATALOG_COMPILER_INCLUDE_ALL_APPICON_ASSETS = NO;\n\
             \t\t\t\tCLANG_ENABLE_MODULES = YES;\n\
             \t\t\t\tCLANG_ENABLE_OBJC_ARC = YES;\n\
             \t\t\t\tCODE_SIGN_ENTITLEMENTS = {cent};\n\
             \t\t\t\tCODE_SIGN_STYLE = Automatic;\n\
             \t\t\t\tCURRENT_PROJECT_VERSION = {bver};\n\
             {release_strip_lines}\
             {team}\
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
            icon = ctx.icon_setting,
            cent = pbx_quote(&clip_ent_filename),
            bver = pbx_quote(build_ver),
            team = ctx.team_line,
            ver = pbx_quote(spec.version),
            disp = pbx_quote(clip.display_name),
            min_ios = pbx_quote(spec.min_ios),
            bid = pbx_quote(clip.bundle_id),
            cexe_q = pbx_quote(cexe),
        )
    };
    sec.extra_build_configs.push_str(&format!(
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
    sec.extra_config_lists.push_str(&format!(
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

    clip_target_id
}
