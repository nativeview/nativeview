//! Zero-Gradle Android View APK packager (`--shell view`) with a cross-platform in-process ZIP
//! appender and Drop-guarded temporary work directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_abi::codec::{ByteReader, CodecError};
use nativeview_cli::manifest::{AndroidShell, NvManifest};

use super::bundle::{android_apk_output_path_for_signing, run_checked, AndroidNativeLibs};
use super::tools::{apply_jdk_env, jdk_env_map, jdk_tool, AndroidToolchain};
use crate::build::signing::android::{execute_android_apk_signing, ResolvedAndroidSigning};
use crate::cargo_env::{AppContext, NvSdkRoot};

const ZIP_LOCAL_SIG: u32 = 0x0403_4B50;
const ZIP_CD_SIG: u32 = 0x0201_4B50;
const ZIP_EOCD_SIG: u32 = 0x0605_4B50;

struct TempDirGuard(Option<PathBuf>);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

use nativeview_codec::crc32_ieee;

/// Appends uncompressed (`STORE`, method 0) entries to an existing standard ZIP/APK archive in place
/// without invoking external Unix `zip` (preserves existing `aapt2` entries byte-for-byte).
pub(crate) fn append_stored_entries_to_zip(
    zip_path: &Path,
    entries: &[(&str, &[u8])],
) -> Result<(), String> {
    let mut buf = fs::read(zip_path)
        .map_err(|e| format!("failed to read APK archive '{}': {e}", zip_path.display()))?;
    if buf.len() < 22 {
        return Err(format!("invalid ZIP archive '{}' (too small)", zip_path.display()));
    }
    let min_eocd = buf.len().saturating_sub(22 + 65_535);
    let eocd_pos = (min_eocd..=buf.len() - 22)
        .rev()
        .find(|&pos| ByteReader::new(&buf[pos..]).read_u32() == Ok(ZIP_EOCD_SIG))
        .ok_or_else(|| format!("ZIP EOCD record not found in '{}'", zip_path.display()))?;

    // EOCD: `sig, disk, cd_disk, disk_entries: u16, total_entries: u16, cd_size: u32, cd_offset: u32`.
    let corrupt = || format!("corrupt ZIP central directory in '{}'", zip_path.display());
    let mut eocd = ByteReader::new(&buf[eocd_pos..]);
    let (mut total_entries, cd_size, cd_offset) = (|| {
        eocd.skip(10)?;
        Ok::<_, CodecError>((u32::from(eocd.read_u16()?), eocd.read_u32()? as usize, eocd.read_u32()? as usize))
    })()
    .map_err(|_| corrupt())?;
    if cd_offset.checked_add(cd_size).is_none_or(|end| end > eocd_pos) {
        return Err(corrupt());
    }

    let mut cd_bytes = buf[cd_offset..cd_offset + cd_size].to_vec();
    buf.truncate(cd_offset);

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| format!("ZIP entry name too long: '{name}'"))?;
        let data_len = u32::try_from(data.len())
            .map_err(|_| format!("ZIP entry '{name}' exceeds 4 GiB limit"))?;
        let local_offset = u32::try_from(buf.len())
            .map_err(|_| format!("APK '{}' exceeds 4 GiB ZIP32 limit", zip_path.display()))?;
        let crc = crc32_ieee(data);

        // Local file header (30 bytes + name + stored payload).
        buf.extend_from_slice(&ZIP_LOCAL_SIG.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
        buf.extend_from_slice(&0u16.to_le_bytes()); // flags
        buf.extend_from_slice(&0u16.to_le_bytes()); // compression method = STORE (0)
        buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        buf.extend_from_slice(&0u16.to_le_bytes()); // mod date
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&data_len.to_le_bytes());
        buf.extend_from_slice(&data_len.to_le_bytes());
        buf.extend_from_slice(&name_len.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
        buf.extend_from_slice(name_bytes);
        buf.extend_from_slice(data);

        // Central directory header (46 bytes + name).
        cd_bytes.extend_from_slice(&ZIP_CD_SIG.to_le_bytes());
        cd_bytes.extend_from_slice(&20u16.to_le_bytes()); // version made by
        cd_bytes.extend_from_slice(&20u16.to_le_bytes()); // version needed
        cd_bytes.extend_from_slice(&0u16.to_le_bytes()); // flags
        cd_bytes.extend_from_slice(&0u16.to_le_bytes()); // compression method = STORE (0)
        cd_bytes.extend_from_slice(&0u16.to_le_bytes()); // mod time
        cd_bytes.extend_from_slice(&0u16.to_le_bytes()); // mod date
        cd_bytes.extend_from_slice(&crc.to_le_bytes());
        cd_bytes.extend_from_slice(&data_len.to_le_bytes());
        cd_bytes.extend_from_slice(&data_len.to_le_bytes());
        cd_bytes.extend_from_slice(&name_len.to_le_bytes());
        cd_bytes.extend_from_slice(&0u16.to_le_bytes()); // extra len
        cd_bytes.extend_from_slice(&0u16.to_le_bytes()); // comment len
        cd_bytes.extend_from_slice(&0u16.to_le_bytes()); // disk number start
        cd_bytes.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        cd_bytes.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        cd_bytes.extend_from_slice(&local_offset.to_le_bytes());
        cd_bytes.extend_from_slice(name_bytes);

        total_entries += 1;
    }

    let entries_u16 = u16::try_from(total_entries)
        .map_err(|_| format!("APK '{}' exceeds 65535 ZIP entries", zip_path.display()))?;
    let new_cd_offset = u32::try_from(buf.len())
        .map_err(|_| format!("APK '{}' exceeds 4 GiB ZIP32 limit", zip_path.display()))?;
    let new_cd_size = u32::try_from(cd_bytes.len())
        .map_err(|_| format!("APK '{}' central directory exceeds 4 GiB", zip_path.display()))?;

    buf.extend_from_slice(&cd_bytes);
    buf.extend_from_slice(&ZIP_EOCD_SIG.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes()); // disk number
    buf.extend_from_slice(&0u16.to_le_bytes()); // start disk
    buf.extend_from_slice(&entries_u16.to_le_bytes());
    buf.extend_from_slice(&entries_u16.to_le_bytes());
    buf.extend_from_slice(&new_cd_size.to_le_bytes());
    buf.extend_from_slice(&new_cd_offset.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes()); // comment len

    fs::write(zip_path, &buf)
        .map_err(|e| format!("failed to write updated APK '{}': {e}", zip_path.display()))
}

fn collect_files_with_ext(roots: &[PathBuf], ext: &str) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for root in roots {
        if !root.is_dir() {
            return Err(format!("expected source directory missing: '{}'", root.display()));
        }
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            let entries = fs::read_dir(&dir)
                .map_err(|e| format!("failed to read '{}': {e}", dir.display()))?;
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().and_then(|s| s.to_str()) == Some(ext) {
                    out.push(p);
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

fn ensure_debug_keystore(keystore: &Path, toolchain: &AndroidToolchain) -> Result<(), String> {
    if keystore.is_file() {
        return Ok(());
    }
    if let Some(parent) = keystore.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    println!("==> Generating cached debug keystore at {}...", keystore.display());
    let keytool_bin = jdk_tool(&toolchain.jdk, "keytool");
    let mut cmd = Command::new(&keytool_bin);
    apply_jdk_env(&mut cmd, &toolchain.jdk);
    cmd.args(["-genkeypair", "-noprompt", "-keystore"])
        .arg(keystore)
        .args([
            "-storepass", "android", "-alias", "androiddebugkey", "-keypass", "android",
            "-keyalg", "RSA", "-keysize", "2048", "-validity", "10000",
            "-dname", "CN=Android Debug,O=Android,C=US",
        ]);
    run_checked(&mut cmd, "keytool -genkeypair")
}

/// Compiles Android View Java sources, dexes via `d8`, links via `aapt2`, packs uncompressed
/// `classes.dex` + `lib/arm64-v8a/*.so`, aligns via `zipalign`, and signs + verifies via `apksigner`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_android_view_apk(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    out_dir: &Path,
    release: bool,
    abi: &str,
    toolchain: &AndroidToolchain,
    libs: &AndroidNativeLibs,
    signing: &ResolvedAndroidSigning,
) -> Result<PathBuf, String> {
    let bt = toolchain
        .build_tools
        .as_ref()
        .ok_or_else(|| "Android build-tools missing".to_owned())?;
    let android_jar = toolchain
        .android_jar
        .as_ref()
        .ok_or_else(|| "Android android.jar missing".to_owned())?;

    // Stage transient work under `<target_dir>/nv-apps/<lib>/.view-work-<pid>/` and clean on drop
    // so custom `--out` directories stay free of temporary artifacts.
    let work_dir = app
        .target_directory
        .join("nv-apps")
        .join(&app.lib_name)
        .join(format!(".view-work-{}", std::process::id()));
    if work_dir.exists() {
        let _ = fs::remove_dir_all(&work_dir);
    }
    let classes_dir = work_dir.join("classes");
    let dex_dir = work_dir.join("dex");
    for d in [&classes_dir, &dex_dir] {
        fs::create_dir_all(d).map_err(|e| format!("failed to create '{}': {e}", d.display()))?;
    }
    let _guard = TempDirGuard(Some(work_dir.clone()));

    let info = app.manifest_app_info();
    let manifest_xml = manifest
        .emit_android_manifest_xml_for(&info, AndroidShell::View)
        .map_err(|e| e.to_string())?;
    let manifest_path = work_dir.join("AndroidManifest.xml");
    fs::write(&manifest_path, manifest_xml)
        .map_err(|e| format!("failed to write '{}': {e}", manifest_path.display()))?;

    let sdk = sdk_root.path();
    let java_roots = [
        sdk.join("packages/core/host-java/src/main/java"),
        sdk.join("packages/backends/android/src/main/java"),
        sdk.join("packages/modules/button/android/src/main/java"),
        sdk.join("packages/modules/canvas/android/src/main/java"),
        sdk.join("packages/modules/checkbox/android/src/main/java"),
        sdk.join("packages/modules/color-picker/android/src/main/java"),
        sdk.join("packages/modules/context-menu/android/src/main/java"),
        sdk.join("packages/modules/date-picker/android/src/main/java"),
        sdk.join("packages/modules/glass/android/src/main/java"),
        sdk.join("packages/modules/image/android/src/main/java"),
        sdk.join("packages/modules/linking/android/src/main/java"),
        sdk.join("packages/modules/lottie/android/src/main/java"),
        sdk.join("packages/modules/media-fit/android/src/main/java"),
        sdk.join("packages/modules/particles/android/src/main/java"),
        sdk.join("packages/modules/progress/android/src/main/java"),
        sdk.join("packages/modules/segmented-control/android/src/main/java"),
        sdk.join("packages/modules/select/android/src/main/java"),
        sdk.join("packages/modules/shader/android/src/main/java"),
        sdk.join("packages/modules/share/android/src/main/java"),
        sdk.join("packages/modules/slider/android/src/main/java"),
        sdk.join("packages/modules/splash/android/src/main/java"),
        sdk.join("packages/modules/stepper/android/src/main/java"),
        sdk.join("packages/modules/svg/android/src/main/java"),
        sdk.join("packages/modules/text-input/android/src/main/java"),
        sdk.join("packages/modules/time-picker/android/src/main/java"),
        sdk.join("packages/modules/toggle/android/src/main/java"),
        sdk.join("packages/modules/web-auth/android/src/main/java"),
        sdk.join("hosts/android-shell/android-app/src"),
    ];
    let mut java_sources = collect_files_with_ext(&java_roots, "java")?;
    // `*RemoteViews.java` builders are AppWidget-only and reference AGP-generated `R.layout`/`R.id`.
    java_sources.retain(|p| {
        !p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with("RemoteViews.java"))
    });
    if java_sources.is_empty() {
        return Err("no Java sources found for Android view host".to_owned());
    }

    println!("==> Compiling Android View host Java sources (javac --release 11)...");
    let javac_bin = jdk_tool(&toolchain.jdk, "javac");
    let mut javac = Command::new(&javac_bin);
    apply_jdk_env(&mut javac, &toolchain.jdk);
    javac
        .args(["--release", "11", "-Xlint:all", "-Werror", "-cp"])
        .arg(android_jar)
        .arg("-d")
        .arg(&classes_dir)
        .args(&java_sources);
    run_checked(&mut javac, "javac --release 11")?;

    let class_files = collect_files_with_ext(std::slice::from_ref(&classes_dir), "class")?;
    println!("==> Dexing Android View host classes (d8)...");
    let mut d8 = Command::new(&bt.d8);
    apply_jdk_env(&mut d8, &toolchain.jdk);
    d8.args(["--min-api", &manifest.android.min_sdk.to_string(), "--lib"])
        .arg(android_jar)
        .arg("--output")
        .arg(&dex_dir)
        .args(&class_files);
    run_checked(&mut d8, "d8")?;

    let unsigned_apk = work_dir.join("unsigned-unaligned.apk");
    let aligned_apk = work_dir.join("unsigned-aligned.apk");
    let compiled_res_zip = if manifest.app.has_package_artwork() {
        let res_dir = work_dir.join("res");
        let zip_path = work_dir.join("compiled_res.zip");
        println!("==> Generating Android resources and compiling with aapt2...");
        super::resources::sync_android_resources(&app.manifest_dir, &manifest.app, &res_dir)?;
        run_checked(
            Command::new(&bt.aapt2)
                .arg("compile")
                .arg("--dir")
                .arg(&res_dir)
                .arg("-o")
                .arg(&zip_path),
            "aapt2 compile",
        )?;
        Some(zip_path)
    } else {
        None
    };

    println!("==> Linking AndroidManifest.xml and packing APK (aapt2 + zipalign)...");
    let mut link_cmd = Command::new(&bt.aapt2);
    link_cmd
        .arg("link")
        .arg("-I")
        .arg(android_jar)
        .arg("--manifest")
        .arg(&manifest_path)
        .args([
            "--min-sdk-version",
            &manifest.android.min_sdk.to_string(),
            "--target-sdk-version",
            &manifest.android.target_sdk.to_string(),
            "-o",
        ])
        .arg(&unsigned_apk);
    if let Some(res_zip) = &compiled_res_zip {
        link_cmd.arg(res_zip);
    }
    run_checked(&mut link_cmd, "aapt2 link")?;

    let mut so_check: Vec<(&str, &Path)> = vec![
        (abi, libs.shell_so.as_path()),
        (abi, libs.image_so.as_path()),
        (abi, libs.libcxx_shared.as_path()),
    ];
    if let Some(ref app_so) = libs.app_so {
        so_check.push((abi, app_so.as_path()));
    }
    crate::build::hygiene::elf_align::verify_android_so_list_16kb(so_check)?;

    let dex_bytes = fs::read(dex_dir.join("classes.dex"))
        .map_err(|e| format!("failed to read classes.dex: {e}"))?;
    let shell_bytes = fs::read(&libs.shell_so)
        .map_err(|e| format!("failed to read '{}': {e}", libs.shell_so.display()))?;
    let image_bytes = fs::read(&libs.image_so)
        .map_err(|e| format!("failed to read '{}': {e}", libs.image_so.display()))?;
    let app_bytes = match &libs.app_so {
        Some(path) => Some(
            fs::read(path)
                .map_err(|e| format!("failed to read '{}': {e}", path.display()))?,
        ),
        None => None,
    };
    let cxx_bytes = fs::read(&libs.libcxx_shared)
        .map_err(|e| format!("failed to read '{}': {e}", libs.libcxx_shared.display()))?;
    let apk_assets_dir = work_dir.join("apk_assets");
    if apk_assets_dir.exists() {
        let _ = fs::remove_dir_all(&apk_assets_dir);
    }
    crate::build::assets_stage::stage_assets(&crate::build::assets_stage::AssetStageSpec {
        manifest_dir: &app.manifest_dir,
        bundle_root: &apk_assets_dir,
        cdn_out_dir: out_dir,
        assets: &manifest.assets,
        bundle_is_assets_dir: true,
    })?;
    crate::build::package::updater_config::stage_updater_config_if_needed(
        manifest,
        &info,
        Some("android"),
        Some(abi),
        &app.host_modules,
        &apk_assets_dir,
    )?;
    let staged_asset_entries =
        crate::build::assets_stage::collect_apk_asset_zip_entries(&apk_assets_dir)?;

    let shell_entry = format!("lib/{abi}/libnv_android_shell.so");
    let image_entry = format!("lib/{abi}/libnativeview_image.so");
    let cxx_entry = format!("lib/{abi}/libc++_shared.so");
    let app_entry = format!("lib/{abi}/libnv_app.so");
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("classes.dex", &dex_bytes),
        (&shell_entry, &shell_bytes),
        (&image_entry, &image_bytes),
        (&cxx_entry, &cxx_bytes),
    ];
    if let Some(ref bytes) = app_bytes {
        entries.push((&app_entry, bytes.as_slice()));
    }
    for (zip_name, bytes) in &staged_asset_entries {
        entries.push((zip_name.as_str(), bytes.as_slice()));
    }
    append_stored_entries_to_zip(&unsigned_apk, &entries)?;

    if let ResolvedAndroidSigning::Debug { keystore } = signing {
        ensure_debug_keystore(keystore, toolchain)?;
    }
    let final_apk = android_apk_output_path_for_signing(out_dir, &app.lib_name, release, signing);
    if let Some(parent) = final_apk.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }

    println!("==> Aligning, signing, and verifying APK ({})...", signing.mode_summary());
    let jdk_env = jdk_env_map(&toolchain.jdk);
    execute_android_apk_signing(
        signing,
        &bt.zipalign,
        &bt.apksigner,
        &unsigned_apk,
        &aligned_apk,
        &final_apk,
        &jdk_env,
    )?;
    crate::build::hygiene::elf_align::verify_android_archive_16kb(&final_apk, false)?;

    Ok(final_apk)
}
