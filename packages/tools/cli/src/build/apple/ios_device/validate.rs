//! Apple TN2435 iOS device distribution-eligibility validation & target framework staging.
//!
//! Apple Technical Note TN2435 prohibits embedding standalone third-party `.dylib` files inside
//! `Frameworks/` of distributed iOS apps. NativeView statically links C ABI dependencies
//! (`libnativeview_updater.a`, `libnativeview_guest_wasm.a`, `libnv_runtime.a`) directly into
//! `libnv_ios_host.a`, permits Apple Swift compatibility dylibs (`libswift*.dylib`), and permits
//! only valid `.framework` bundles (`Info.plist` + valid Mach-O with `@rpath/<Name>.framework/<Name>`
//! `LC_ID_DYLIB`) in `Frameworks/`.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::deploy::ends_with_ignore_ascii_case;

use super::host::IosLinkManifest;

const MH_MAGIC_64: u32 = 0xFEED_FACF;
const MH_CIGAM_64: u32 = 0xCFFA_EDFE;
const FAT_MAGIC: u32 = 0xCAFE_BABE;
const FAT_CIGAM: u32 = 0xBEBA_FECA;
const LC_ID_DYLIB: u32 = 0x0D;
const LC_UUID: u32 = 0x1B;
const LC_LOAD_DYLIB: u32 = 0x0C;
const LC_LOAD_WEAK_DYLIB: u32 = 0x8000_0018;
const LC_REEXPORT_DYLIB: u32 = 0x8000_001F;
const LC_LAZY_LOAD_DYLIB: u32 = 0x20;

/// Strictness mode distinguishing local Debug/development device builds from App Store / IPA
/// distribution validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IosBundleValidationMode {
    /// Local Xcode Debug device build: permits development dylibs (e.g. Xcode debug/swift) while
    /// still requiring valid bundle structure, Mach-O binaries, and zero third-party `.dylib`s.
    Development,
    /// Release / Archive / App Store distribution: strict Apple TN2435 enforcement.
    Distribution,
}

/// Parsed load-command metadata for ONE Mach-O architecture slice.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct MachoSliceInfo {
    pub id_dylib: Option<String>,
    pub load_dylibs: Vec<String>,
    pub uuid: Option<[u8; 16]>,
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let s = bytes.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u32_be(bytes: &[u8], off: usize) -> Option<u32> {
    let s = bytes.get(off..off + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn parse_single_macho_slice(slice: &[u8], label: &str) -> Result<MachoSliceInfo, String> {
    if slice.len() < 32 {
        return Err(format!("'{label}': truncated Mach-O binary ({} bytes < 32)", slice.len()));
    }
    let magic_le = read_u32_le(slice, 0).unwrap_or(0);
    let read_u32 = if magic_le == MH_MAGIC_64 {
        read_u32_le
    } else if magic_le == MH_CIGAM_64 {
        read_u32_be
    } else {
        return Err(format!(
            "'{label}': unsupported or corrupt Mach-O header magic 0x{magic_le:08x}"
        ));
    };
    let ncmds = read_u32(slice, 16).unwrap_or(0) as usize;
    let sizeofcmds = read_u32(slice, 20).unwrap_or(0) as usize;
    if 32usize.checked_add(sizeofcmds).is_none_or(|end| end > slice.len()) {
        return Err(format!(
            "'{label}': Mach-O load commands extend past EOF (sizeofcmds={sizeofcmds}, len={})",
            slice.len()
        ));
    }
    let mut info = MachoSliceInfo::default();
    let mut off = 32usize;
    for _ in 0..ncmds {
        let cmd = read_u32(slice, off)
            .ok_or_else(|| format!("'{label}': truncated Mach-O load command at offset {off}"))?;
        let cmdsize = read_u32(slice, off + 4)
            .map(|v| v as usize)
            .ok_or_else(|| format!("'{label}': truncated Mach-O cmdsize at offset {off}"))?;
        if cmdsize < 8 || off.saturating_add(cmdsize) > slice.len() {
            return Err(format!(
                "'{label}': invalid Mach-O load command size {cmdsize} at offset {off}"
            ));
        }
        if cmd == LC_UUID && cmdsize >= 24 {
            let mut uuid = [0u8; 16];
            uuid.copy_from_slice(&slice[off + 8..off + 24]);
            info.uuid = Some(uuid);
        } else if matches!(
            cmd,
            LC_ID_DYLIB | LC_LOAD_DYLIB | LC_LOAD_WEAK_DYLIB | LC_REEXPORT_DYLIB | LC_LAZY_LOAD_DYLIB
        ) && cmdsize >= 24
            && let Some(str_off) = read_u32(slice, off + 8).map(|v| v as usize)
            && str_off < cmdsize
        {
            let raw = &slice[off + str_off..off + cmdsize];
            let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
            if let Ok(name) = std::str::from_utf8(&raw[..end]) {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    if cmd == LC_ID_DYLIB {
                        if info.id_dylib.is_none() {
                            info.id_dylib = Some(trimmed.to_owned());
                        }
                    } else if !info.load_dylibs.iter().any(|existing| existing == trimmed) {
                        info.load_dylibs.push(trimmed.to_owned());
                    }
                }
            }
        }
        off = off.saturating_add(cmdsize);
    }
    Ok(info)
}

/// Parses every architecture slice of a thin or universal fat Mach-O binary, honoring `FAT_MAGIC`
/// (big-endian) vs `FAT_CIGAM` (little-endian) header byte order and failing closed on truncated
/// or unrecognized binaries.
pub(crate) fn inspect_macho_slices_from_bytes(
    bytes: &[u8],
    label: &str,
) -> Result<Vec<MachoSliceInfo>, String> {
    if bytes.len() < 8 {
        return Err(format!("'{label}': truncated Mach-O binary ({} bytes)", bytes.len()));
    }
    let magic_be = read_u32_be(bytes, 0).unwrap_or(0);
    if magic_be == FAT_MAGIC || magic_be == FAT_CIGAM {
        let read_fat_u32 = if magic_be == FAT_MAGIC { read_u32_be } else { read_u32_le };
        let nfat = read_fat_u32(bytes, 4).unwrap_or(0) as usize;
        if nfat == 0 {
            return Err(format!("'{label}': universal fat Mach-O contains zero slices"));
        }
        let mut slices = Vec::with_capacity(nfat);
        for i in 0..nfat {
            let entry_off = 8 + i * 20;
            let arch_off = read_fat_u32(bytes, entry_off + 8)
                .map(|v| v as usize)
                .ok_or_else(|| format!("'{label}': truncated fat Mach-O arch entry #{i}"))?;
            let arch_size = read_fat_u32(bytes, entry_off + 12)
                .map(|v| v as usize)
                .ok_or_else(|| format!("'{label}': truncated fat Mach-O arch size #{i}"))?;
            let sub = bytes
                .get(arch_off..arch_off.saturating_add(arch_size))
                .ok_or_else(|| format!("'{label}': fat Mach-O slice #{i} extends past EOF"))?;
            slices.push(parse_single_macho_slice(sub, &format!("{label}[slice #{i}]"))?);
        }
        Ok(slices)
    } else {
        Ok(vec![parse_single_macho_slice(bytes, label)?])
    }
}

pub(crate) fn inspect_macho_slices(path: &Path) -> Result<Vec<MachoSliceInfo>, String> {
    let bytes = fs::read(path)
        .map_err(|e| format!("failed to read Mach-O binary '{}': {e}", path.display()))?;
    inspect_macho_slices_from_bytes(&bytes, &path.display().to_string())
}

fn is_apple_swift_compat_dylib_name(name: &str) -> bool {
    name.len() >= 14
        && name.is_char_boundary(8)
        && name[..8].eq_ignore_ascii_case("libswift")
        && ends_with_ignore_ascii_case(name, ".dylib")
}

fn is_apple_swift_compat_load(dep: &str) -> bool {
    dep.rsplit('/').next().is_some_and(is_apple_swift_compat_dylib_name)
        && (dep.starts_with("@rpath/") || dep.starts_with("/usr/lib/swift/"))
}

fn is_disallowed_ios_dylib_load(dep: &str, mode: IosBundleValidationMode) -> bool {
    if dep.starts_with("/System/Library/")
        || dep.starts_with("/usr/lib/")
        || is_apple_swift_compat_load(dep)
    {
        return false;
    }
    if mode == IosBundleValidationMode::Development
        && (dep.contains("libMainThreadChecker.dylib")
            || dep.contains("libBacktraceRecording.dylib")
            || dep.contains("libViewDebuggerSupport.dylib")
            || dep.contains("libclang_rt."))
    {
        return false;
    }
    ends_with_ignore_ascii_case(dep, ".dylib")
}

pub(crate) fn is_disallowed_ios_dylib_load_for_distribution(dep: &str) -> bool {
    is_disallowed_ios_dylib_load(dep, IosBundleValidationMode::Distribution)
}

/// Validates an [`IosLinkManifest`] before Xcode project generation, failing closed if any
/// bare standalone third-party `.dylib` is present (per Apple TN2435).
pub(crate) fn validate_ios_device_link_manifest(manifest: &IosLinkManifest) -> Result<(), String> {
    if !manifest.runtime_libs.is_empty() {
        let names: Vec<String> = manifest
            .runtime_libs
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        return Err(format!(
            "Apple TN2435 violation: iOS device builds cannot embed standalone third-party .dylib \
             libraries ({}). Statically link dependencies as `.a` archives into `libnv_ios_host.a` \
             (e.g. `libnativeview_updater.a`, `libnativeview_guest_wasm.a`) or package them as \
             signed `.framework` bundles with Info.plist and `@rpath/<Name>.framework/<Name>` install name.",
            names.join(", ")
        ));
    }
    for fw_bundle in &manifest.framework_bundles {
        validate_ios_framework_bundle(fw_bundle)?;
    }
    Ok(())
}

/// Recursively copies a validated `.framework` bundle directory into `dst_fw`.
pub(crate) fn stage_ios_framework_bundle(src_fw: &Path, dst_fw: &Path) -> Result<(), String> {
    validate_ios_framework_bundle(src_fw)?;
    if dst_fw.exists() {
        fs::remove_dir_all(dst_fw)
            .map_err(|e| format!("failed to clean '{}': {e}", dst_fw.display()))?;
    }
    copy_dir_tree(src_fw, dst_fw)
}

/// Reconciles `fw_dir` (`Frameworks/` or `ClipFrameworks/`) against `expected_bundles`: removes
/// stale cached `.framework` directories (preserving `NvApp.framework` when `keep_nv_app` is
/// `true`), stages every bundle in `expected_bundles`, and returns the sorted list of extra
/// staged `.framework` bundle directory names (excluding `NvApp.framework`).
pub(crate) fn reconcile_ios_framework_dir(
    fw_dir: &Path,
    expected_bundles: &[PathBuf],
    keep_nv_app: bool,
) -> Result<Vec<String>, String> {
    let mut expected_names = BTreeSet::new();
    for src in expected_bundles {
        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("invalid framework bundle path '{}'", src.display()))?;
        expected_names.insert(name.to_owned());
    }
    if fw_dir.is_dir() {
        for entry in fs::read_dir(fw_dir)
            .map_err(|e| format!("failed to read '{}': {e}", fw_dir.display()))?
            .flatten()
        {
            let p = entry.path();
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if keep_nv_app && name == "NvApp.framework" {
                continue;
            }
            if !expected_names.contains(&name) {
                if p.is_dir() {
                    fs::remove_dir_all(&p)
                        .map_err(|e| format!("failed to remove stale '{}': {e}", p.display()))?;
                } else {
                    fs::remove_file(&p)
                        .map_err(|e| format!("failed to remove stale '{}': {e}", p.display()))?;
                }
            }
        }
    }
    if !expected_bundles.is_empty() {
        fs::create_dir_all(fw_dir)
            .map_err(|e| format!("failed to create '{}': {e}", fw_dir.display()))?;
        for src in expected_bundles {
            if let Some(name) = src.file_name() {
                stage_ios_framework_bundle(src, &fw_dir.join(name))?;
            }
        }
    }
    Ok(expected_names
        .into_iter()
        .filter(|n| n != "NvApp.framework")
        .collect())
}

fn copy_dir_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("failed to create '{}': {e}", dst.display()))?;
    for entry in fs::read_dir(src)
        .map_err(|e| format!("failed to read '{}': {e}", src.display()))?
        .flatten()
    {
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_tree(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path).map_err(|e| {
                format!("failed to copy '{}' -> '{}': {e}", src_path.display(), dst_path.display())
            })?;
        }
    }
    Ok(())
}

/// Validates a single `.framework` bundle directory (`Info.plist`, binary `<Name>`, valid Mach-O,
/// and mandatory `@rpath/<Name>.framework/<Name>` `LC_ID_DYLIB`).
pub(crate) fn validate_ios_framework_bundle(fw_dir: &Path) -> Result<(), String> {
    validate_ios_framework_bundle_with_mode(fw_dir, IosBundleValidationMode::Distribution)
}

fn validate_ios_framework_bundle_with_mode(
    fw_dir: &Path,
    mode: IosBundleValidationMode,
) -> Result<(), String> {
    let dir_name = fw_dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("invalid iOS framework bundle path '{}'", fw_dir.display()))?;
    let Some(fw_name) = dir_name
        .len()
        .checked_sub(10)
        .filter(|&i| dir_name.is_char_boundary(i) && dir_name[i..].eq_ignore_ascii_case(".framework"))
        .map(|i| &dir_name[..i])
        .filter(|n| !n.is_empty())
    else {
        return Err(format!(
            "Apple TN2435 violation: '{}' is not a valid `<Name>.framework` bundle directory",
            fw_dir.display()
        ));
    };
    if !fw_dir.is_dir() {
        return Err(format!("iOS framework bundle '{}' does not exist or is not a directory", fw_dir.display()));
    }
    if !fw_dir.join("Info.plist").is_file() {
        return Err(format!("Apple TN2435 violation: iOS framework bundle '{}' is missing required Info.plist", fw_dir.display()));
    }
    let bin = fw_dir.join(fw_name);
    if !bin.is_file() {
        return Err(format!("Apple TN2435 violation: iOS framework bundle '{}' is missing binary '{fw_name}'", fw_dir.display()));
    }
    let expected_id = format!("@rpath/{fw_name}.framework/{fw_name}");
    let slices = inspect_macho_slices(&bin)?;
    for (idx, slice) in slices.iter().enumerate() {
        match slice.id_dylib.as_deref() {
            Some(actual_id) if actual_id == expected_id => {}
            Some(actual_id) => return Err(format!(
                "Apple TN2435 violation: framework '{}' slice #{idx} has LC_ID_DYLIB '{actual_id}' (expected '{expected_id}')",
                bin.display()
            )),
            None => return Err(format!(
                "Apple TN2435 violation: framework '{}' slice #{idx} is missing required LC_ID_DYLIB (expected '{expected_id}')",
                bin.display()
            )),
        }
        for dep in &slice.load_dylibs {
            if is_disallowed_ios_dylib_load(dep, mode) {
                return Err(format!(
                    "Apple TN2435 violation: framework '{}' slice #{idx} links unsupported standalone dylib '{dep}'",
                    bin.display()
                ));
            }
        }
    }
    Ok(())
}

/// Validates `out_dir/Frameworks` contains ZERO bare third-party `.dylib` files and only valid
/// `.framework` bundles (plus Apple `libswift*.dylib` compatibility libraries when present).
pub(crate) fn validate_ios_device_staging_frameworks(out_dir: &Path) -> Result<(), String> {
    validate_ios_frameworks_dir_with_mode(&out_dir.join("Frameworks"), IosBundleValidationMode::Distribution)
}

fn validate_ios_frameworks_dir_with_mode(
    fw_root: &Path,
    mode: IosBundleValidationMode,
) -> Result<(), String> {
    if !fw_root.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(fw_root)
        .map_err(|e| format!("failed to read '{}': {e}", fw_root.display()))?
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for entry in entries {
        let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if entry.is_file() {
            if is_apple_swift_compat_dylib_name(name) {
                continue;
            }
            return Err(format!(
                "Apple TN2435 violation: standalone file '{}' is forbidden inside iOS '{}'; \
                 use static `.a` linkage or a signed `.framework` bundle",
                name,
                fw_root.display()
            ));
        }
        if entry.is_dir() {
            validate_ios_framework_bundle_with_mode(&entry, mode)?;
        }
    }
    Ok(())
}

/// Validates a generated iOS device `.xcodeproj/project.pbxproj` and staging directories against
/// Apple TN2435 (zero `compiled.mach-o.dylib` references and zero standalone `.dylib` files).
pub(crate) fn validate_ios_device_xcodeproj_distribution_eligibility(
    pbxproj: &str,
    out_dir: &Path,
) -> Result<(), String> {
    validate_ios_device_staging_frameworks(out_dir)?;
    validate_ios_frameworks_dir_with_mode(
        &out_dir.join("ClipFrameworks"),
        IosBundleValidationMode::Distribution,
    )?;
    if pbxproj.contains("compiled.mach-o.dylib") {
        return Err(
            "Apple TN2435 violation: generated iOS Xcode project references `compiled.mach-o.dylib` \
             (standalone third-party `.dylib` embedding is unsupported on iOS)"
                .to_owned(),
        );
    }
    for line in pbxproj.lines() {
        if (line.contains("in Embed Frameworks") || line.contains("in Frameworks"))
            && line.contains(".dylib")
        {
            return Err(format!(
                "Apple TN2435 violation: generated iOS Xcode project embeds/links bare `.dylib`: {}",
                line.trim()
            ));
        }
    }
    Ok(())
}

/// Extracts `CFBundleExecutable` from either XML plist bytes or Apple binary plist (`bplist00`).
pub(crate) fn extract_plist_cf_bundle_executable_from_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(b"bplist00") {
        return parse_bplist_cf_bundle_executable(bytes);
    }
    let xml = std::str::from_utf8(bytes).ok()?;
    let after_key = xml.split_once("<key>CFBundleExecutable</key>")?.1;
    let after_open = after_key.trim_start().strip_prefix("<string>")?;
    let val = after_open.split_once("</string>")?.0.trim();
    (!val.is_empty()).then(|| val.to_owned())
}

fn parse_bplist_cf_bundle_executable(bytes: &[u8]) -> Option<String> {
    // Prefer macOS `plutil -convert xml1 -o - -` when available, else pure-Rust bplist00 parser.
    if cfg!(target_os = "macos")
        && let Ok(mut child) = Command::new("plutil")
            .args(["-convert", "xml1", "-o", "-", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(bytes);
        }
        if let Ok(out) = child.wait_with_output()
            && out.status.success()
            && let Some(val) = extract_plist_cf_bundle_executable_from_bytes(&out.stdout)
        {
            return Some(val);
        }
    }
    parse_bplist00_dict_string(bytes, "CFBundleExecutable")
}

/// Minimal pure-Rust `bplist00` top-level dictionary string lookup (cross-platform fallback for
/// Linux/Windows tests and hosts without `plutil`).
fn parse_bplist00_dict_string(bytes: &[u8], wanted_key: &str) -> Option<String> {
    if bytes.len() < 40 || !bytes.starts_with(b"bplist00") {
        return None;
    }
    let trailer = &bytes[bytes.len() - 32..];
    let offset_int_size = usize::from(trailer[6]);
    let obj_ref_size = usize::from(trailer[7]);
    let num_objects = usize::try_from(u64::from_be_bytes(trailer[8..16].try_into().ok()?)).ok()?;
    let top_object = usize::try_from(u64::from_be_bytes(trailer[16..24].try_into().ok()?)).ok()?;
    let offset_table_offset =
        usize::try_from(u64::from_be_bytes(trailer[24..32].try_into().ok()?)).ok()?;
    if !(1..=8).contains(&offset_int_size) || !(1..=8).contains(&obj_ref_size) || top_object >= num_objects {
        return None;
    }
    let read_be_uint = |slice: &[u8]| -> Option<usize> {
        let mut v = 0usize;
        for &b in slice {
            v = v.checked_shl(8)?.checked_add(usize::from(b))?;
        }
        Some(v)
    };
    let obj_offset = |idx: usize| -> Option<usize> {
        let start = offset_table_offset.checked_add(idx.checked_mul(offset_int_size)?)?;
        read_be_uint(bytes.get(start..start + offset_int_size)?)
    };
    let read_len_and_body = |off: usize| -> Option<(u8, usize, usize)> {
        let marker = *bytes.get(off)?;
        let kind = marker >> 4;
        let low = usize::from(marker & 0x0F);
        if low < 0x0F {
            return Some((kind, low, off + 1));
        }
        let int_marker = *bytes.get(off + 1)?;
        if (int_marker >> 4) != 0x01 {
            return None;
        }
        let nbytes = 1usize << (int_marker & 0x0F);
        let len = read_be_uint(bytes.get(off + 2..off + 2 + nbytes)?)?;
        Some((kind, len, off + 2 + nbytes))
    };
    let read_string = |idx: usize| -> Option<String> {
        let (kind, len, body) = read_len_and_body(obj_offset(idx)?)?;
        match kind {
            0x05 => std::str::from_utf8(bytes.get(body..body + len)?).ok().map(str::to_owned),
            0x06 => {
                let raw = bytes.get(body..body + len.checked_mul(2)?)?;
                let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|&c| u16::from_be_bytes(c)).collect();
                String::from_utf16(&units).ok()
            }
            _ => None,
        }
    };

    let (top_kind, count, body) = read_len_and_body(obj_offset(top_object)?)?;
    if top_kind != 0x0D {
        return None;
    }
    let vals_start = body.checked_add(count.checked_mul(obj_ref_size)?)?;
    for i in 0..count {
        let k_off = body + i * obj_ref_size;
        let v_off = vals_start + i * obj_ref_size;
        let k_idx = read_be_uint(bytes.get(k_off..k_off + obj_ref_size)?)?;
        let v_idx = read_be_uint(bytes.get(v_off..v_off + obj_ref_size)?)?;
        if read_string(k_idx).as_deref() == Some(wanted_key) {
            return read_string(v_idx).filter(|s| !s.trim().is_empty());
        }
    }
    None
}

/// Validates an iOS `.app` bundle under the selected [`IosBundleValidationMode`].
pub(crate) fn validate_ios_device_bundle(
    app_bundle: &Path,
    mode: IosBundleValidationMode,
) -> Result<(), String> {
    if !app_bundle.is_dir() {
        return Err(format!("iOS app bundle does not exist: '{}'", app_bundle.display()));
    }
    validate_ios_frameworks_dir_with_mode(&app_bundle.join("Frameworks"), mode)?;

    let plist_path = app_bundle.join("Info.plist");
    if !plist_path.is_file() {
        return Err(format!("iOS app bundle '{}' is missing required Info.plist", app_bundle.display()));
    }
    let plist_bytes = fs::read(&plist_path)
        .map_err(|e| format!("failed to read '{}': {e}", plist_path.display()))?;
    let exe_name = extract_plist_cf_bundle_executable_from_bytes(&plist_bytes).ok_or_else(|| {
        format!("iOS app bundle '{}' Info.plist is missing a valid CFBundleExecutable", app_bundle.display())
    })?;
    let canon_exe = resolve_contained_bundle_executable(app_bundle, &exe_name)?;
    let exe_path = app_bundle.join(&exe_name);
    let slices = inspect_macho_slices(&canon_exe)?;
    for (idx, slice) in slices.iter().enumerate() {
        for dep in &slice.load_dylibs {
            if is_disallowed_ios_dylib_load(dep, mode) {
                return Err(format!(
                    "Apple TN2435 violation: iOS executable '{}' slice #{idx} links unsupported standalone dylib '{}' \
                     (must link statically or via a signed `.framework` bundle)",
                    exe_path.display(),
                    dep
                ));
            }
        }
    }

    let clips_dir = app_bundle.join("AppClips");
    if clips_dir.is_dir() {
        let mut clips: Vec<_> = fs::read_dir(&clips_dir)
            .map_err(|e| format!("failed to read '{}': {e}", clips_dir.display()))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        clips.sort();
        for clip in clips {
            validate_ios_device_bundle(&clip, mode)?;
        }
    }
    Ok(())
}

/// Validates that a `CFBundleExecutable` value is a single safe path component.
pub(crate) fn validate_bundle_executable_name(bundle_label: &str, exe_name: &str) -> Result<(), String> {
    let mut comps = Path::new(exe_name).components();
    let single = matches!(comps.next(), Some(std::path::Component::Normal(_))) && comps.next().is_none();
    let bad = exe_name.is_empty() || matches!(exe_name, "." | "..") || exe_name.contains(['/', '\\'])
        || exe_name.bytes().any(|b| b < 0x20 || b == 0x7f) || !single;
    if bad {
        return Err(format!("iOS app bundle '{bundle_label}' Info.plist has unsafe CFBundleExecutable '{exe_name}' (must be a single path component)"));
    }
    Ok(())
}

/// Validates `exe_name` and resolves `<app_bundle>/<exe_name>` contained inside `app_bundle`.
pub(crate) fn resolve_contained_bundle_executable(app_bundle: &Path, exe_name: &str) -> Result<std::path::PathBuf, String> {
    validate_bundle_executable_name(&app_bundle.display().to_string(), exe_name)?;
    let exe_path = app_bundle.join(exe_name);
    if !exe_path.is_file() {
        return Err(format!("iOS app bundle '{}' is missing main executable '{}'", app_bundle.display(), exe_path.display()));
    }
    let canon_bundle = fs::canonicalize(app_bundle).map_err(|e| format!("failed to canonicalize '{}': {e}", app_bundle.display()))?;
    let canon_exe = fs::canonicalize(&exe_path).map_err(|e| format!("failed to canonicalize '{}': {e}", exe_path.display()))?;
    if !canon_exe.starts_with(&canon_bundle) {
        return Err(format!("iOS app bundle '{}' CFBundleExecutable '{exe_name}' resolves outside bundle root", app_bundle.display()));
    }
    Ok(canon_exe)
}

/// Validates an exported/archived iOS device `.app` bundle for Apple App Store distribution
/// eligibility (strict Apple TN2435 enforcement).
pub(crate) fn validate_ios_device_bundle_distribution_eligibility(
    app_bundle: &Path,
) -> Result<(), String> {
    validate_ios_device_bundle(app_bundle, IosBundleValidationMode::Distribution)
}
