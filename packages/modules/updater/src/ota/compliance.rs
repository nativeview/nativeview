//! App Store / Google Play compliance verifier for OTA payloads.
//!
//! Ensures OTA bundles contain strictly interpreted WebAssembly (`\0asm`) and static assets —
//! never native executable code, shared libraries, DEX bytecode, or path-traversal filenames.

use std::path::{Component, Path};

use crate::error::UpdaterError;
use crate::policy::{MAX_OTA_ASSET_BYTES, MAX_WASM_BYTES};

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

/// Validates a relative asset path inside an OTA payload against traversal and banned native
/// executable/library extensions.
pub fn validate_ota_rel_path(rel_path: &str) -> Result<(), UpdaterError> {
    if rel_path.is_empty() {
        return Err(UpdaterError::ComplianceViolation(
            "empty OTA asset path".into(),
        ));
    }
    if rel_path.bytes().any(|b| b == 0) {
        return Err(UpdaterError::ComplianceViolation(
            "NUL byte in OTA asset path".into(),
        ));
    }
    if rel_path.starts_with('/')
        || rel_path.starts_with('\\')
        || rel_path.contains('\\')
        || rel_path.contains(':')
    {
        return Err(UpdaterError::ComplianceViolation(format!(
            "non-relative OTA asset path `{rel_path}`"
        )));
    }
    let mut component_count = 0usize;
    for comp in Path::new(rel_path).components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(UpdaterError::ComplianceViolation(format!(
                "non-normal path component in OTA asset path `{rel_path}`"
            )));
        }
        component_count += 1;
    }
    if component_count == 0 {
        return Err(UpdaterError::ComplianceViolation(
            "empty OTA asset path".into(),
        ));
    }

    for segment in rel_path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(UpdaterError::ComplianceViolation(format!(
                "path traversal segment in OTA asset path `{rel_path}`"
            )));
        }
        for &ext in BANNED_NATIVE_EXTENSIONS {
            if segment.len() >= ext.len()
                && segment[segment.len() - ext.len()..].eq_ignore_ascii_case(ext)
            {
                return Err(UpdaterError::ComplianceViolation(format!(
                    "banned native binary extension `{ext}` in OTA path `{rel_path}`"
                )));
            }
        }
        // Also catch versioned Linux shared libraries such as `libfoo.so.1.2`.
        if segment
            .as_bytes()
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b".so."))
        {
            return Err(UpdaterError::ComplianceViolation(format!(
                "banned versioned shared object in OTA path `{rel_path}`"
            )));
        }
    }
    Ok(())
}

/// Inspects leading magic bytes of `bytes` and returns the detected native executable format
/// name if `bytes` looks like Mach-O, ELF, PE, or DEX bytecode.
#[must_use]
pub fn detect_native_binary_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 4 {
        let head = [bytes[0], bytes[1], bytes[2], bytes[3]];
        match head {
            // Mach-O 32/64 little & big endian + Fat/Universal Mach-O
            [0xFE, 0xED, 0xFA, 0xCE]
            | [0xCE, 0xFA, 0xED, 0xFE]
            | [0xFE, 0xED, 0xFA, 0xCF]
            | [0xCF, 0xFA, 0xED, 0xFE]
            | [0xCA, 0xFE, 0xBA, 0xBE]
            | [0xBE, 0xBA, 0xFE, 0xCA]
            | [0xCA, 0xFE, 0xBA, 0xBF]
            | [0xBF, 0xBA, 0xFE, 0xCA] => return Some("Mach-O"),
            // ELF
            [0x7F, b'E', b'L', b'F'] => return Some("ELF"),
            // Android DEX / ODEX
            [b'd', b'e', b'x', b'\n'] | [b'd', b'e', b'y', b'\n'] => return Some("DEX"),
            // Raw PE signature or standard DOS MZ stub header
            [b'P', b'E', 0x00, 0x00] | [b'M', b'Z', 0x90, 0x00] => return Some("PE"),
            _ => {}
        }
    }
    // Check full PE header via DOS `e_lfanew` pointer at offset 0x3C.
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

/// Validates an OTA primary WASM payload: bounded by `MAX_WASM_BYTES`, starts with the standard
/// WebAssembly v1 header (`\0asm\x01\x00\x00\x00`), and contains no native binary magic.
pub fn validate_ota_wasm(bytes: &[u8]) -> Result<(), UpdaterError> {
    if bytes.len() > MAX_WASM_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: bytes.len() as u64,
            max: u64::from(MAX_WASM_BYTES),
        });
    }
    if let Some(format) = detect_native_binary_magic(bytes) {
        return Err(UpdaterError::ComplianceViolation(format!(
            "OTA WASM payload contains native {format} binary magic"
        )));
    }
    if bytes.len() < 8 || &bytes[0..8] != b"\0asm\x01\x00\x00\x00" {
        return Err(UpdaterError::ComplianceViolation(
            "OTA WASM payload does not begin with valid WebAssembly v1 magic header".into(),
        ));
    }
    Ok(())
}

/// Validates a single OTA static asset file path, size bound, and magic bytes.
pub fn validate_ota_asset(rel_path: &str, bytes: &[u8]) -> Result<(), UpdaterError> {
    validate_ota_rel_path(rel_path)?;
    if bytes.len() > MAX_OTA_ASSET_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: bytes.len() as u64,
            max: u64::from(MAX_OTA_ASSET_BYTES),
        });
    }
    if let Some(format) = detect_native_binary_magic(bytes) {
        return Err(UpdaterError::ComplianceViolation(format!(
            "OTA asset `{rel_path}` contains disallowed native {format} binary magic"
        )));
    }
    Ok(())
}
