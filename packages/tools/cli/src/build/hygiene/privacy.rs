//! Apple `PrivacyInfo.xcprivacy` generation, exported `.ipa` verification, and release
//! `.xcarchive` dSYM `LC_UUID` coverage checks for `nv build` / `nv package`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::build::apple::ios_device::validate::{
    resolve_contained_bundle_executable, validate_bundle_executable_name,
};
use crate::build::apple::ios_device::{
    extract_plist_cf_bundle_executable_from_bytes, inspect_macho_slices,
    inspect_macho_slices_from_bytes, is_disallowed_ios_dylib_load_for_distribution,
};
use crate::build::package::zip::{list_zip_entry_names, read_zip_entry_bytes};
use crate::deploy::ends_with_ignore_ascii_case;

/// Renders a target-specific Apple `PrivacyInfo.xcprivacy` XML plist declaring every required-reason
/// API category accessed by the linked Apple host shell (`SystemBootTime` `35F9.1` and
/// `UserDefaults` `CA92.1` via `ios-shell`/`PairUrl.mm`) plus conditionally reached module APIs.
pub(crate) fn render_apple_privacy_manifest_xml(linked_modules: &[String]) -> String {
    let mods: BTreeSet<String> = linked_modules
        .iter()
        .map(|m| {
            m.trim()
                .chars()
                .map(|c| if c == '_' { '-' } else { c.to_ascii_lowercase() })
                .collect()
        })
        .collect();
    let mut api_types: Vec<(&'static str, &'static [&'static str])> = vec![
        // Runtime monotonic clock / animation timestamps use system boot time (`35F9.1`).
        ("NSPrivacyAccessedAPICategorySystemBootTime", &["35F9.1"]),
        // Linked Apple host shell reads `NSUserDefaults` (e.g. `PairUrl.mm` / host settings).
        ("NSPrivacyAccessedAPICategoryUserDefaults", &["CA92.1"]),
    ];
    if mods.iter().any(|m| {
        matches!(
            m.as_str(),
            "filesystem" | "storage" | "updater" | "media-picker" | "document-extract" | "share"
        )
    }) {
        api_types.push(("NSPrivacyAccessedAPICategoryFileTimestamp", &["C617.1"]));
    }
    if mods.iter().any(|m| matches!(m.as_str(), "storage" | "filesystem" | "updater")) {
        api_types.push(("NSPrivacyAccessedAPICategoryDiskSpace", &["E174.1"]));
    }

    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \x20 <key>NSPrivacyTracking</key>\n\
         \x20 <false/>\n\
         \x20 <key>NSPrivacyTrackingDomains</key>\n\
         \x20 <array/>\n\
         \x20 <key>NSPrivacyCollectedDataTypes</key>\n\
         \x20 <array/>\n\
         \x20 <key>NSPrivacyAccessedAPITypes</key>\n\
         \x20 <array>\n",
    );
    for (category, reasons) in api_types {
        out.push_str(&format!(
            "    <dict>\n\
             \x20     <key>NSPrivacyAccessedAPIType</key>\n\
             \x20     <string>{category}</string>\n\
             \x20     <key>NSPrivacyAccessedAPITypeReasons</key>\n\
             \x20     <array>\n"
        ));
        for reason in reasons {
            out.push_str(&format!("        <string>{reason}</string>\n"));
        }
        out.push_str("      </array>\n    </dict>\n");
    }
    out.push_str("  </array>\n</dict>\n</plist>\n");
    out
}

/// Validates an exported `.ipa` archive's `Payload/<App>.app/` contents for App Store distribution.
pub(crate) fn validate_exported_ipa(ipa_path: &Path) -> Result<(), String> {
    if !ipa_path.is_file() {
        return Err(format!("exported IPA does not exist: '{}'", ipa_path.display()));
    }
    let names = list_zip_entry_names(ipa_path)?;
    let mut app_prefixes: BTreeSet<String> = BTreeSet::new();
    for name in &names {
        if let Some(rest) = name.strip_prefix("Payload/")
            && let Some((app_dir, _)) = rest.split_once('/')
            && ends_with_ignore_ascii_case(app_dir, ".app")
        {
            app_prefixes.insert(format!("Payload/{app_dir}/"));
        }
    }
    if app_prefixes.is_empty() {
        return Err(format!(
            "exported IPA '{}' contains no Payload/<App>.app bundle",
            ipa_path.display()
        ));
    }
    for prefix in app_prefixes {
        validate_ipa_app_bundle_prefix(ipa_path, &names, &prefix)?;
        let clips_root = format!("{prefix}AppClips/");
        let mut clip_prefixes = BTreeSet::new();
        for name in &names {
            if let Some(rest) = name.strip_prefix(&clips_root)
                && let Some((clip_dir, _)) = rest.split_once('/')
                && ends_with_ignore_ascii_case(clip_dir, ".app")
            {
                clip_prefixes.insert(format!("{clips_root}{clip_dir}/"));
            }
        }
        for clip_prefix in clip_prefixes {
            validate_ipa_app_bundle_prefix(ipa_path, &names, &clip_prefix)?;
        }
    }
    Ok(())
}

fn validate_ipa_app_bundle_prefix(
    ipa_path: &Path,
    names: &[String],
    prefix: &str,
) -> Result<(), String> {
    let plist_entry = format!("{prefix}Info.plist");
    let plist_bytes = read_zip_entry_bytes(ipa_path, &plist_entry, 4 * 1024 * 1024)?
        .ok_or_else(|| format!("exported IPA '{}' missing '{plist_entry}'", ipa_path.display()))?;
    let exe_name = extract_plist_cf_bundle_executable_from_bytes(&plist_bytes).ok_or_else(|| {
        format!(
            "exported IPA '{}' entry '{plist_entry}' missing valid CFBundleExecutable",
            ipa_path.display()
        )
    })?;
    validate_bundle_executable_name(&ipa_path.display().to_string(), &exe_name)?;
    let privacy_entry = format!("{prefix}PrivacyInfo.xcprivacy");
    if !names.iter().any(|n| n.eq_ignore_ascii_case(&privacy_entry)) {
        return Err(format!(
            "Apple App Store hygiene check failed: exported IPA '{}' is missing '{privacy_entry}'",
            ipa_path.display()
        ));
    }
    let fw_prefix = format!("{prefix}Frameworks/");
    let mut fw_bundles = BTreeSet::new();
    for name in names {
        let Some(rel) = name.strip_prefix(&fw_prefix) else {
            continue;
        };
        if rel.is_empty() {
            continue;
        }
        if let Some((top, rest)) = rel.split_once('/') {
            if !ends_with_ignore_ascii_case(top, ".framework") {
                return Err(format!(
                    "Apple TN2435 violation: exported IPA '{}' contains non-framework directory entry '{name}' under Frameworks/",
                    ipa_path.display()
                ));
            }
            if !rest.is_empty() && ends_with_ignore_ascii_case(rest, ".dylib") {
                return Err(format!(
                    "Apple TN2435 violation: exported IPA '{}' embeds nested standalone dylib '{name}'",
                    ipa_path.display()
                ));
            }
            fw_bundles.insert(top.to_owned());
        } else {
            let is_swift_runtime = ends_with_ignore_ascii_case(rel, ".dylib")
                && rel.len() >= 8
                && rel.is_char_boundary(8)
                && rel[..8].eq_ignore_ascii_case("libswift");
            if !is_swift_runtime {
                return Err(format!(
                    "Apple TN2435 violation: exported IPA '{}' embeds unsupported top-level Frameworks/ entry '{name}'",
                    ipa_path.display()
                ));
            }
        }
    }
    for fw_dir in fw_bundles {
        let fw_name = &fw_dir[..fw_dir.len() - ".framework".len()];
        if fw_name.is_empty() {
            return Err(format!(
                "Apple TN2435 violation: exported IPA '{}' contains invalid bare '{fw_dir}' entry under Frameworks/",
                ipa_path.display()
            ));
        }
        let fw_plist = format!("{fw_prefix}{fw_dir}/Info.plist");
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&fw_plist)) {
            return Err(format!(
                "Apple TN2435 violation: exported IPA '{}' framework '{fw_dir}' is missing '{fw_plist}'",
                ipa_path.display()
            ));
        }
        let fw_bin_entry = format!("{fw_prefix}{fw_dir}/{fw_name}");
        let fw_bytes = read_zip_entry_bytes(ipa_path, &fw_bin_entry, 256 * 1024 * 1024)?
            .ok_or_else(|| {
                format!(
                    "Apple TN2435 violation: exported IPA '{}' framework '{fw_dir}' is missing binary '{fw_bin_entry}'",
                    ipa_path.display()
                )
            })?;
        let expected_id = format!("@rpath/{fw_dir}/{fw_name}");
        for (idx, slice) in inspect_macho_slices_from_bytes(&fw_bytes, &fw_bin_entry)?.iter().enumerate() {
            match slice.id_dylib.as_deref() {
                Some(actual) if actual == expected_id => {}
                Some(actual) => {
                    return Err(format!(
                        "Apple TN2435 violation: exported IPA framework '{fw_bin_entry}' slice #{idx} has LC_ID_DYLIB '{actual}' (expected '{expected_id}')"
                    ));
                }
                None => {
                    return Err(format!(
                        "Apple TN2435 violation: exported IPA framework '{fw_bin_entry}' slice #{idx} is missing LC_ID_DYLIB (expected '{expected_id}')"
                    ));
                }
            }
            for dep in &slice.load_dylibs {
                if is_disallowed_ios_dylib_load_for_distribution(dep) {
                    return Err(format!(
                        "Apple TN2435 violation: exported IPA framework '{fw_bin_entry}' slice #{idx} links standalone dylib '{dep}'"
                    ));
                }
            }
        }
    }
    let exe_entry = format!("{prefix}{exe_name}");
    let exe_bytes = read_zip_entry_bytes(ipa_path, &exe_entry, 256 * 1024 * 1024)?
        .ok_or_else(|| format!("exported IPA '{}' missing executable '{exe_entry}'", ipa_path.display()))?;
    for (idx, slice) in inspect_macho_slices_from_bytes(&exe_bytes, &exe_entry)?.iter().enumerate() {
        for dep in &slice.load_dylibs {
            if is_disallowed_ios_dylib_load_for_distribution(dep) {
                return Err(format!(
                    "Apple TN2435 violation: exported IPA executable '{exe_entry}' slice #{idx} links standalone dylib '{dep}'"
                ));
            }
        }
    }
    Ok(())
}

fn format_uuid(u: &[u8; 16]) -> String {
    format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        u[0], u[1], u[2], u[3], u[4], u[5], u[6], u[7], u[8], u[9], u[10], u[11], u[12], u[13], u[14], u[15]
    )
}

fn collect_app_macho_binaries(app_bundle: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let plist_path = app_bundle.join("Info.plist");
    if plist_path.is_file() {
        let bytes = fs::read(&plist_path)
            .map_err(|e| format!("failed to read '{}': {e}", plist_path.display()))?;
        if let Some(exe) = extract_plist_cf_bundle_executable_from_bytes(&bytes) {
            let canon_exe = resolve_contained_bundle_executable(app_bundle, &exe)?;
            out.push(canon_exe);
        }
    }
    let fw_dir = app_bundle.join("Frameworks");
    if fw_dir.is_dir() {
        for entry in fs::read_dir(&fw_dir)
            .map_err(|e| format!("failed to read '{}': {e}", fw_dir.display()))?
            .flatten()
        {
            let p = entry.path();
            if p.is_dir()
                && let Some(name) = p.file_name().and_then(|n| n.to_str())
                && let Some(stem) = name.strip_suffix(".framework")
            {
                let bin = p.join(stem);
                if bin.is_file() {
                    out.push(bin);
                }
            }
        }
    }
    let clips_dir = app_bundle.join("AppClips");
    if clips_dir.is_dir() {
        for entry in fs::read_dir(&clips_dir)
            .map_err(|e| format!("failed to read '{}': {e}", clips_dir.display()))?
            .flatten()
        {
            let p = entry.path();
            if p.is_dir() {
                collect_app_macho_binaries(&p, out)?;
            }
        }
    }
    Ok(())
}

/// Verifies every architecture slice of every Mach-O executable and embedded dynamic framework
/// inside a Release `.xcarchive` (including embedded App Clips) has matching dSYM `LC_UUID`
/// coverage under `<xcarchive>/dSYMs/`.
pub(crate) fn verify_archive_dsym_uuids(xcarchive_path: &Path) -> Result<(), String> {
    let apps_dir = xcarchive_path.join("Products/Applications");
    if !apps_dir.is_dir() {
        return Err(format!(
            "xcarchive '{}' missing Products/Applications directory",
            xcarchive_path.display()
        ));
    }
    let dsyms_dir = xcarchive_path.join("dSYMs");
    let mut dsym_uuids = BTreeSet::new();
    if dsyms_dir.is_dir() {
        for entry in fs::read_dir(&dsyms_dir)
            .map_err(|e| format!("failed to read '{}': {e}", dsyms_dir.display()))?
            .flatten()
        {
            let dwarf_dir = entry.path().join("Contents/Resources/DWARF");
            if !dwarf_dir.is_dir() {
                continue;
            }
            for dwarf_entry in fs::read_dir(&dwarf_dir)
                .map_err(|e| format!("failed to read '{}': {e}", dwarf_dir.display()))?
                .flatten()
            {
                let p = dwarf_entry.path();
                if p.is_file()
                    && let Ok(slices) = inspect_macho_slices(&p)
                {
                    for s in slices {
                        if let Some(u) = s.uuid {
                            dsym_uuids.insert(u);
                        }
                    }
                }
            }
        }
    }

    let mut binaries = Vec::new();
    for entry in fs::read_dir(&apps_dir)
        .map_err(|e| format!("failed to read '{}': {e}", apps_dir.display()))?
        .flatten()
    {
        let p = entry.path();
        if p.is_dir() {
            collect_app_macho_binaries(&p, &mut binaries)?;
        }
    }
    binaries.sort();
    if binaries.is_empty() {
        return Err(format!(
            "xcarchive '{}' contains no app binaries under Products/Applications",
            xcarchive_path.display()
        ));
    }

    let mut missing = Vec::new();
    for bin in binaries {
        let slices = inspect_macho_slices(&bin)?;
        for (idx, slice) in slices.iter().enumerate() {
            let Some(uuid) = slice.uuid else {
                missing.push(format!("{} slice #{idx} (binary slice has no LC_UUID)", bin.display()));
                continue;
            };
            if !dsym_uuids.contains(&uuid) {
                missing.push(format!(
                    "{} slice #{idx} (UUID {} missing from dSYMs/)",
                    bin.display(),
                    format_uuid(&uuid)
                ));
            }
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Release xcarchive dSYM UUID coverage check failed for '{}':\n  - {}\nFix: ensure DEBUG_INFORMATION_FORMAT=dwarf-with-dsym and generate dSYMs for every embedded framework and App Clip.",
        xcarchive_path.display(),
        missing.join("\n  - ")
    ))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("failed to create '{}': {e}", dst.display()))?;
    for entry in fs::read_dir(src)
        .map_err(|e| format!("failed to read '{}': {e}", src.display()))?
        .flatten()
    {
        let s = entry.path();
        let d = dst.join(entry.file_name());
        if s.is_dir() {
            copy_dir_recursive(&s, &d)?;
        } else {
            fs::copy(&s, &d)
                .map_err(|e| format!("failed to copy '{}' -> '{}': {e}", s.display(), d.display()))?;
        }
    }
    Ok(())
}

/// Removes stale pre-generated framework dSYM directories in `out_dir` whenever a build switches
/// dynamic -> static/pair-only, switches Release -> Debug, or removes a distinct App Clip framework.
pub(crate) fn reconcile_framework_dsym_dirs(
    out_dir: &Path,
    keep_main_dsym: bool,
    keep_clip_dsym: bool,
) -> Result<(), String> {
    for (dir_name, keep) in [("FrameworkDSYMs", keep_main_dsym), ("ClipFrameworkDSYMs", keep_clip_dsym)] {
        if !keep {
            let dir = out_dir.join(dir_name);
            if dir.exists() {
                fs::remove_dir_all(&dir)
                    .map_err(|e| format!("failed to remove stale '{}': {e}", dir.display()))?;
            }
        }
    }
    Ok(())
}

fn macho_uuids_for_file(path: &Path) -> BTreeSet<[u8; 16]> {
    let mut out = BTreeSet::new();
    if path.is_file()
        && let Ok(slices) = inspect_macho_slices(path)
    {
        for s in slices {
            if let Some(u) = s.uuid {
                out.insert(u);
            }
        }
    }
    out
}

fn dsym_bundle_uuids(dsym_dir: &Path) -> BTreeSet<[u8; 16]> {
    let mut out = BTreeSet::new();
    let dwarf_dir = dsym_dir.join("Contents/Resources/DWARF");
    if let Ok(entries) = fs::read_dir(&dwarf_dir) {
        for entry in entries.flatten() {
            out.extend(macho_uuids_for_file(&entry.path()));
        }
    }
    out
}

/// Stages pre-generated `NvApp.framework.dSYM` (from `out_dir/FrameworkDSYMs/`) and distinct App
/// Clip `NvApp.framework.dSYM` (from `out_dir/ClipFrameworkDSYMs/` as `NvAppClip.framework.dSYM`)
/// into `<xcarchive>/dSYMs/` by matching candidate DWARF `LC_UUID`s against all embedded
/// `NvApp.framework` binaries across both top-level `Products/Applications/*.app` (including
/// standalone App Clip archives) and nested `AppClips/*.app`, deduplicating shared UUIDs and
/// skipping stale dSYMs after dynamic -> static or distinct Clip -> shared/no-Clip transitions.
pub(crate) fn stage_framework_dsyms_into_xcarchive(
    out_dir: &Path,
    xcarchive_path: &Path,
) -> Result<(), String> {
    let apps_dir = xcarchive_path.join("Products/Applications");
    let mut archived_nvapp_uuids = BTreeSet::new();
    if let Ok(apps) = fs::read_dir(&apps_dir) {
        for app_entry in apps.flatten() {
            let app_path = app_entry.path();
            if !app_path.is_dir() {
                continue;
            }
            archived_nvapp_uuids.extend(macho_uuids_for_file(
                &app_path.join("Frameworks/NvApp.framework/NvApp"),
            ));
            if let Ok(clips) = fs::read_dir(app_path.join("AppClips")) {
                for clip_entry in clips.flatten() {
                    let clip_path = clip_entry.path();
                    if clip_path.is_dir() {
                        archived_nvapp_uuids.extend(macho_uuids_for_file(
                            &clip_path.join("Frameworks/NvApp.framework/NvApp"),
                        ));
                    }
                }
            }
        }
    }
    if archived_nvapp_uuids.is_empty() {
        return Ok(());
    }

    let dsyms_dir = xcarchive_path.join("dSYMs");
    let main_src = out_dir.join("FrameworkDSYMs/NvApp.framework.dSYM");
    let clip_src = out_dir.join("ClipFrameworkDSYMs/NvApp.framework.dSYM");
    let mut staged_uuids = BTreeSet::new();
    for (src, dst_name) in [
        (main_src.as_path(), "NvApp.framework.dSYM"),
        (clip_src.as_path(), "NvAppClip.framework.dSYM"),
    ] {
        if !src.is_dir() {
            continue;
        }
        let src_uuids = dsym_bundle_uuids(src);
        let covers_new = src_uuids
            .iter()
            .any(|u| archived_nvapp_uuids.contains(u) && !staged_uuids.contains(u));
        if !covers_new {
            continue;
        }
        let dst = dsyms_dir.join(dst_name);
        if dst.exists() {
            fs::remove_dir_all(&dst)
                .map_err(|e| format!("failed to clean '{}': {e}", dst.display()))?;
        }
        copy_dir_recursive(src, &dst)?;
        staged_uuids.extend(src_uuids);
    }
    Ok(())
}
