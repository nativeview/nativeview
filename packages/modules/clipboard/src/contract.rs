//! Shared clipboard text contract enforced across all backends and host leaves.
//!
//! - **Write validation** ([`validate_clipboard_text`]): UTF-8 text is accepted for any length
//!   (including empty `""` and >256 KiB payloads), except embedded NUL bytes (`'\0'`), which are
//!   rejected with [`ServiceError::InvalidArg`] (`NV_MOD_INVALID_ARG`) so C-string / Win32
//!   `CF_UNICODETEXT` / GTK4 / Apple / Android / Web leaves share identical semantics without
//!   silent truncation.
//! - **Presence semantics** ([`has_non_empty_text`]): `has_text` reports `true` only for
//!   non-empty text (`Some(s)` with `!s.is_empty()`), except on mobile OSes (iOS 16+, Android 12+)
//!   where inspecting clipboard contents would trigger a system paste privacy prompt and the OS
//!   metadata check (`hasStrings` / `primaryClipDescription`) is used instead.

use nativeview_abi::NvModStatus;
use nativeview_host_services::ServiceError;

use crate::spec::ClipboardContract;

/// Clipboard's spec contract (`contract = "crate::ClipboardRules"`): every write is validated once,
/// in Rust, for every platform leaf and every in-process caller.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClipboardRules;

type Done = Box<dyn FnOnce(Result<(), NvModStatus>) + Send>;

impl ClipboardContract for ClipboardRules {
    #[inline]
    fn write_text(text: &str, mut next: impl FnMut(&str) -> Result<(), NvModStatus>) -> Result<(), NvModStatus> {
        next(validate_clipboard_text(text)?)
    }

    #[inline]
    fn write_text_async(text: &str, on_done: Done, next: impl FnOnce(&str, Done) -> Option<u64>) -> Option<u64> {
        match validate_clipboard_text(text) {
            Ok(text) => next(text, on_done),
            Err(e) => {
                on_done(Err(e.into()));
                None
            }
        }
    }
}

/// Validates plain-text clipboard input before writing to an OS or shadow clipboard.
///
/// Zero-allocation on the valid fast path.
#[inline]
pub fn validate_clipboard_text(text: &str) -> Result<&str, ServiceError> {
    if text.as_bytes().contains(&0) {
        return Err(ServiceError::InvalidArg(
            "clipboard text must not contain NUL bytes".to_owned(),
        ));
    }
    Ok(text)
}

/// Evaluates whether an optional clipboard string represents non-empty text.
#[inline]
pub const fn has_non_empty_text(text: Option<&str>) -> bool {
    match text {
        Some(s) => !s.is_empty(),
        None => false,
    }
}

/// Conformance test vector for [`validate_clipboard_text`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextValidationVector {
    pub input: String,
    pub accepted: bool,
}

/// Conformance vectors covering ASCII, empty string, multi-byte UTF-8, BOM, large payloads,
/// and embedded NUL rejection.
pub fn text_validation_vectors() -> Vec<TextValidationVector> {
    vec![
        TextValidationVector { input: String::new(), accepted: true },
        TextValidationVector { input: "hello".to_owned(), accepted: true },
        TextValidationVector { input: "line1\nline2\r\n\tindented".to_owned(), accepted: true },
        TextValidationVector { input: "caf\u{e9}-\u{1F680}-\u{FEFF}-日本語".to_owned(), accepted: true },
        TextValidationVector { input: "X".repeat(20_480), accepted: true },
        TextValidationVector { input: "\0".to_owned(), accepted: false },
        TextValidationVector { input: "abc\0def".to_owned(), accepted: false },
        TextValidationVector { input: "\0leading".to_owned(), accepted: false },
        TextValidationVector { input: "trailing\0".to_owned(), accepted: false },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_validation_vectors_hold() {
        for v in text_validation_vectors() {
            assert_eq!(
                validate_clipboard_text(&v.input).is_ok(),
                v.accepted,
                "vector {:?}",
                v.input.get(..32)
            );
        }
    }

    #[test]
    fn has_non_empty_text_semantics() {
        assert!(!has_non_empty_text(None));
        assert!(!has_non_empty_text(Some("")));
        assert!(has_non_empty_text(Some(" ")));
        assert!(has_non_empty_text(Some("🚀")));
    }
}
