//! App Store / Google Play store-compliance auditor for OTA WASM and static asset payloads
//! (mirrors `nativeview_updater::ota::compliance` byte-for-byte).

use std::fs;
use std::path::{Component, Path, PathBuf};

/// Maximum OTA WASM module size matching `nativeview_updater::policy::MAX_WASM_BYTES` (32 MiB).
pub const MAX_WASM_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum OTA asset pack size matching `nativeview_updater::policy::MAX_OTA_ASSET_BYTES` (64 MiB).
pub const MAX_OTA_ASSET_BYTES: u64 = 64 * 1024 * 1024;

/// File extensions permanently rejected inside signed OTA payloads.
pub const BANNED_NATIVE_EXTENSIONS: &[&str] = &[
    ".dylib",
    ".so",
    ".dll",
    ".exe",
    ".dex",
    ".apk",
    ".framework",
    ".macho",
];

/// Validates a relative asset path inside an OTA bundle against traversal and banned native
/// executable/library extensions.
pub fn validate_ota_rel_path(rel_path: &str) -> Result<(), String> {
    if rel_path.is_empty() {
        return Err("store compliance violation: empty OTA asset path".to_owned());
    }
    if rel_path.bytes().any(|b| b == 0) {
        return Err("store compliance violation: NUL byte in OTA asset path".to_owned());
    }
    if rel_path.starts_with('/')
        || rel_path.starts_with('\\')
        || rel_path.contains('\\')
        || rel_path.contains(':')
    {
        return Err(format!(
            "store compliance violation: non-relative OTA asset path `{rel_path}`"
        ));
    }
    let mut has_component = false;
    for comp in Path::new(rel_path).components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(format!(
                "store compliance violation: non-normal path component in OTA asset path `{rel_path}`"
            ));
        }
        has_component = true;
    }
    if !has_component {
        return Err("store compliance violation: empty OTA asset path".to_owned());
    }
    for segment in rel_path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!(
                "store compliance violation: path traversal segment in OTA asset path `{rel_path}`"
            ));
        }
        for &ext in BANNED_NATIVE_EXTENSIONS {
            if segment
                .len()
                .checked_sub(ext.len())
                .is_some_and(|start| {
                    segment.is_char_boundary(start) && segment[start..].eq_ignore_ascii_case(ext)
                })
            {
                return Err(format!(
                    "store compliance violation: banned native binary extension `{ext}` in OTA path `{rel_path}`"
                ));
            }
        }
        if segment.as_bytes().windows(4).any(|w| w.eq_ignore_ascii_case(b".so.")) {
            return Err(format!(
                "store compliance violation: banned versioned shared object in OTA path `{rel_path}`"
            ));
        }
    }
    Ok(())
}

/// Detects native executable magic bytes (Mach-O 32/64/Fat, ELF, PE/MZ, DEX/ODEX).
#[must_use]
pub fn detect_native_binary_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 4 {
        match [bytes[0], bytes[1], bytes[2], bytes[3]] {
            [0xFE, 0xED, 0xFA, 0xCE]
            | [0xCE, 0xFA, 0xED, 0xFE]
            | [0xFE, 0xED, 0xFA, 0xCF]
            | [0xCF, 0xFA, 0xED, 0xFE]
            | [0xCA, 0xFE, 0xBA, 0xBE]
            | [0xBE, 0xBA, 0xFE, 0xCA]
            | [0xCA, 0xFE, 0xBA, 0xBF]
            | [0xBF, 0xBA, 0xFE, 0xCA] => return Some("Mach-O"),
            [0x7F, b'E', b'L', b'F'] => return Some("ELF"),
            [b'd', b'e', b'x', b'\n'] | [b'd', b'e', b'y', b'\n'] => return Some("DEX"),
            [b'P', b'E', 0x00, 0x00] | [b'M', b'Z', 0x90, 0x00] => return Some("PE"),
            _ => {}
        }
    }
    if bytes.len() >= 0x40 && bytes[0] == b'M' && bytes[1] == b'Z' {
        let pe_offset =
            u32::from_le_bytes([bytes[0x3C], bytes[0x3D], bytes[0x3E], bytes[0x3F]]) as usize;
        if let Some(sig) = bytes.get(pe_offset..pe_offset.saturating_add(4))
            && sig == b"PE\0\0"
        {
            return Some("PE");
        }
    }
    None
}

/// Validates a WASM guest binary against size limits, WebAssembly v1 header, and native magic bytes.
pub fn validate_ota_wasm(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() as u64 > MAX_WASM_BYTES {
        return Err(format!(
            "OTA WASM payload ({} bytes) exceeds MAX_WASM_BYTES ({MAX_WASM_BYTES} bytes)",
            bytes.len()
        ));
    }
    if let Some(fmt) = detect_native_binary_magic(bytes) {
        return Err(format!(
            "store compliance violation: OTA WASM payload contains native {fmt} binary magic"
        ));
    }
    if bytes.len() < 8 || &bytes[0..8] != b"\0asm\x01\x00\x00\x00" {
        return Err(
            "store compliance violation: OTA WASM payload does not begin with valid WebAssembly v1 header (`\\0asm\\x01\\x00\\x00\\x00`)"
                .to_owned(),
        );
    }
    Ok(())
}

/// Validates a single OTA static asset's relative path, size bound, and magic bytes.
pub fn validate_ota_asset(rel_path: &str, bytes: &[u8]) -> Result<(), String> {
    validate_ota_rel_path(rel_path)?;
    if bytes.len() as u64 > MAX_OTA_ASSET_BYTES {
        return Err(format!(
            "OTA asset `{rel_path}` ({} bytes) exceeds MAX_OTA_ASSET_BYTES ({MAX_OTA_ASSET_BYTES} bytes)",
            bytes.len()
        ));
    }
    if let Some(fmt) = detect_native_binary_magic(bytes) {
        return Err(format!(
            "store compliance violation: OTA asset `{rel_path}` contains disallowed native {fmt} binary magic"
        ));
    }
    Ok(())
}

pub(super) fn audit_ota_assets_dir(root: &Path) -> Result<usize, String> {
    if !root.is_dir() {
        return Err(format!("OTA assets directory not found: '{}'", root.display()));
    }
    let mut total_bytes = 0u64;
    let mut count = 0usize;
    audit_ota_assets_recursive(root, root, &mut total_bytes, &mut count)?;
    if total_bytes > MAX_OTA_ASSET_BYTES {
        return Err(format!(
            "OTA assets directory total ({total_bytes} bytes) exceeds MAX_OTA_ASSET_BYTES ({MAX_OTA_ASSET_BYTES} bytes)"
        ));
    }
    Ok(count)
}

fn audit_ota_assets_recursive(
    root: &Path,
    current: &Path,
    total_bytes: &mut u64,
    count: &mut usize,
) -> Result<(), String> {
    let mut children: Vec<PathBuf> = fs::read_dir(current)
        .map_err(|e| format!("failed to read '{}': {e}", current.display()))?
        .map(|entry| {
            entry
                .map(|e| e.path())
                .map_err(|e| format!("failed iterating '{}': {e}", current.display()))
        })
        .collect::<Result<_, _>>()?;
    children.sort();

    for path in children {
        let rel = path
            .strip_prefix(root)
            .map_err(|e| format!("failed to relativize '{}': {e}", path.display()))?;
        let rel_str = rel
            .components()
            .map(|c| {
                c.as_os_str()
                    .to_str()
                    .ok_or_else(|| format!("non-UTF-8 OTA asset path '{}'", rel.display()))
            })
            .collect::<Result<Vec<_>, _>>()?
            .join("/");
        if path.is_dir() {
            validate_ota_rel_path(&rel_str)?;
            audit_ota_assets_recursive(root, &path, total_bytes, count)?;
        } else if path.is_file() {
            let bytes = fs::read(&path)
                .map_err(|e| format!("failed to read OTA asset '{}': {e}", path.display()))?;
            validate_ota_asset(&rel_str, &bytes)?;
            *total_bytes = total_bytes.saturating_add(bytes.len() as u64);
            *count += 1;
        }
    }
    Ok(())
}
