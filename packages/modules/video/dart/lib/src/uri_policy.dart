/// Single-source media URI, volume, and playback-rate validation policy for Dart/Flutter,
/// strictly matching `packages/modules/video/src/policy.rs` and generated [NvVideoPolicy].
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_video_policy.generated.dart';

/// Target platform scheme policy matching Rust `MediaUriSchemePolicy`.
enum NvMediaUriSchemePolicy {
  /// Native hosts (`https://`, `http://`, `file://`).
  native,

  /// Web hosts (`https://`, `http://`, `file://`, `blob:`).
  web,
}

/// Strict media URI, volume, and playback-rate policy consuming single-source [NvVideoPolicy].
abstract final class NvVideoUriPolicy {
  /// Maximum accepted raw UTF-8 byte length for a media URI before trimming leading spaces.
  static const int maxUriBytes = NvVideoPolicy.videoMaxUriBytes;

  /// Minimum finite playback speed multiplier (`0.0625x`).
  static const double minPlaybackRate =
      NvVideoPolicy.videoMinPlaybackRateTenThousandths / 10000.0;

  /// Maximum finite playback speed multiplier (`16.0x`).
  static const double maxPlaybackRate =
      NvVideoPolicy.videoMaxPlaybackRateTenThousandths / 10000.0;

  /// Validates [uri] against NV's media URI security policy, returning the trimmed URI
  /// (preserving original case) on success or throwing `DirectException(ModStatus.invalidArg)`.
  ///
  /// Rules:
  /// - Rejects empty strings, invalid UTF-8 (lone surrogates), or raw UTF-8 byte length
  ///   exceeding [maxUriBytes] before trimming leading ASCII spaces (`0x20`).
  /// - Strips leading ASCII spaces (`0x20`) only; rejects blank strings, any ASCII control byte
  ///   (`< 0x20` or `0x7F`), and any internal or trailing ASCII space (`0x20`).
  /// - Allows case-insensitive `https://<authority>`, `http://<authority>` (non-empty authority),
  ///   `file://<path>` (non-empty path), plus `blob:<rest>` when [policy] is
  ///   [NvMediaUriSchemePolicy.web].
  static String validateMediaUri(
    String uri, {
    NvMediaUriSchemePolicy policy = NvMediaUriSchemePolicy.native,
  }) {
    if (uri.isEmpty || uri.length > maxUriBytes) {
      _invalidArg('media URI must be non-empty and <= $maxUriBytes UTF-8 bytes');
    }
    final int rawUtf8Len;
    try {
      rawUtf8Len = utf8EncodedLength(uri);
    } on BinCodecException {
      _invalidArg('media URI contains invalid UTF-8');
    }
    if (rawUtf8Len > maxUriBytes) {
      _invalidArg('media URI exceeds maximum length of $maxUriBytes bytes');
    }

    var start = 0;
    while (start < uri.length && uri.codeUnitAt(start) == 0x20) {
      start++;
    }
    if (start >= uri.length) {
      _invalidArg('media URI must not be blank');
    }
    final trimmed = start == 0 ? uri : uri.substring(start);

    for (var i = 0; i < trimmed.length; i++) {
      final cu = trimmed.codeUnitAt(i);
      if (cu <= 0x20 || cu == 0x7F) {
        _invalidArg('media URI contains forbidden control or space character');
      }
    }

    if (_hasAsciiPrefixWithTail(trimmed, 'https://')) {
      if (!_hasValidAuthority(trimmed, 8)) {
        _invalidArg('https:// media URI requires a non-empty authority');
      }
      return trimmed;
    }
    if (_hasAsciiPrefixWithTail(trimmed, 'http://')) {
      if (!_hasValidAuthority(trimmed, 7)) {
        _invalidArg('http:// media URI requires a non-empty authority');
      }
      return trimmed;
    }
    if (_hasAsciiPrefixWithTail(trimmed, 'file://')) {
      return trimmed;
    }
    if (policy == NvMediaUriSchemePolicy.web && _hasAsciiPrefixWithTail(trimmed, 'blob:')) {
      return trimmed;
    }
    _invalidArg('media URI scheme is not allowed for policy $policy');
  }

  /// Convenience boolean predicate over [validateMediaUri].
  static bool isSafeMediaUri(
    String uri, {
    NvMediaUriSchemePolicy policy = NvMediaUriSchemePolicy.native,
  }) {
    try {
      validateMediaUri(uri, policy: policy);
      return true;
    } on DirectException {
      return false;
    }
  }

  /// Lowercases only the ASCII scheme prefix (before `:`) for OS decoders that require
  /// lowercase schemes (e.g. `FILE:///tmp/a.mp4` -> `file:///tmp/a.mp4`), preserving case of
  /// host, path, query, and fragment verbatim.
  static String normalizeSchemeForPlatform(String validatedUri) {
    final colon = validatedUri.indexOf(':');
    if (colon <= 0) return validatedUri;
    final scheme = validatedUri.substring(0, colon);
    final lower = scheme.toLowerCase();
    return lower == scheme ? validatedUri : '$lower${validatedUri.substring(colon)}';
  }

  /// Validates and clamps linear audio output volume (`0.0..=1.0`), rejecting `NaN` / infinities.
  static double validateVolume(double volume) {
    if (!volume.isFinite) {
      _invalidArg('volume must be finite');
    }
    return volume.clamp(0.0, 1.0);
  }

  /// Validates and clamps finite playback speed (`> 0.0`) to `[minPlaybackRate, maxPlaybackRate]`.
  static double validatePlaybackRate(double rate) {
    if (!rate.isFinite || rate <= 0.0) {
      _invalidArg('playback rate must be finite and > 0');
    }
    return rate.clamp(minPlaybackRate, maxPlaybackRate);
  }

  static Never _invalidArg(String message) =>
      throw DirectException(ModStatus.invalidArg.code, message);

  static int _asciiLower(int cu) => (cu >= 0x41 && cu <= 0x5A) ? cu + 32 : cu;

  static bool _hasAsciiPrefixWithTail(String s, String lowerPrefix) {
    final prefixLen = lowerPrefix.length;
    if (s.length <= prefixLen) return false;
    for (var i = 0; i < prefixLen; i++) {
      if (_asciiLower(s.codeUnitAt(i)) != lowerPrefix.codeUnitAt(i)) return false;
    }
    return true;
  }

  static bool _hasValidAuthority(String s, int offset) {
    if (offset >= s.length) return false;
    final first = s.codeUnitAt(offset);
    return first != 0x2F && first != 0x3F && first != 0x23; // '/', '?', '#'
  }
}
