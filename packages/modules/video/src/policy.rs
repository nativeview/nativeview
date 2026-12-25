//! Single-source pure-Rust media URI and playback control validation policy for `nativeview-video`.
//!
//! Shared across [`crate::MemoryVideo`], `nativeview-video-web`, and native hosts via [`VIDEO_POLICY`].

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::NvModStatus;

nativeview_abi::nv_policy! {
    /// Video media URI and playback-rate bounds (`nativeview_video::policy`).
    pub policy VIDEO_POLICY = "video" in PolicyHome::Module("video"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/video/cxx/include/",
        },
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/video/apple/Sources/NativeViewVideoAppleCore/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/video/flutter/darwin/Classes/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/video/web/js/",
        },
        PolicyConsumer {
            lang: PolicyLang::Kotlin,
            path: "packages/modules/video/android/src/main/kotlin/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/video/dart/lib/",
        },
    ];
    /// Maximum accepted media URI byte length (before trimming optional leading ASCII spaces).
    pub const VIDEO_MAX_URI_BYTES: usize = 8 * 1024;
    /// Minimum finite playback speed multiplier in ten-thousandths (`625` = `0.0625x`).
    pub const VIDEO_MIN_PLAYBACK_RATE_TEN_THOUSANDTHS: u32 = 625;
    /// Maximum finite playback speed multiplier in ten-thousandths (`160000` = `16.0x`).
    pub const VIDEO_MAX_PLAYBACK_RATE_TEN_THOUSANDTHS: u32 = 160_000;
}

/// Alias for [`VIDEO_MAX_URI_BYTES`] for ergonomic Rust callers.
pub const MAX_MEDIA_URI_BYTES: usize = VIDEO_MAX_URI_BYTES;

/// Minimum finite playback speed multiplier allowed across all hosts (`0.0625x`).
pub const MIN_PLAYBACK_RATE: f32 = (VIDEO_MIN_PLAYBACK_RATE_TEN_THOUSANDTHS as f32) / 10_000.0;

/// Maximum finite playback speed multiplier allowed across all hosts (`16.0x`).
pub const MAX_PLAYBACK_RATE: f32 = (VIDEO_MAX_PLAYBACK_RATE_TEN_THOUSANDTHS as f32) / 10_000.0;

/// Target platform scheme policy for [`validate_media_uri`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaUriSchemePolicy {
    /// Native hosts (`https://`, `http://`, `file://`).
    Native,
    /// Web hosts (`https://`, `http://`, `file://`, `blob:`, and `/path` on the page's own origin).
    Web,
}

#[inline]
fn has_valid_authority(rest: &str) -> bool {
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    !auth.is_empty()
}

/// `/path` on the page's own origin; `//host` and `/\host` name another one.
#[inline]
fn is_root_relative(uri: &str) -> bool {
    matches!(uri.as_bytes(), [b'/', next, ..] if !matches!(next, b'/' | b'\\'))
}

/// Validates a media URI against NV's security policy, returning the trimmed slice on success.
///
/// Rules (enforced identically in Rust and Apple C Core):
/// - Rejects raw inputs exceeding [`MAX_MEDIA_URI_BYTES`] before trimming leading ASCII spaces.
/// - Strips leading ASCII space (`0x20`) characters only; rejects empty/blank inputs, any ASCII
///   C0 control byte (`< 0x20`), `0x7F` (DEL), or any unencoded ASCII space (`0x20`) inside the
///   trimmed URI (matching Apple `[NSURL URLWithString:]`).
/// - Allows case-insensitive `https://<authority>`, `http://<authority>` (non-empty authority),
///   `file://<path>` (non-empty path), plus `blob:<rest>` and root-relative `/<path>`
///   (the page's own origin) when `policy == MediaUriSchemePolicy::Web`.
/// - Rejects `javascript:`, `data:`, `about:`, protocol-relative `//` (and `/\`, which browsers read
///   the same way), and all other schemes.
#[inline]
pub fn validate_media_uri(uri: &str, policy: MediaUriSchemePolicy) -> Result<&str, NvModStatus> {
    if uri.is_empty() || uri.len() > MAX_MEDIA_URI_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    let trimmed = uri.trim_start_matches(' ');
    if trimmed.is_empty() {
        return Err(NvModStatus::InvalidArg);
    }
    if trimmed.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return Err(NvModStatus::InvalidArg);
    }
    if has_ascii_prefix_with_tail(trimmed, b"https://") {
        return has_valid_authority(&trimmed["https://".len()..])
            .then_some(trimmed)
            .ok_or(NvModStatus::InvalidArg);
    }
    if has_ascii_prefix_with_tail(trimmed, b"http://") {
        return has_valid_authority(&trimmed["http://".len()..])
            .then_some(trimmed)
            .ok_or(NvModStatus::InvalidArg);
    }
    if has_ascii_prefix_with_tail(trimmed, b"file://") {
        return Ok(trimmed);
    }
    if policy == MediaUriSchemePolicy::Web
        && (has_ascii_prefix_with_tail(trimmed, b"blob:") || is_root_relative(trimmed))
    {
        return Ok(trimmed);
    }
    Err(NvModStatus::InvalidArg)
}

/// Convenience boolean predicate for [`validate_media_uri`].
#[must_use]
#[inline]
pub fn is_safe_media_uri(uri: &str, policy: MediaUriSchemePolicy) -> bool {
    validate_media_uri(uri, policy).is_ok()
}

/// Validates and clamps linear output volume (`0.0..=1.0`), rejecting `NaN` and infinities.
#[inline]
pub fn validate_volume(volume: f32) -> Result<f32, NvModStatus> {
    if !volume.is_finite() {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(volume.clamp(0.0, 1.0))
}

/// Validates and clamps playback speed (`> 0.0`, finite) to [`MIN_PLAYBACK_RATE`]..=[`MAX_PLAYBACK_RATE`].
#[inline]
pub fn validate_playback_rate(rate: f32) -> Result<f32, NvModStatus> {
    if !rate.is_finite() || rate <= 0.0 {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(rate.clamp(MIN_PLAYBACK_RATE, MAX_PLAYBACK_RATE))
}

#[inline]
fn has_ascii_prefix_with_tail(s: &str, lower_prefix: &[u8]) -> bool {
    let b = s.as_bytes();
    if b.len() <= lower_prefix.len() {
        return false;
    }
    for (&actual, &expected) in b.iter().zip(lower_prefix.iter()) {
        if actual.to_ascii_lowercase() != expected {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_allowed_and_rejected_uris() {
        assert_eq!(
            validate_media_uri("https://example.com/v.mp4", MediaUriSchemePolicy::Native),
            Ok("https://example.com/v.mp4")
        );
        assert_eq!(
            validate_media_uri("  HTTPS://Example.COM/a.mp4", MediaUriSchemePolicy::Native),
            Ok("HTTPS://Example.COM/a.mp4")
        );
        assert_eq!(
            validate_media_uri("http://localhost:8080/a.mp4", MediaUriSchemePolicy::Native),
            Ok("http://localhost:8080/a.mp4")
        );
        assert_eq!(
            validate_media_uri("file:///tmp/demo.mp4", MediaUriSchemePolicy::Native),
            Ok("file:///tmp/demo.mp4")
        );
        assert_eq!(
            validate_media_uri("FILE:///tmp/demo.mp4", MediaUriSchemePolicy::Native),
            Ok("FILE:///tmp/demo.mp4")
        );

        // `blob:` is allowed on Web, rejected on Native.
        assert!(validate_media_uri("blob:https://example.com/123", MediaUriSchemePolicy::Web).is_ok());
        assert_eq!(
            validate_media_uri("blob:https://example.com/123", MediaUriSchemePolicy::Native),
            Err(NvModStatus::InvalidArg)
        );
        assert_eq!(
            validate_media_uri("blob:", MediaUriSchemePolicy::Web),
            Err(NvModStatus::InvalidArg)
        );

        let oversized = format!("https://example.com/{}", "a".repeat(MAX_MEDIA_URI_BYTES));
        assert_eq!(
            validate_media_uri(&oversized, MediaUriSchemePolicy::Native),
            Err(NvModStatus::InvalidArg)
        );
        assert_eq!(
            validate_media_uri(&oversized, MediaUriSchemePolicy::Web),
            Err(NvModStatus::InvalidArg)
        );

        for bad in [
            "",
            "   ",
            "https://",
            "https:///path-no-host.mp4",
            "https://?query-no-host",
            "https://#frag-no-host",
            "https://   ",
            "http://",
            "http:///no-host",
            "file://",
            "file:///tmp/my video.mp4",
            "https://example.com/v.mp4 ",
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "data:video/mp4;base64,AAAA",
            "about:blank",
            "//evil.example/v.mp4",
            "/\\evil.example/v.mp4",
            "/",
            "clips/v.mp4",
            "/clips/my video.mp4",
            "ht tps://example.com/v.mp4",
            "\thttps://example.com/v.mp4",
            "\nhttps://example.com/v.mp4",
            "https://example.com/v.mp4\r\n",
            "https://example.com/v.mp4\x01",
            "https://example.com/v.mp4\x7f",
            "https://a\0b.mp4",
        ] {
            assert_eq!(
                validate_media_uri(bad, MediaUriSchemePolicy::Native),
                Err(NvModStatus::InvalidArg),
                "native should reject {bad:?}"
            );
            assert_eq!(
                validate_media_uri(bad, MediaUriSchemePolicy::Web),
                Err(NvModStatus::InvalidArg),
                "web should reject {bad:?}"
            );
        }
    }

    #[test]
    fn a_path_on_the_own_origin_is_a_web_address_only() {
        for path in ["/clips/v.mp4", "/v.mp4?t=1#start", "  /clips/v.mp4"] {
            assert_eq!(validate_media_uri(path, MediaUriSchemePolicy::Web), Ok(path.trim_start()));
            assert_eq!(validate_media_uri(path, MediaUriSchemePolicy::Native), Err(NvModStatus::InvalidArg));
        }
    }

    #[test]
    fn validates_volume_and_playback_rate() {
        assert_eq!(validate_volume(0.5), Ok(0.5));
        assert_eq!(validate_volume(-1.0), Ok(0.0));
        assert_eq!(validate_volume(2.5), Ok(1.0));
        assert_eq!(validate_volume(f32::NAN), Err(NvModStatus::InvalidArg));
        assert_eq!(validate_volume(f32::INFINITY), Err(NvModStatus::InvalidArg));
        assert_eq!(validate_volume(f32::NEG_INFINITY), Err(NvModStatus::InvalidArg));

        assert_eq!(validate_playback_rate(1.0), Ok(1.0));
        assert_eq!(validate_playback_rate(0.01), Ok(MIN_PLAYBACK_RATE));
        assert_eq!(validate_playback_rate(32.0), Ok(MAX_PLAYBACK_RATE));
        assert_eq!(validate_playback_rate(0.0), Err(NvModStatus::InvalidArg));
        assert_eq!(validate_playback_rate(-1.0), Err(NvModStatus::InvalidArg));
        assert_eq!(validate_playback_rate(f32::NAN), Err(NvModStatus::InvalidArg));
        assert_eq!(validate_playback_rate(f32::INFINITY), Err(NvModStatus::InvalidArg));
    }
}
