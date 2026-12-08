//! Shared clipboard text contract enforced across all backends and host leaves.
//!
//! - **Write validation** ([`validate_clipboard_text`]): UTF-8 text is accepted for any length
//!   (including empty `""` and >256 KiB payloads), except embedded NUL bytes (`'\0'`), which are
//!   rejected with [`ServiceError::InvalidArg`](nativeview_host_services::ServiceError::InvalidArg) (`NV_MOD_INVALID_ARG`) so C-string / Win32
//!   `CF_UNICODETEXT` / GTK4 / Apple / Android / Web leaves share identical semantics without
//!   silent truncation.
//! - **Presence semantics** ([`has_non_empty_text`]): `has_text` reports `true` only for
//!   non-empty text (`Some(s)` with `!s.is_empty()`), except on mobile OSes (iOS 16+, Android 12+)
//!   where inspecting clipboard contents would trigger a system paste privacy prompt and the OS
//!   metadata check (`hasStrings` / `primaryClipDescription`) is used instead.

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::NvModStatus;
use nativeview_host_services::ServiceError;

use crate::spec::{ClipboardContract, ClipboardFormat, RichClipboardPayload};

nativeview_abi::nv_policy! {
    /// Clipboard binary image and file-list payload caps (`nativeview_clipboard::contract`).
    pub policy CLIPBOARD_POLICY = "clipboard" in PolicyHome::Module("clipboard"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/clipboard/cxx/include/",
        },
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/clipboard/apple/Sources/NativeViewClipboardAppleCore/",
        },
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/clipboard/windows/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/clipboard/apple/Sources/NativeViewClipboardApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/clipboard/flutter/darwin/Classes/",
        },
        PolicyConsumer {
            lang: PolicyLang::Kotlin,
            path: "packages/modules/clipboard/android/src/main/kotlin/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/clipboard/web/js/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/clipboard/dart/lib/",
        },
    ];
    /// Standard 8-byte PNG file signature (`\x89PNG\r\n\x1a\n`).
    pub const CLIPBOARD_PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    /// Maximum PNG image clipboard payload size in bytes (64 MiB).
    pub const CLIPBOARD_MAX_IMAGE_PNG_BYTES: usize = 64 * 1024 * 1024;
    /// Maximum number of file entries accepted in a single clipboard file list.
    pub const CLIPBOARD_MAX_FILE_LIST_COUNT: usize = 4_096;
}

/// Standard 8-byte PNG file signature (`\x89PNG\r\n\x1a\n`).
pub const PNG_SIGNATURE: [u8; 8] = CLIPBOARD_PNG_SIGNATURE;

/// Maximum PNG image clipboard payload size in bytes (64 MiB).
pub const MAX_IMAGE_PNG_BYTES: usize = CLIPBOARD_MAX_IMAGE_PNG_BYTES;

/// Maximum number of file entries accepted in a single clipboard file list.
pub const MAX_FILE_LIST_COUNT: usize = CLIPBOARD_MAX_FILE_LIST_COUNT;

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

    #[inline]
    fn write_rich(
        payload: RichClipboardPayload,
        mut next: impl FnMut(RichClipboardPayload) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        validate_rich_payload(&payload)?;
        next(payload)
    }

    #[inline]
    fn write_rich_async(
        payload: RichClipboardPayload,
        on_done: Done,
        next: impl FnOnce(RichClipboardPayload, Done) -> Option<u64>,
    ) -> Option<u64> {
        match validate_rich_payload(&payload) {
            Ok(()) => next(payload, on_done),
            Err(e) => {
                on_done(Err(e.into()));
                None
            }
        }
    }

    #[inline]
    fn write_image_png(
        png: &[u8],
        mut next: impl FnMut(&[u8]) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        next(validate_clipboard_png(png)?)
    }

    #[inline]
    fn write_image_png_async(
        png: &[u8],
        on_done: Done,
        next: impl FnOnce(&[u8], Done) -> Option<u64>,
    ) -> Option<u64> {
        match validate_clipboard_png(png) {
            Ok(png) => next(png, on_done),
            Err(e) => {
                on_done(Err(e.into()));
                None
            }
        }
    }

    #[inline]
    fn write_files(
        paths: Vec<String>,
        mut next: impl FnMut(Vec<String>) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        validate_clipboard_files(&paths)?;
        next(paths)
    }

    #[inline]
    fn write_files_async(
        paths: Vec<String>,
        on_done: Done,
        next: impl FnOnce(Vec<String>, Done) -> Option<u64>,
    ) -> Option<u64> {
        match validate_clipboard_files(&paths) {
            Ok(_) => next(paths, on_done),
            Err(e) => {
                on_done(Err(e.into()));
                None
            }
        }
    }
}

/// Validates PNG image bytes before writing to an OS or shadow clipboard.
///
/// Requires the standard 8-byte PNG signature (`\x89PNG\r\n\x1a\n`) and enforces
/// [`MAX_IMAGE_PNG_BYTES`]. Zero-allocation on the valid fast path.
#[inline]
pub fn validate_clipboard_png(png: &[u8]) -> Result<&[u8], ServiceError> {
    if png.len() < PNG_SIGNATURE.len() || !png.starts_with(&PNG_SIGNATURE) {
        return Err(ServiceError::InvalidArg(
            "clipboard PNG image must start with the 8-byte PNG signature".to_owned(),
        ));
    }
    if png.len() > MAX_IMAGE_PNG_BYTES {
        return Err(ServiceError::InvalidArg(
            "clipboard PNG image exceeds maximum allowed byte size".to_owned(),
        ));
    }
    Ok(png)
}

/// Validates a file-path / `file://` URI list before writing to an OS or shadow clipboard.
///
/// Requires a non-empty list with at most [`MAX_FILE_LIST_COUNT`] entries, each non-empty and
/// containing zero embedded NUL bytes. Zero-allocation on the valid fast path.
#[inline]
pub fn validate_clipboard_files(paths: &[String]) -> Result<&[String], ServiceError> {
    if paths.is_empty() {
        return Err(ServiceError::InvalidArg(
            "clipboard file list must not be empty".to_owned(),
        ));
    }
    if paths.len() > MAX_FILE_LIST_COUNT {
        return Err(ServiceError::InvalidArg(
            "clipboard file list exceeds maximum entry count".to_owned(),
        ));
    }
    for path in paths {
        if path.is_empty() {
            return Err(ServiceError::InvalidArg(
                "clipboard file path must not be empty".to_owned(),
            ));
        }
        if path.as_bytes().contains(&0) {
            return Err(ServiceError::InvalidArg(
                "clipboard file path must not contain NUL bytes".to_owned(),
            ));
        }
    }
    Ok(paths)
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

/// Validates a multi-format [`RichClipboardPayload`] before writing to an OS or shadow clipboard.
///
/// Requires at least one representation (`plain_text`, `html`, or `rtf`) to be `Some`, and rejects
/// embedded NUL bytes in every supplied representation.
#[inline]
pub fn validate_rich_payload(payload: &RichClipboardPayload) -> Result<(), ServiceError> {
    if payload.plain_text.is_none() && payload.html.is_none() && payload.rtf.is_none() {
        return Err(ServiceError::InvalidArg(
            "rich clipboard payload must contain at least one representation".to_owned(),
        ));
    }
    if let Some(plain) = payload.plain_text.as_deref() {
        validate_clipboard_text(plain)?;
    }
    if let Some(html) = payload.html.as_deref() {
        validate_clipboard_text(html)?;
    }
    if let Some(rtf) = payload.rtf.as_deref() {
        validate_clipboard_text(rtf)?;
    }
    Ok(())
}

/// Evaluates whether an optional clipboard string represents non-empty text.
#[inline]
pub const fn has_non_empty_text(text: Option<&str>) -> bool {
    match text {
        Some(s) => !s.is_empty(),
        None => false,
    }
}

/// Evaluates whether a [`RichClipboardPayload`] currently provides the requested [`ClipboardFormat`].
#[inline]
pub fn payload_has_format(payload: Option<&RichClipboardPayload>, format: ClipboardFormat) -> bool {
    let Some(p) = payload else {
        return false;
    };
    match format {
        ClipboardFormat::PlainText => has_non_empty_text(p.plain_text.as_deref()),
        ClipboardFormat::Html => p.html.as_deref().is_some_and(|s| !s.is_empty()),
        ClipboardFormat::Rtf => p.rtf.as_deref().is_some_and(|s| !s.is_empty()),
        ClipboardFormat::ImagePng | ClipboardFormat::FileList => false,
    }
}

/// Conformance test vector for [`validate_clipboard_text`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextValidationVector {
    /// Candidate clipboard text input.
    pub input: String,
    /// Whether [`validate_clipboard_text`] must accept `input`.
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

    #[test]
    fn png_and_file_list_validation_rules() {
        let mut valid_png = PNG_SIGNATURE.to_vec();
        valid_png.extend_from_slice(&[0u8; 16]);
        assert!(validate_clipboard_png(&valid_png).is_ok());
        assert!(matches!(validate_clipboard_png(&[]), Err(ServiceError::InvalidArg(_))));
        assert!(matches!(
            validate_clipboard_png(b"\x89PNG\r\n\x1a"),
            Err(ServiceError::InvalidArg(_))
        ));
        assert!(matches!(
            validate_clipboard_png(b"GIF89a\x00\x00\x01\x00"),
            Err(ServiceError::InvalidArg(_))
        ));

        let files = vec!["/tmp/a.png".to_owned(), "file:///tmp/b%20c.txt".to_owned()];
        assert!(validate_clipboard_files(&files).is_ok());
        assert!(matches!(validate_clipboard_files(&[]), Err(ServiceError::InvalidArg(_))));
        assert!(matches!(
            validate_clipboard_files(&[String::new()]),
            Err(ServiceError::InvalidArg(_))
        ));
        assert!(matches!(
            validate_clipboard_files(&["/tmp/bad\0path".to_owned()]),
            Err(ServiceError::InvalidArg(_))
        ));
        let too_many: Vec<String> = (0..=MAX_FILE_LIST_COUNT)
            .map(|i| format!("/tmp/f{i}"))
            .collect();
        assert!(matches!(
            validate_clipboard_files(&too_many),
            Err(ServiceError::InvalidArg(_))
        ));
    }

    #[test]
    fn build_rs_bootstrap_policy_matches_clipboard_policy() {
        let build_rs = include_str!("../build.rs");
        let expected_sig_count = format!(
            "#define NV_CLIPBOARD_PNG_SIGNATURE_COUNT {}u",
            CLIPBOARD_PNG_SIGNATURE.len()
        );
        let sig_csv = CLIPBOARD_PNG_SIGNATURE
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let expected_sig = format!(
            "static const uint8_t NV_CLIPBOARD_PNG_SIGNATURE[NV_CLIPBOARD_PNG_SIGNATURE_COUNT] = {{{sig_csv}}};"
        );
        let expected_max_png = format!(
            "#define NV_CLIPBOARD_MAX_IMAGE_PNG_BYTES {}u",
            CLIPBOARD_MAX_IMAGE_PNG_BYTES
        );
        let expected_max_files = format!(
            "#define NV_CLIPBOARD_MAX_FILE_LIST_COUNT {}u",
            CLIPBOARD_MAX_FILE_LIST_COUNT
        );
        assert!(
            build_rs.contains(&expected_sig_count),
            "build.rs bootstrap header drifted: missing `{expected_sig_count}`"
        );
        assert!(
            build_rs.contains(&expected_sig),
            "build.rs bootstrap header drifted: missing `{expected_sig}`"
        );
        assert!(
            build_rs.contains(&expected_max_png),
            "build.rs bootstrap header drifted: missing `{expected_max_png}`"
        );
        assert!(
            build_rs.contains(&expected_max_files),
            "build.rs bootstrap header drifted: missing `{expected_max_files}`"
        );
    }
}
