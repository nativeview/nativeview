//! Shared share-payload validation policy and contract rules.
//!
//! Every share ingress passes through [`ShareRules`] (`contract = "crate::ShareRules"`),
//! guaranteeing identical bounds, URL scheme allowlisting (`http://`, `https://`, `mailto:`),
//! and control-character/NUL rejection across Rust, Apple, Linux, Windows, Android, Web, and Dart.

use std::cell::Cell;

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::NvModStatus;

use crate::spec::{ShareContract, SharePayload, ShareResult};

nativeview_abi::nv_policy! {
    /// Shared share-payload limits consumed by all host leaves (`nativeview_share::contract`).
    pub policy SHARE_POLICY = "share" in PolicyHome::Module("share"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/share/cxx/include/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/share/web/js/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/share/android/src/main/java/io/github/nativeview/share/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/share/dart/lib/src/",
        },
    ];
    /// Maximum UTF-8 byte length of an optional share chooser title (`title`).
    pub const MAX_SHARE_TITLE_BYTES: usize = 256;
    /// Maximum UTF-8 byte length of an optional share subject (`subject`).
    pub const MAX_SHARE_SUBJECT_BYTES: usize = 256;
    /// Maximum UTF-8 byte length of optional share body text (`text`).
    pub const MAX_SHARE_TEXT_BYTES: usize = 32_768;
    /// Maximum UTF-8 byte length of an optional share URL (`url`).
    pub const MAX_SHARE_URL_BYTES: usize = 8_192;
    /// Maximum number of file entries per share payload (`file_paths`).
    pub const MAX_SHARE_FILE_PATHS: usize = 16;
    /// Maximum UTF-8 length of an in-memory attachment's single filename component.
    pub const MAX_SHARE_FILE_NAME_BYTES: usize = 255;
    /// Maximum UTF-8 byte length of a single entry in `file_paths`.
    pub const MAX_SHARE_FILE_PATH_BYTES: usize = 4_096;
    /// Maximum UTF-8 byte length of an optional returned `activity_type`.
    pub const MAX_SHARE_ACTIVITY_TYPE_BYTES: usize = 256;
}

#[inline]
const fn is_ascii_control(b: u8) -> bool {
    b < 0x20 || b == 0x7F
}

#[inline]
const fn is_text_disallowed_control(b: u8) -> bool {
    (b < 0x20 && b != b'\n' && b != b'\r' && b != b'\t') || b == 0x7F
}

use nativeview_abi::codec::is_unicode_disallowed_control_or_bidi;

#[inline]
fn has_visible_content(s: &str) -> bool {
    if s.is_ascii() {
        return s.bytes().any(|b| !is_ascii_control(b) && b != b' ');
    }
    s.chars().any(|ch| {
        !ch.is_control() && !ch.is_whitespace() && !is_unicode_disallowed_control_or_bidi(ch)
    })
}

#[inline]
fn validate_single_line_field(value: &str, max_bytes: usize) -> Result<(), NvModStatus> {
    if value.len() > max_bytes {
        return Err(NvModStatus::InvalidArg);
    }
    if value.is_ascii() {
        if value.bytes().any(is_ascii_control) {
            return Err(NvModStatus::InvalidArg);
        }
        return Ok(());
    }
    if value.chars().any(|ch| {
        (ch.is_ascii() && is_ascii_control(ch as u8)) || is_unicode_disallowed_control_or_bidi(ch)
    }) {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

#[inline]
fn validate_multiline_text(value: &str, max_bytes: usize) -> Result<(), NvModStatus> {
    if value.len() > max_bytes {
        return Err(NvModStatus::InvalidArg);
    }
    if value.is_ascii() {
        if value.bytes().any(is_text_disallowed_control) {
            return Err(NvModStatus::InvalidArg);
        }
        return Ok(());
    }
    if value.chars().any(|ch| {
        (ch.is_ascii() && is_text_disallowed_control(ch as u8))
            || is_unicode_disallowed_control_or_bidi(ch)
    }) {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates a share URL with zero heap allocation on both valid and error paths.
///
/// Only `http://`, `https://`, and `mailto:` schemes (ASCII case-insensitive) with non-empty
/// remainder are allowed. Rejects `javascript:`, `data:`, `file:`, embedded whitespace, control
/// characters, Bidi overrides, and URLs longer than [`MAX_SHARE_URL_BYTES`].
#[inline]
pub fn validate_share_url(url: &str) -> Result<&str, NvModStatus> {
    if url.is_empty() || url.len() > MAX_SHARE_URL_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    if url.is_ascii() {
        if url.bytes().any(|b| b <= 0x20 || b == 0x7F) {
            return Err(NvModStatus::InvalidArg);
        }
    } else if url.chars().any(|ch| {
        (ch.is_ascii() && ((ch as u8) <= 0x20 || (ch as u8) == 0x7F))
            || ch.is_whitespace()
            || is_unicode_disallowed_control_or_bidi(ch)
    }) {
        return Err(NvModStatus::InvalidArg);
    }

    let bytes = url.as_bytes();
    let has_allowed_scheme = (bytes.len() > 8
        && bytes[..8].eq_ignore_ascii_case(b"https://")
        && !matches!(bytes[8], b'/' | b'?' | b'#'))
        || (bytes.len() > 7
            && bytes[..7].eq_ignore_ascii_case(b"http://")
            && !matches!(bytes[7], b'/' | b'?' | b'#'))
        || (bytes.len() > 7 && bytes[..7].eq_ignore_ascii_case(b"mailto:"));
    if !has_allowed_scheme {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(url)
}

/// Validates a single share file path or URI entry with zero heap allocation.
///
/// Requires `1..=MAX_SHARE_FILE_PATH_BYTES` UTF-8 bytes and rejects NUL, ASCII control characters,
/// and Unicode C1/Bidi controls.
#[inline]
pub fn validate_share_file_path(path: &str) -> Result<&str, NvModStatus> {
    if path.is_empty() || path.len() > MAX_SHARE_FILE_PATH_BYTES || !has_visible_content(path) {
        return Err(NvModStatus::InvalidArg);
    }
    validate_single_line_field(path, MAX_SHARE_FILE_PATH_BYTES)?;
    Ok(path)
}

fn valid_mime_token(token: &str) -> bool {
    (1..=127).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
}

fn validate_attachment(file: &crate::ShareFile) -> Result<(), NvModStatus> {
    let name = &file.name;
    validate_single_line_field(name, MAX_SHARE_FILE_NAME_BYTES)?;
    let stem = name.split('.').next().unwrap_or_default().trim_end_matches(' ');
    let reserved = matches!(stem.get(..3), Some(head) if {
        let tail = stem.get(3..).unwrap_or_default();
        if tail.is_empty() {
            ["con", "prn", "aux", "nul"]
                .iter()
                .any(|s| head.eq_ignore_ascii_case(s))
        } else {
            (head.eq_ignore_ascii_case("com") || head.eq_ignore_ascii_case("lpt"))
                && (matches!(tail.as_bytes(), [b'0'..=b'9']) || matches!(tail, "¹" | "²" | "³"))
        }
    });
    if reserved
        || !has_visible_content(name)
        || name.ends_with(['.', ' '])
        || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        || !file
            .mime_type
            .split_once('/')
            .is_some_and(|(a, b)| valid_mime_token(a) && valid_mime_token(b))
    {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates a [`SharePayload`] without heap allocation on either the valid or error path.
///
/// Enforces:
/// - At least one visible message, URL, local file or in-memory attachment.
/// - `title` / `subject` bounded by [`MAX_SHARE_TITLE_BYTES`] / [`MAX_SHARE_SUBJECT_BYTES`] with
///   no NUL or control/Bidi characters.
/// - `text` bounded by [`MAX_SHARE_TEXT_BYTES`] with no NUL or disallowed control characters.
/// - `url` validated via [`validate_share_url`] (`http://`, `https://`, or `mailto:` only).
/// - `file_paths` bounded by [`MAX_SHARE_FILE_PATHS`] entries, each validated via
///   [`validate_share_file_path`].
#[inline]
pub fn validate_share_payload(payload: &SharePayload) -> Result<(), NvModStatus> {
    if let Some(title) = payload.title.as_deref() {
        validate_single_line_field(title, MAX_SHARE_TITLE_BYTES)?;
    }
    if let Some(subject) = payload.subject.as_deref() {
        validate_single_line_field(subject, MAX_SHARE_SUBJECT_BYTES)?;
    }

    let has_text = if let Some(text) = payload.text.as_deref() {
        validate_multiline_text(text, MAX_SHARE_TEXT_BYTES)?;
        has_visible_content(text)
    } else {
        false
    };

    let has_url = if let Some(url) = payload.url.as_deref() {
        validate_share_url(url)?;
        true
    } else {
        false
    };

    if let Some(file) = &payload.attachment {
        validate_attachment(file)?;
    }
    if payload.file_paths.len() + usize::from(payload.attachment.is_some()) > MAX_SHARE_FILE_PATHS {
        return Err(NvModStatus::InvalidArg);
    }
    for path in &payload.file_paths {
        validate_share_file_path(path)?;
    }
    let has_files = !payload.file_paths.is_empty() || payload.attachment.is_some();

    if !has_text && !has_url && !has_files {
        return Err(NvModStatus::InvalidArg);
    }

    Ok(())
}

thread_local! {
    static IN_CONTRACT_SCOPE: Cell<bool> = const { Cell::new(false) };
}

struct ContractScopeGuard(bool);

impl ContractScopeGuard {
    #[inline]
    fn enter() -> Self {
        let prev = IN_CONTRACT_SCOPE.with(|flag| flag.replace(true));
        Self(prev)
    }
}

impl Drop for ContractScopeGuard {
    #[inline]
    fn drop(&mut self) {
        IN_CONTRACT_SCOPE.with(|flag| flag.set(self.0));
    }
}

/// Returns `true` when executing inside a [`ShareRules`] contract hook on this thread, allowing
/// backend implementations to skip redundant second-pass validation.
#[inline]
pub fn is_in_share_contract_scope() -> bool {
    IN_CONTRACT_SCOPE.with(Cell::get)
}

/// Validates `payload` unless the current thread is already inside [`ShareRules::share`].
#[inline]
pub fn validate_share_payload_if_unchecked(payload: &SharePayload) -> Result<(), NvModStatus> {
    if is_in_share_contract_scope() {
        Ok(())
    } else {
        validate_share_payload(payload)
    }
}

/// Spec contract (`contract = "crate::ShareRules"`): enforces single-source payload validation
/// before every `share` call across all platform leaves and in-process callers.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShareRules;

type Done = Box<dyn FnOnce(Result<ShareResult, NvModStatus>) + Send>;

impl ShareContract for ShareRules {
    #[inline]
    fn share(
        payload: SharePayload,
        on_done: Done,
        next: impl FnOnce(SharePayload, Done) -> Option<u64>,
    ) -> Option<u64> {
        match validate_share_payload_if_unchecked(&payload) {
            Ok(()) => {
                let _guard = ContractScopeGuard::enter();
                next(payload, on_done)
            }
            Err(status) => {
                on_done(Err(status));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_rs_bootstrap_policy_matches_share_policy() {
        let build_rs = include_str!("../build.rs");
        for (name, val) in [
            ("NV_MAX_SHARE_TITLE_BYTES", MAX_SHARE_TITLE_BYTES),
            ("NV_MAX_SHARE_SUBJECT_BYTES", MAX_SHARE_SUBJECT_BYTES),
            ("NV_MAX_SHARE_TEXT_BYTES", MAX_SHARE_TEXT_BYTES),
            ("NV_MAX_SHARE_URL_BYTES", MAX_SHARE_URL_BYTES),
            ("NV_MAX_SHARE_FILE_PATHS", MAX_SHARE_FILE_PATHS),
            ("NV_MAX_SHARE_FILE_NAME_BYTES", MAX_SHARE_FILE_NAME_BYTES),
            ("NV_MAX_SHARE_FILE_PATH_BYTES", MAX_SHARE_FILE_PATH_BYTES),
            ("NV_MAX_SHARE_ACTIVITY_TYPE_BYTES", MAX_SHARE_ACTIVITY_TYPE_BYTES),
        ] {
            let expected = format!("#define {name} {val}u");
            assert!(
                build_rs.contains(&expected),
                "build.rs bootstrap header drifted: missing `{expected}`"
            );
        }
    }
}
