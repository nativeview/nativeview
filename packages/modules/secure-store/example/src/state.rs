//! Pure state model, account/payload presets, and masked/hex display helpers for the
//! `nativeview-secure-store` showcase.

use std::fmt::Write as _;

/// Selectable `(service, account)` key preset exercising both valid keys and `SecureStoreRules`
/// empty-key rejection (`NvModStatus::InvalidArg`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub service: &'static str,
    pub account: &'static str,
    pub summary: &'static str,
}

/// Built-in `(service, account)` scenarios.
pub const ACCOUNT_PRESETS: [AccountPreset; 3] = [
    AccountPreset {
        test_id: "preset-session",
        label: "Session Token",
        service: "auth.nativeview.dev",
        account: "session_token",
        summary: "Primary API session credential scoped to auth.nativeview.dev.",
    },
    AccountPreset {
        test_id: "preset-enc-key",
        label: "Sync Key (Binary)",
        service: "sync.nativeview.dev",
        account: "vault_master_key",
        summary: "Raw binary encryption key stored without UTF-8 encoding overhead.",
    },
    AccountPreset {
        test_id: "preset-invalid-empty",
        label: "Invalid (Empty Account)",
        service: "auth.nativeview.dev",
        account: "",
        summary: "Exercises SecureStoreRules validation returning NvModStatus::InvalidArg.",
    },
];

/// Selectable secret payload preset (UTF-8 tokens and arbitrary binary bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecretPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub bytes: &'static [u8],
}

/// Built-in secret payloads for `set()`.
pub const SECRET_PRESETS: [SecretPreset; 3] = [
    SecretPreset {
        test_id: "payload-token",
        label: "Live Token (UTF-8)",
        bytes: b"nv_tok_live_9f8a7c",
    },
    SecretPreset {
        test_id: "payload-rotated",
        label: "Rotated Token (UTF-8)",
        bytes: b"nv_tok_rotated_42",
    },
    SecretPreset {
        test_id: "payload-binary",
        label: "Binary Key (8 B)",
        bytes: &[0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02, 0x03, 0x04],
    },
];

/// Live readout of the most recent Direct-FFI `SecureStore` operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecureStoreReadout {
    pub last_action: String,
    pub last_value: Option<Vec<u8>>,
    pub last_error: Option<String>,
    pub reveal_secret: bool,
    pub writes_count: u32,
    pub deletes_count: u32,
}

impl Default for SecureStoreReadout {
    fn default() -> Self {
        Self {
            last_action: "Ready — choose an account & payload, then run Set, Get, or Delete."
                .to_owned(),
            last_value: None,
            last_error: None,
            reveal_secret: false,
            writes_count: 0,
            deletes_count: 0,
        }
    }
}

/// Formats `bytes` as either masked bullets or a readable UTF-8 / uppercase hex preview.
#[must_use]
pub fn format_secret_preview(value: Option<&[u8]>, revealed: bool) -> String {
    let Some(bytes) = value else {
        return "(absent)".to_owned();
    };
    if !revealed {
        return format!("•••••••• ({} bytes, masked)", bytes.len());
    }
    if let Ok(text) = std::str::from_utf8(bytes)
        && bytes.iter().all(|&b| b >= 0x20 && b != 0x7F)
    {
        return format!("\"{text}\" ({} bytes, UTF-8)", bytes.len());
    }
    let mut hex = String::with_capacity(bytes.len() * 2 + 24);
    hex.push_str("0x");
    for &b in bytes {
        let _ = write!(&mut hex, "{b:02X}");
    }
    let _ = write!(&mut hex, " ({} bytes, binary)", bytes.len());
    hex
}
