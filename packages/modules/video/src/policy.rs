//! Single-source pure-Rust media URI and playback control validation policy for `nve-video`.
//!
//! Shared across [`crate::MemoryVideo`], `nve-video-web`, and native hosts.

use nve_host_services::ServiceError;

/// Minimum finite playback speed multiplier allowed across all hosts.
pub const MIN_PLAYBACK_RATE: f32 = 0.0625;
/// Maximum finite playback speed multiplier allowed across all hosts.
pub const MAX_PLAYBACK_RATE: f32 = 16.0;

/// Target platform scheme policy for [`validate_media_uri`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaUriSchemePolicy {
    /// Native hosts (`https://`, `http://`, `file://`).
    Native,
    /// Web hosts (`https://`, `http://`, `file://`, `blob:`).
    Web,
}

/// Validates a media URI against NVE's security policy, returning the trimmed slice on success.
///
/// Rules:
/// - Rejects empty or space-only inputs.
/// - Strips leading ASCII space (`0x20`) characters only; rejects any ASCII C0 control character
///   (`< 0x20`, including `\0`, `\t`, `\r`, `\n`) or `0x7F` (DEL) anywhere in the input.
/// - Allows case-insensitive `https://`, `http://`, and `file://` (with at least one character
///   after the scheme prefix), plus `blob:` when `policy == MediaUriSchemePolicy::Web`.
/// - Rejects `javascript:`, `data:`, `about:`, broken whitespace-split schemes, etc.
pub fn validate_media_uri(uri: &str, policy: MediaUriSchemePolicy) -> Result<&str, ServiceError> {
    if uri.is_empty() {
        return Err(ServiceError::InvalidArg("media URI must not be empty".to_owned()));
    }
    let bytes = uri.as_bytes();
    let mut off = 0usize;
    while off < bytes.len() && bytes[off] == b' ' {
        off += 1;
    }
    if off == bytes.len() {
        return Err(ServiceError::InvalidArg("media URI must not be blank".to_owned()));
    }
    for &b in &bytes[off..] {
        if b < 0x20 || b == 0x7F {
            return Err(ServiceError::InvalidArg(
                "media URI contains disallowed ASCII control character".to_owned(),
            ));
        }
    }
    let trimmed = &uri[off..];
    let allowed = has_ascii_prefix_with_tail(trimmed, b"https://")
        || has_ascii_prefix_with_tail(trimmed, b"http://")
        || has_ascii_prefix_with_tail(trimmed, b"file://")
        || (policy == MediaUriSchemePolicy::Web && has_ascii_prefix_with_tail(trimmed, b"blob:"));
    if allowed {
        Ok(trimmed)
    } else {
        Err(ServiceError::InvalidArg(
            "media URI scheme is not permitted".to_owned(),
        ))
    }
}

/// Convenience boolean predicate for [`validate_media_uri`].
#[must_use]
#[inline]
pub fn is_safe_media_uri(uri: &str, policy: MediaUriSchemePolicy) -> bool {
    validate_media_uri(uri, policy).is_ok()
}

/// Validates and clamps linear output volume (`0.0..=1.0`), rejecting `NaN` and infinities.
pub fn validate_volume(volume: f32) -> Result<f32, ServiceError> {
    if !volume.is_finite() {
        return Err(ServiceError::InvalidArg(
            "video volume must be finite".to_owned(),
        ));
    }
    Ok(volume.clamp(0.0, 1.0))
}

/// Validates and clamps playback speed (`> 0.0`, finite) to [`MIN_PLAYBACK_RATE`]..=[`MAX_PLAYBACK_RATE`].
pub fn validate_playback_rate(rate: f32) -> Result<f32, ServiceError> {
    if !rate.is_finite() || rate <= 0.0 {
        return Err(ServiceError::InvalidArg(
            "video playback rate must be finite and > 0".to_owned(),
        ));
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
            validate_media_uri("https://example.com/v.mp4", MediaUriSchemePolicy::Native).unwrap(),
            "https://example.com/v.mp4"
        );
        assert_eq!(
            validate_media_uri("  HTTPS://Example.COM/a.mp4", MediaUriSchemePolicy::Native)
                .unwrap(),
            "HTTPS://Example.COM/a.mp4"
        );
        assert_eq!(
            validate_media_uri("http://localhost:8080/a.mp4", MediaUriSchemePolicy::Native)
                .unwrap(),
            "http://localhost:8080/a.mp4"
        );
        assert_eq!(
            validate_media_uri("file:///tmp/demo.mp4", MediaUriSchemePolicy::Native).unwrap(),
            "file:///tmp/demo.mp4"
        );

        // `blob:` is allowed on Web, rejected on Native.
        assert!(validate_media_uri("blob:https://example.com/123", MediaUriSchemePolicy::Web).is_ok());
        assert!(validate_media_uri("blob:https://example.com/123", MediaUriSchemePolicy::Native).is_err());
        assert!(validate_media_uri("blob:", MediaUriSchemePolicy::Web).is_err());

        for bad in [
            "",
            "   ",
            "https://",
            "http://",
            "file://",
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "data:video/mp4;base64,AAAA",
            "about:blank",
            "ht tps://example.com/v.mp4",
            "\thttps://example.com/v.mp4",
            "\nhttps://example.com/v.mp4",
            "https://example.com/v.mp4\r\n",
            "https://example.com/v.mp4\x01",
            "https://example.com/v.mp4\x7f",
            "https://a\0b.mp4",
        ] {
            assert!(
                validate_media_uri(bad, MediaUriSchemePolicy::Native).is_err(),
                "native should reject {bad:?}"
            );
            assert!(
                validate_media_uri(bad, MediaUriSchemePolicy::Web).is_err(),
                "web should reject {bad:?}"
            );
        }
    }

    #[test]
    fn validates_volume_and_playback_rate() {
        assert_eq!(validate_volume(0.5).unwrap(), 0.5);
        assert_eq!(validate_volume(-1.0).unwrap(), 0.0);
        assert_eq!(validate_volume(2.5).unwrap(), 1.0);
        assert!(validate_volume(f32::NAN).is_err());
        assert!(validate_volume(f32::INFINITY).is_err());
        assert!(validate_volume(f32::NEG_INFINITY).is_err());

        assert_eq!(validate_playback_rate(1.0).unwrap(), 1.0);
        assert_eq!(validate_playback_rate(0.01).unwrap(), MIN_PLAYBACK_RATE);
        assert_eq!(validate_playback_rate(32.0).unwrap(), MAX_PLAYBACK_RATE);
        assert!(validate_playback_rate(0.0).is_err());
        assert!(validate_playback_rate(-1.0).is_err());
        assert!(validate_playback_rate(f32::NAN).is_err());
        assert!(validate_playback_rate(f32::INFINITY).is_err());
    }
}
