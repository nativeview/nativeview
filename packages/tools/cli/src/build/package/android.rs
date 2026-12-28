//! Universal multi-ABI Android `.apk` and `.aab` (`bundleRelease`) packager for all NativeView
//! Android apps and Companion builds, honoring `[android].abis` / `--abis`,
//! `[android.updater].distribution` (`play` vs `direct`), and release signing via Gradle +
//! `signing/android.rs::execute_android_aab_signing`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{
    AndroidShell, AndroidUpdaterDistribution, ManifestAppInfo, NvManifest,
};

use crate::build::android::bundle::{find_gradle_apk, run_checked};
use crate::build::android::compose::{compose_project_dir, synthesize_compose_project};
use crate::build::android::multi_abi::{
    android_abi_rust_triple, compile_multi_abi_android_app_libs, resolve_android_abis,
    stage_multi_abi_jnilibs,
};
use crate::build::android::tools::{
    apply_jdk_env, jdk_env_map, jdk_tool, AndroidToolchain, JdkRequirement, SelectedJdk,
};
use crate::build::assets_stage::{stage_assets, AssetStageSpec};
use crate::build::options::AppFeatureSelection;
use crate::build::package::zip::list_zip_entry_names;
use crate::build::package::{resolved_artifact_stem, PackageArtifact, PackageFormat};
use crate::build::signing::android::{
    apply_gradle_signing_env, build_android_aab_sign_commands, execute_android_aab_signing,
    verify_android_aab_signature, ResolvedAndroidSigning,
};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{AppContext, BuildProfile, NvSdkRoot};
use crate::deploy::google_play::inspect::{inspect_play_artifact_manifest, PlayArtifactKind};

const REQUEST_INSTALL_PACKAGES_PERMISSION: &str = "android.permission.REQUEST_INSTALL_PACKAGES";

/// Inputs for universal Android `.apk` / `.aab` packaging (`nv package -t android`).
pub(crate) struct AndroidPackageSpec<'a> {
    pub app: &'a AppContext,
    pub sdk_root: &'a NvSdkRoot,
    pub manifest: &'a NvManifest,
    pub out_dir: &'a Path,
    pub profile: BuildProfile,
    pub shell: AndroidShell,
    pub formats: &'a [PackageFormat],
    pub cli_abis: Option<&'a [String]>,
    pub wire_enabled: bool,
    pub static_link: bool,
    pub features: AppFeatureSelection<'a>,
    pub pair_only: bool,
    pub signing: &'a ResolvedAndroidSigning,
}

/// Packaged Android deliverables produced by [`package_android_app`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AndroidPackageOutput {
    pub app_id: String,
    pub abis: Vec<String>,
    pub artifacts: Vec<PackageArtifact>,
    pub signed: bool,
    pub signing_summary: String,
}

fn android_signing_filename_suffix(signing: &ResolvedAndroidSigning) -> &'static str {
    match signing {
        ResolvedAndroidSigning::Release(_) => "",
        ResolvedAndroidSigning::Disabled => "-unsigned",
        ResolvedAndroidSigning::Debug { .. } => "-debug",
    }
}

/// Output `.apk` path for universal Android packaging.
pub(crate) fn android_package_apk_path_for(
    out_dir: &Path,
    stem: &str,
    version: &str,
    signing: &ResolvedAndroidSigning,
) -> PathBuf {
    let suffix = android_signing_filename_suffix(signing);
    out_dir.join(format!("{stem}-v{version}{suffix}.apk"))
}

/// Output `.aab` path for universal Android packaging.
pub(crate) fn android_package_aab_path_for(
    out_dir: &Path,
    stem: &str,
    version: &str,
    signing: &ResolvedAndroidSigning,
) -> PathBuf {
    let suffix = android_signing_filename_suffix(signing);
    out_dir.join(format!("{stem}-v{version}{suffix}.aab"))
}

/// Enforces `[android.updater].distribution` Play compliance before packaging.
pub(crate) fn validate_android_distribution_policy(manifest: &NvManifest) -> Result<(), String> {
    if manifest.android.updater.distribution == AndroidUpdaterDistribution::Play
        && manifest.android.permissions.iter().any(|p| {
            p.name.eq_ignore_ascii_case(REQUEST_INSTALL_PACKAGES_PERMISSION)
                || p.name.eq_ignore_ascii_case("REQUEST_INSTALL_PACKAGES")
        })
    {
        return Err(
            "android.permission.REQUEST_INSTALL_PACKAGES is forbidden when [android.updater].distribution = \"play\" (Google Play policy rejects APK sideloading); remove the permission or set [android.updater] distribution = \"direct\" for non-Play distribution"
                .to_owned(),
        );
    }
    Ok(())
}

/// Resolves which Android package formats (`apk` / `aab`) to emit from CLI / manifest defaults.
pub(crate) fn resolve_android_package_formats(
    manifest: &NvManifest,
    requested: &[PackageFormat],
    release_signed: bool,
) -> Result<Vec<PackageFormat>, String> {
    let mut out = Vec::new();
    if !requested.is_empty() {
        for &fmt in requested {
            if !matches!(fmt, PackageFormat::Apk | PackageFormat::Aab) {
                return Err(format!(
                    "unsupported Android package format '{}' (expected apk or aab)",
                    fmt.as_str()
                ));
            }
            if !out.contains(&fmt) {
                out.push(fmt);
            }
        }
        return Ok(out);
    }
    if !manifest.package.android.formats.is_empty() {
        for raw in &manifest.package.android.formats {
            let fmt = PackageFormat::parse(raw)?;
            if !matches!(fmt, PackageFormat::Apk | PackageFormat::Aab) {
                return Err(format!(
                    "unsupported Android package format '{}' in [package.android].formats",
                    raw
                ));
            }
            if !out.contains(&fmt) {
                out.push(fmt);
            }
        }
        return Ok(out);
    }
    out.push(PackageFormat::Apk);
    if release_signed {
        out.push(PackageFormat::Aab);
    }
    Ok(out)
}

/// Resolves the Gradle tasks (`assembleRelease`, `bundleRelease`, `assembleDebug`, `bundleDebug`)
/// required for the requested Android package formats and signing state.
///
/// Explicitly unsigned release builds (`ResolvedAndroidSigning::Disabled` + `release_profile`)
/// run the `Release` tasks (producing unsigned release artifacts) and NEVER fall back to debug.
pub(crate) fn resolve_gradle_package_tasks(
    formats: &[PackageFormat],
    signing: &ResolvedAndroidSigning,
    release_profile: bool,
) -> Vec<&'static str> {
    let use_release = match signing {
        ResolvedAndroidSigning::Release(_) => true,
        ResolvedAndroidSigning::Disabled => release_profile,
        ResolvedAndroidSigning::Debug { .. } => false,
    };
    let mut tasks = Vec::new();
    if formats.contains(&PackageFormat::Apk) {
        tasks.push(if use_release { "assembleRelease" } else { "assembleDebug" });
    }
    if formats.contains(&PackageFormat::Aab) {
        tasks.push(if use_release { "bundleRelease" } else { "bundleDebug" });
    }
    tasks
}

/// Locates the built `.aab` inside a Gradle `build/outputs/bundle/<variant>` directory.
pub(crate) fn find_gradle_aab(bundle_dir: &Path) -> Result<PathBuf, String> {
    let mut aabs: Vec<PathBuf> = fs::read_dir(bundle_dir)
        .map_err(|e| format!("failed to read Gradle AAB output dir '{}': {e}", bundle_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("aab") && p.is_file())
        .collect();
    aabs.sort();
    if let Some(signed) = aabs.iter().find(|p| {
        !p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with("-unsigned.aab"))
    }) {
        return Ok(signed.clone());
    }
    aabs.into_iter().next().ok_or_else(|| {
        format!("Gradle bundle task succeeded but no .aab file was found in '{}'", bundle_dir.display())
    })
}

/// Returns `true` when `aab_path` already carries a JAR v1 signature block (`META-INF/*.RSA`,
/// `*.DSA`, or `*.EC`) by reading only the ZIP Central Directory (zero decompression).
pub(crate) fn aab_has_jar_signature(aab_path: &Path) -> bool {
    let Ok(names) = list_zip_entry_names(aab_path) else {
        return false;
    };
    names.iter().any(|name| {
        let b = name.as_bytes();
        if b.len() <= 9 || !b[..9].eq_ignore_ascii_case(b"META-INF/") {
            return false;
        }
        let rest = &name[9..];
        if rest.contains('/') {
            return false;
        }
        let rb = rest.as_bytes();
        (rb.len() > 4 && (rb[rb.len() - 4..].eq_ignore_ascii_case(b".RSA") || rb[rb.len() - 4..].eq_ignore_ascii_case(b".DSA")))
            || (rb.len() > 3 && rb[rb.len() - 3..].eq_ignore_ascii_case(b".EC"))
    })
}

/// Ensures a release `.aab` is signed and cryptographically verified via `jarsigner -verify -strict`.
pub(crate) fn sign_android_aab_if_needed(
    signing: &ResolvedAndroidSigning,
    jdk: &SelectedJdk,
    aab_path: &Path,
) -> Result<bool, String> {
    let ResolvedAndroidSigning::Release(rel) = signing else {
        return Ok(false);
    };
    let jarsigner = jdk_tool(jdk, "jarsigner");
    let jdk_env = jdk_env_map(jdk);
    if aab_has_jar_signature(aab_path) {
        verify_android_aab_signature(&jarsigner, aab_path, &jdk_env)?;
    } else {
        execute_android_aab_signing(rel, &jarsigner, aab_path, &jdk_env)?;
    }
    Ok(true)
}

/// Executes Gradle tasks (`assembleRelease`/`assembleDebug` and/or `bundleRelease`/`bundleDebug`)
/// on a prepared Compose Gradle project, copies `.apk` / `.aab` deliverables into `out_dir`,
/// ensures release `.aab` bundles are signed, and emits [`PackageArtifact`] records.
#[allow(clippy::too_many_arguments)]
pub(crate) fn execute_compose_gradle_packaging(
    sdk_root: &NvSdkRoot,
    project_dir: &Path,
    toolchain: &AndroidToolchain,
    signing: &ResolvedAndroidSigning,
    formats: &[PackageFormat],
    release_profile: bool,
    out_dir: &Path,
    stem: &str,
    version: &str,
    abis: &[String],
) -> Result<Vec<PackageArtifact>, String> {
    let gradlew = sdk_root.path().join(if cfg!(windows) {
        "packages/backends/compose/gradlew.bat"
    } else {
        "packages/backends/compose/gradlew"
    });
    if !gradlew.is_file() {
        return Err(format!("missing Compose Gradle wrapper at '{}'", gradlew.display()));
    }

    let is_release_signed = matches!(signing, ResolvedAndroidSigning::Release(_));
    let use_release_variant = match signing {
        ResolvedAndroidSigning::Release(_) => true,
        ResolvedAndroidSigning::Disabled => release_profile,
        ResolvedAndroidSigning::Debug { .. } => false,
    };
    let tasks = resolve_gradle_package_tasks(formats, signing, release_profile);
    if tasks.is_empty() {
        return Err("no Android package formats requested".to_owned());
    }

    let mut cmd = Command::new(&gradlew);
    apply_jdk_env(&mut cmd, &toolchain.jdk);
    apply_gradle_signing_env(&mut cmd, signing);
    cmd.env("ANDROID_HOME", &toolchain.sdk_root)
        .env("ANDROID_SDK_ROOT", &toolchain.sdk_root)
        .arg("-p")
        .arg(project_dir)
        .args(&tasks)
        .arg("--no-daemon");
    run_checked(&mut cmd, &format!("gradlew {}", tasks.join(" ")))?;

    let variant = if use_release_variant { "release" } else { "debug" };
    let arch_label = abis.join("+");
    let mut artifacts = Vec::new();

    if formats.contains(&PackageFormat::Apk) {
        let built_apk = find_gradle_apk(&project_dir.join("build/outputs/apk").join(variant))?;
        let final_apk = android_package_apk_path_for(out_dir, stem, version, signing);
        copy_file_ensuring_parent(&built_apk, &final_apk)?;
        artifacts.push(PackageArtifact::from_file(
            PackageFormat::Apk,
            "android",
            &arch_label,
            &final_apk,
            is_release_signed,
            None,
            Some("application/vnd.android.package-archive"),
        )?);
    }

    if formats.contains(&PackageFormat::Aab) {
        let built_aab = find_gradle_aab(&project_dir.join("build/outputs/bundle").join(variant))?;
        let final_aab = android_package_aab_path_for(out_dir, stem, version, signing);
        copy_file_ensuring_parent(&built_aab, &final_aab)?;
        let aab_signed = sign_android_aab_if_needed(signing, &toolchain.jdk, &final_aab)?;
        artifacts.push(PackageArtifact::from_file(
            PackageFormat::Aab,
            "android",
            &arch_label,
            &final_aab,
            aab_signed,
            None,
            Some("application/octet-stream"),
        )?);
    }

    if use_release_variant {
        preserve_android_release_symbol_artifacts(project_dir, out_dir, stem, version)?;
    }

    Ok(artifacts)
}

/// Copies R8 ProGuard `mapping.txt` and Android native debug symbol archives into `out_dir` when
/// produced by a Gradle release build so crash symbolication uploads remain reproducible.
pub(crate) fn preserve_android_release_symbol_artifacts(
    project_dir: &Path,
    out_dir: &Path,
    stem: &str,
    version: &str,
) -> Result<(), String> {
    let mapping = project_dir.join("build/outputs/mapping/release/mapping.txt");
    if mapping.is_file() {
        copy_file_ensuring_parent(
            &mapping,
            &out_dir.join(format!("{stem}-v{version}-r8-mapping.txt")),
        )?;
    }
    let symbols = project_dir
        .join("build/outputs/native-debug-symbols/release/native-debug-symbols.zip");
    if symbols.is_file() {
        copy_file_ensuring_parent(
            &symbols,
            &out_dir.join(format!("{stem}-v{version}-native-debug-symbols.zip")),
        )?;
    }
    Ok(())
}

/// Universal multi-ABI Android packager supporting `.apk` and `.aab` (`bundleRelease`) for any
/// NativeView Android application.
pub(crate) fn package_android_app(
    spec: &AndroidPackageSpec<'_>,
) -> Result<AndroidPackageOutput, String> {
    validate_android_distribution_policy(spec.manifest)?;

    let is_release_signed = matches!(spec.signing, ResolvedAndroidSigning::Release(_));
    let formats = resolve_android_package_formats(spec.manifest, spec.formats, is_release_signed)?;
    let wants_aab = formats.contains(&PackageFormat::Aab);
    if wants_aab && spec.shell == AndroidShell::View {
        return Err(
            "Android App Bundle (.aab) packaging requires the Jetpack Compose shell (`--shell compose`); the zero-Gradle View shell only produces `.apk` files"
                .to_owned(),
        );
    }

    let abis = resolve_android_abis(spec.manifest, spec.cli_abis)?;
    if spec.shell == AndroidShell::View && abis.len() > 1 {
        return Err(format!(
            "Android View shell (`--shell view`) only packages a single ABI at a time (requested: {}); pass a single `--abis <abi>` or use `--shell compose` for multi-ABI packaging",
            abis.join(", ")
        ));
    }
    let info = spec.app.manifest_app_info();
    let app_id = spec.manifest.resolved_android_id(&info).map_err(|e| e.to_string())?;
    let stem = resolved_artifact_stem(spec.manifest, &info);

    let (mut effective_manifest, prune_report) =
        crate::build::hygiene::permissions::prune_unreachable_permissions(
            spec.manifest,
            &spec.app.host_modules,
            &spec.app.module_permissions,
            spec.wire_enabled,
        );
    if let Some(msg) = prune_report.summary_line() {
        println!("==> Android packaging hygiene: {msg}");
    }
    effective_manifest.android.abis = abis.clone();

    let toolchain = AndroidToolchain::discover(
        effective_manifest.android.min_sdk,
        spec.shell == AndroidShell::View,
        if spec.shell == AndroidShell::Compose {
            JdkRequirement::HotSpotGradle
        } else {
            JdkRequirement::HotSpotAny
        },
    )?;

    let jni_modules: &[String] = match spec.shell {
        AndroidShell::View => &spec.app.host_modules,
        AndroidShell::Compose => &[],
    };
    if !spec.sdk_root.is_packaged_sdk() {
        crate::build::hygiene::r8_rules::verify_sdk_android_r8_keep_rules(
            spec.sdk_root.path(),
            jni_modules,
        )?;
    }
    let built_abis = compile_multi_abi_android_app_libs(
        spec.app,
        spec.sdk_root,
        &abis,
        effective_manifest.android.min_sdk,
        spec.profile,
        spec.wire_enabled,
        spec.static_link,
        spec.features,
        spec.pair_only,
        &toolchain,
        jni_modules,
    )?;

    let artifacts = match spec.shell {
        AndroidShell::Compose => {
            let project_dir = compose_project_dir(&spec.app.target_directory, &spec.app.lib_name);
            let proj = synthesize_compose_project(
                &project_dir,
                &spec.app.manifest_dir,
                spec.sdk_root.path(),
                &toolchain.sdk_root,
                &effective_manifest,
                &info,
                &spec.app.host_modules,
            )?;
            let jni_root = proj.project_dir.join("src/main/jniLibs");
            stage_multi_abi_jnilibs(&jni_root, &built_abis)?;
            crate::build::hygiene::elf_align::verify_jnilibs_dir_16kb(&jni_root)?;
            stage_assets(&AssetStageSpec {
                manifest_dir: &spec.app.manifest_dir,
                bundle_root: &proj.project_dir.join("src/main/assets"),
                cdn_out_dir: spec.out_dir,
                assets: &effective_manifest.assets,
                bundle_is_assets_dir: true,
            })?;
            crate::build::package::updater_config::stage_updater_config_if_needed(
                &effective_manifest,
                &info,
                Some("android"),
                abis.first().map(String::as_str),
                &spec.app.host_modules,
                &proj.project_dir.join("src/main/assets"),
            )?;
            execute_compose_gradle_packaging(
                spec.sdk_root,
                &proj.project_dir,
                &toolchain,
                spec.signing,
                &formats,
                spec.profile.is_release(),
                spec.out_dir,
                &stem,
                &info.package_version,
                &abis,
            )?
        }
        AndroidShell::View => {
            // Zero-Gradle View shell builds the primary ABI APK via `build_android_view_apk`,
            // then copies into the canonical versioned package filename.
            let primary = built_abis
                .first()
                .ok_or_else(|| "no Android ABIs were compiled".to_owned())?;
            let libs = crate::build::android::bundle::AndroidNativeLibs {
                shell_so: primary.shell_so.clone(),
                image_so: primary.image_so.clone(),
                app_so: primary.payload_so.as_ref().map(|(_, p)| p.clone()),
                libcxx_shared: primary.libcxx_shared.clone(),
            };
            let built_apk = crate::build::android::view::build_android_view_apk(
                spec.app,
                spec.sdk_root,
                &effective_manifest,
                spec.out_dir,
                spec.profile.is_release(),
                &primary.abi,
                &toolchain,
                &libs,
                spec.signing,
            )?;
            let final_apk = android_package_apk_path_for(
                spec.out_dir,
                &stem,
                &info.package_version,
                spec.signing,
            );
            if built_apk != final_apk {
                copy_file_ensuring_parent(&built_apk, &final_apk)?;
            }
            vec![PackageArtifact::from_file(
                PackageFormat::Apk,
                "android",
                &primary.abi,
                &final_apk,
                is_release_signed,
                None,
                Some("application/vnd.android.package-archive"),
            )?]
        }
    };

    // Enforce 16 KB ELF PT_LOAD + APK ZIP page alignment across every final merged `.apk` / `.aab`.
    for art in &artifacts {
        if matches!(art.format, PackageFormat::Apk | PackageFormat::Aab) {
            crate::build::hygiene::elf_align::verify_android_archive_16kb(
                &art.path,
                art.format == PackageFormat::Aab,
            )?;
        }
    }

    // Enforce Google Play manifest compliance on every final packaged `.apk` and `.aab`
    // (catching transitive Gradle/library manifest merges BEFORE upload!).
    if spec.manifest.android.updater.distribution == AndroidUpdaterDistribution::Play {
        for art in &artifacts {
            let kind = match art.format {
                PackageFormat::Aab => PlayArtifactKind::Bundle,
                PackageFormat::Apk => PlayArtifactKind::Apk,
                _ => continue,
            };
            inspect_play_artifact_manifest(&art.path, kind)?;
        }
    }

    Ok(AndroidPackageOutput {
        app_id,
        abis,
        artifacts,
        signed: is_release_signed,
        signing_summary: spec.signing.mode_summary(),
    })
}

/// Deterministic `--dry-run` plan formatter for universal Android `.apk` / `.aab` packaging.
#[allow(clippy::too_many_arguments)]
pub(crate) fn format_android_package_plan(
    out_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    shell: AndroidShell,
    formats: &[PackageFormat],
    cli_abis: Option<&[String]>,
    release_profile: bool,
    signing: &ResolvedAndroidSigning,
) -> Result<String, String> {
    validate_android_distribution_policy(manifest)?;
    let is_release_signed = matches!(signing, ResolvedAndroidSigning::Release(_));
    let resolved_formats = resolve_android_package_formats(manifest, formats, is_release_signed)?;
    if resolved_formats.contains(&PackageFormat::Aab) && shell == AndroidShell::View {
        return Err(
            "Android App Bundle (.aab) packaging requires the Jetpack Compose shell (`--shell compose`)"
                .to_owned(),
        );
    }
    let abis = resolve_android_abis(manifest, cli_abis)?;
    if shell == AndroidShell::View && abis.len() > 1 {
        return Err(format!(
            "Android View shell (`--shell view`) only packages a single ABI at a time (requested: {}); pass a single `--abis <abi>` or use `--shell compose` for multi-ABI packaging",
            abis.join(", ")
        ));
    }
    let stem = resolved_artifact_stem(manifest, info);
    let app_id = manifest.resolved_android_id(info).map_err(|e| e.to_string())?;
    let triples: Vec<&str> = abis
        .iter()
        .filter_map(|abi| android_abi_rust_triple(abi))
        .collect();

    let mut out = format!(
        "Android Packaging Plan ({}, id={app_id})\n\
         \x20 shell         {}\n\
         \x20 abis          {} (targets: {})\n\
         \x20 distribution  {}\n\
         \x20 signing       {}\n",
        manifest.resolved_name(info),
        shell.as_str(),
        abis.join(", "),
        triples.join(", "),
        manifest.android.updater.distribution.as_str(),
        signing.mode_summary(),
    );
    if shell == AndroidShell::Compose {
        let tasks = resolve_gradle_package_tasks(&resolved_formats, signing, release_profile);
        out.push_str(&format!("  gradle_tasks  {}\n", tasks.join(" ")));
    }
    if resolved_formats.contains(&PackageFormat::Apk) {
        let apk = android_package_apk_path_for(out_dir, &stem, &info.package_version, signing);
        out.push_str(&format!("  apk           {}\n", apk.display()));
    }
    if resolved_formats.contains(&PackageFormat::Aab) {
        let aab = android_package_aab_path_for(out_dir, &stem, &info.package_version, signing);
        out.push_str(&format!("  aab           {}\n", aab.display()));
        if let ResolvedAndroidSigning::Release(rel) = signing {
            for cmd in build_android_aab_sign_commands(rel, Path::new("jarsigner"), &aab) {
                out.push_str(&format!("  aab_sign      {}\n", cmd.format_redacted()));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "android_tests.rs"]
mod tests;
