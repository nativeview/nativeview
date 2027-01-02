//! Single-source WebView URL safety and script-message payload policy (`nativeview-webview`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::NvModStatus;

nativeview_abi::nv_policy! {
    /// WebView URL and bridge-message size caps (`nativeview_webview::policy`).
    pub policy WEBVIEW_POLICY = "webview" in PolicyHome::Module("webview"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/webview/cxx/include/",
        },
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/webview/apple/Sources/NativeViewWebViewAppleCore/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/webview/flutter/darwin/Classes/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/webview/web/js/",
        },
        PolicyConsumer {
            lang: PolicyLang::Kotlin,
            path: "packages/modules/webview/android/src/main/kotlin/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/webview/dart/lib/",
        },
    ];
    /// Maximum accepted WebView URL byte length (after trimming optional leading ASCII spaces).
    pub const WEBVIEW_MAX_URL_BYTES: usize = 8 * 1024;
    /// Maximum accepted UTF-8 byte length for inbound/outbound WebView script messages (256 KiB).
    pub const WEBVIEW_MAX_MESSAGE_BYTES: usize = 256 * 1024;
    /// Maximum accepted ASCII byte length for `WebViewConfig::data_partition`.
    pub const WEBVIEW_MAX_DATA_PARTITION_BYTES: usize = 128;
}

nativeview_abi::nv_policy! {
    /// Caps for what an `<iframe>` tells of the height of its page. Only the web has such frames: the other hosts read
    /// the size from the OS web view.
    pub policy WEBVIEW_EMBED_POLICY = "webview-embed" in PolicyHome::Module("webview"), consumers [
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/webview/web/js/",
        },
    ];
    /// Maximum accepted measured iframe content height in CSS pixels (32,768 px).
    pub const WEBVIEW_MAX_CONTENT_HEIGHT_PX: usize = 32_768;
    /// Maximum accepted UTF-8 byte length of a `nv:webview:height` postMessage JSON envelope.
    pub const WEBVIEW_MAX_CONTENT_HEIGHT_MSG_BYTES: usize = 256;
}

/// Alias for [`WEBVIEW_MAX_URL_BYTES`] for ergonomic Rust callers.
pub const MAX_URL_BYTES: usize = WEBVIEW_MAX_URL_BYTES;

/// Alias for [`WEBVIEW_MAX_MESSAGE_BYTES`] for ergonomic Rust callers.
pub const MAX_MESSAGE_BYTES: usize = WEBVIEW_MAX_MESSAGE_BYTES;

/// Alias for [`WEBVIEW_MAX_DATA_PARTITION_BYTES`] for ergonomic Rust callers.
pub const MAX_DATA_PARTITION_BYTES: usize = WEBVIEW_MAX_DATA_PARTITION_BYTES;

/// Alias for [`WEBVIEW_MAX_CONTENT_HEIGHT_PX`] for ergonomic Rust callers.
pub const MAX_CONTENT_HEIGHT_PX: usize = WEBVIEW_MAX_CONTENT_HEIGHT_PX;

/// Alias for [`WEBVIEW_MAX_CONTENT_HEIGHT_MSG_BYTES`] for ergonomic Rust callers.
pub const MAX_CONTENT_HEIGHT_MSG_BYTES: usize = WEBVIEW_MAX_CONTENT_HEIGHT_MSG_BYTES;

use nativeview_abi::starts_with_ignore_ascii_case;

#[inline]
fn has_valid_authority(rest: &str) -> bool {
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    !auth.is_empty() && !auth.as_bytes().contains(&b' ')
}

/// Validates `url` against the NV WebView navigation allowlist and returns the trimmed URL slice.
///
/// Rules:
/// - Rejects raw inputs exceeding [`MAX_URL_BYTES`] before trimming leading ASCII spaces.
/// - Trims optional leading ASCII spaces (`' '`, `0x20`) only (never tabs, newlines, or trailing spaces).
/// - Rejects empty/whitespace-only strings and every ASCII control byte (`< 0x20` or `0x7F`).
/// - Allows only case-insensitive `https://<authority>`, `http://<authority>` (non-empty,
///   space-free authority), or exact `about:blank`.
/// - Rejects `javascript:`, `data:`, `file:`, `vbscript:`, protocol-relative `//`, and all other schemes.
#[must_use]
#[inline]
pub fn validate_webview_url(url: &str) -> Option<&str> {
    if url.len() > MAX_URL_BYTES {
        return None;
    }
    let trimmed = url.trim_start_matches(' ');
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return None;
    }
    if trimmed.starts_with("//") {
        return None;
    }
    if starts_with_ignore_ascii_case(trimmed, "https://") {
        return has_valid_authority(&trimmed["https://".len()..]).then_some(trimmed);
    }
    if starts_with_ignore_ascii_case(trimmed, "http://") {
        return has_valid_authority(&trimmed["http://".len()..]).then_some(trimmed);
    }
    if trimmed.eq_ignore_ascii_case("about:blank") {
        return Some(trimmed);
    }
    None
}

/// Convenience boolean predicate over [`validate_webview_url`].
#[must_use]
#[inline]
pub fn is_safe_webview_url(url: &str) -> bool {
    validate_webview_url(url).is_some()
}

/// Validates an outbound or inbound WebView script message against [`MAX_MESSAGE_BYTES`].
#[inline]
pub fn validate_message_body(body: &str) -> Result<&str, NvModStatus> {
    if body.len() > MAX_MESSAGE_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(body)
}

/// Bounds an inbound page script message to at most [`MAX_MESSAGE_BYTES`] on a valid UTF-8 boundary.
#[must_use]
#[inline]
pub fn clamp_message_body(body: &str) -> &str {
    if body.len() <= MAX_MESSAGE_BYTES {
        return body;
    }
    let mut end = MAX_MESSAGE_BYTES;
    while end > 0 && !body.is_char_boundary(end) {
        end -= 1;
    }
    &body[..end]
}

/// Validates a `WebViewConfig::data_partition` identifier and returns it on success.
///
/// Rules:
/// - Length must be `1..=MAX_DATA_PARTITION_BYTES` (`1..=128`).
/// - Every byte must be ASCII `[A-Za-z0-9._-]` (rejects path separators, whitespace, controls,
///   and non-ASCII bytes).
/// - Must not be `"."` and must not contain `".."` anywhere.
#[must_use]
#[inline]
pub fn validate_data_partition(partition: &str) -> Option<&str> {
    let bytes = partition.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_DATA_PARTITION_BYTES {
        return None;
    }
    if bytes == b"." {
        return None;
    }
    let mut prev_dot = false;
    for &b in bytes {
        if !(b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
            return None;
        }
        if b == b'.' {
            if prev_dot {
                return None;
            }
            prev_dot = true;
        } else {
            prev_dot = false;
        }
    }
    Some(partition)
}

/// Convenience boolean predicate over [`validate_data_partition`].
#[must_use]
#[inline]
pub fn is_valid_data_partition(partition: &str) -> bool {
    validate_data_partition(partition).is_some()
}
