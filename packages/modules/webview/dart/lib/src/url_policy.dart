/// Single-source WebView URL safety and script-message payload policy for Dart/Flutter,
/// strictly matching `packages/modules/webview/src/policy.rs` and generated [NvWebviewPolicy].
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_webview_policy.generated.dart';

/// Strict URL allowlist and bridge-message bounds consuming single-source [NvWebviewPolicy].
abstract final class NvWebviewUrlPolicy {
  /// Maximum accepted raw UTF-8 byte length for a WebView URL before trimming leading spaces.
  static const int maxUrlBytes = NvWebviewPolicy.webviewMaxUrlBytes;

  /// Maximum accepted UTF-8 byte length for inbound/outbound WebView script messages.
  static const int maxMessageBytes = NvWebviewPolicy.webviewMaxMessageBytes;

  /// Maximum accepted ASCII byte length for `WebViewConfig.dataPartition`.
  static const int maxDataPartitionBytes = NvWebviewPolicy.webviewMaxDataPartitionBytes;

  /// Validates [raw] against the NV WebView navigation allowlist and returns the trimmed URL
  /// (preserving original case), or `null` when rejected.
  ///
  /// Rules:
  /// - Rejects invalid UTF-8 (lone surrogates) or raw UTF-8 length exceeding [maxUrlBytes]
  ///   before trimming leading ASCII spaces (`' '`, `0x20`).
  /// - Trims optional leading ASCII spaces only (never tabs, newlines, or trailing spaces).
  /// - Rejects empty/whitespace-only strings, every ASCII control byte (`< 0x20` or `0x7F`),
  ///   and protocol-relative `//`.
  /// - Allows only case-insensitive `https://<authority>`, `http://<authority>` (non-empty,
  ///   space-free authority), or exact `about:blank`.
  static String? validateUrl(String raw) {
    if (raw.length > maxUrlBytes) return null;
    final int byteLen;
    try {
      byteLen = utf8EncodedLength(raw);
    } on BinCodecException {
      return null;
    }
    if (byteLen > maxUrlBytes) return null;

    var off = 0;
    while (off < raw.length && raw.codeUnitAt(off) == 0x20) {
      off++;
    }
    if (off >= raw.length) return null;
    final trimmed = off == 0 ? raw : raw.substring(off);

    for (var i = 0; i < trimmed.length; i++) {
      final cu = trimmed.codeUnitAt(i);
      if (cu < 0x20 || cu == 0x7F) return null;
    }
    if (trimmed.length >= 2 && trimmed.codeUnitAt(0) == 0x2F && trimmed.codeUnitAt(1) == 0x2F) {
      return null;
    }
    if (_startsWithIgnoreAsciiCase(trimmed, 'https://')) {
      return _hasValidAuthority(trimmed, 8) ? trimmed : null;
    }
    if (_startsWithIgnoreAsciiCase(trimmed, 'http://')) {
      return _hasValidAuthority(trimmed, 7) ? trimmed : null;
    }
    if (_equalsIgnoreAsciiCase(trimmed, 'about:blank')) {
      return trimmed;
    }
    return null;
  }

  /// Returns `true` when [raw] passes [validateUrl].
  static bool isSafeUrl(String raw) => validateUrl(raw) != null;

  /// Validates [raw] against `nativeview_webview::policy::validate_data_partition`:
  /// `1..=maxDataPartitionBytes` ASCII `[A-Za-z0-9._-]`, never `"."` and never containing `".."`.
  static String? validateDataPartition(String raw) {
    if (raw.isEmpty || raw.length > maxDataPartitionBytes) return null;
    if (raw == '.') return null;
    var prevDot = false;
    for (var i = 0; i < raw.length; i++) {
      final cu = raw.codeUnitAt(i);
      final isAlnum = (cu >= 0x41 && cu <= 0x5A) ||
          (cu >= 0x61 && cu <= 0x7A) ||
          (cu >= 0x30 && cu <= 0x39);
      if (!(isAlnum || cu == 0x2E || cu == 0x5F || cu == 0x2D)) return null;
      if (cu == 0x2E) {
        if (prevDot) return null;
        prevDot = true;
      } else {
        prevDot = false;
      }
    }
    return raw;
  }

  /// Returns `true` when [raw] passes [validateDataPartition].
  static bool isValidDataPartition(String raw) => validateDataPartition(raw) != null;

  /// Validates an outbound script message against [maxMessageBytes], throwing
  /// `DirectException(ModStatus.invalidArg)` on oversized or invalid UTF-8 input.
  static String validateMessageBody(String body) {
    final int byteLen;
    try {
      byteLen = utf8EncodedLength(body);
    } on BinCodecException {
      throw DirectException(ModStatus.invalidArg.code, 'WebView message contains invalid UTF-8');
    }
    if (byteLen > maxMessageBytes) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'WebView message exceeds $maxMessageBytes UTF-8 bytes',
      );
    }
    return body;
  }

  /// Bounds an inbound page script message to at most [maxBytes] UTF-8 bytes without splitting
  /// any Unicode scalar value or UTF-16 surrogate pair, replacing any lone UTF-16 surrogate with
  /// U+FFFD so the returned string is always valid UTF-8.
  static String clampMessageBody(String body, {int maxBytes = maxMessageBytes}) {
    if (maxBytes <= 0 || body.isEmpty) return '';
    StringBuffer? sb;
    var copyStart = 0;
    var used = 0;
    var i = 0;
    while (i < body.length) {
      final cu = body.codeUnitAt(i);
      var units = 1;
      var loneSurrogate = false;
      final int cpBytes;
      if (cu < 0x80) {
        cpBytes = 1;
      } else if (cu < 0x800) {
        cpBytes = 2;
      } else if (cu >= 0xD800 && cu <= 0xDBFF) {
        if (i + 1 < body.length && (body.codeUnitAt(i + 1) & 0xFC00) == 0xDC00) {
          units = 2;
          cpBytes = 4;
        } else {
          loneSurrogate = true;
          cpBytes = 3;
        }
      } else if (cu >= 0xDC00 && cu <= 0xDFFF) {
        loneSurrogate = true;
        cpBytes = 3;
      } else {
        cpBytes = 3;
      }
      if (used + cpBytes > maxBytes) break;
      used += cpBytes;
      if (loneSurrogate) {
        (sb ??= StringBuffer())
          ..write(body.substring(copyStart, i))
          ..writeCharCode(0xFFFD);
        copyStart = i + 1;
      }
      i += units;
    }
    if (sb == null) {
      return i == body.length ? body : body.substring(0, i);
    }
    if (copyStart < i) {
      sb.write(body.substring(copyStart, i));
    }
    return sb.toString();
  }

  /// Encodes [value] as a JS/JSON string literal safe for inline `evaluateJavascript` dispatch.
  static String jsonStringLiteral(String value) {
    final sb = StringBuffer()..write('"');
    for (var i = 0; i < value.length; i++) {
      final cu = value.codeUnitAt(i);
      switch (cu) {
        case 0x22:
          sb.write(r'\"');
        case 0x5C:
          sb.write(r'\\');
        case 0x08:
          sb.write(r'\b');
        case 0x0C:
          sb.write(r'\f');
        case 0x0A:
          sb.write(r'\n');
        case 0x0D:
          sb.write(r'\r');
        case 0x09:
          sb.write(r'\t');
        case 0x2028:
          sb.write(r'\u2028');
        case 0x2029:
          sb.write(r'\u2029');
        default:
          if (cu < 0x20) {
            sb.write(r'\u');
            sb.write(_hex[(cu >> 12) & 0xF]);
            sb.write(_hex[(cu >> 8) & 0xF]);
            sb.write(_hex[(cu >> 4) & 0xF]);
            sb.write(_hex[cu & 0xF]);
          } else {
            sb.writeCharCode(cu);
          }
      }
    }
    sb.write('"');
    return sb.toString();
  }

  /// Unwraps a JSON-encoded string result returned by `evaluateJavascript` into raw text,
  /// matching Apple `WKWebView` / Android / Web stringified result semantics and sanitizing
  /// any unpaired UTF-16 surrogates to U+FFFD.
  static String decodeJsEvalResult(String? raw) {
    if (raw == null) return 'undefined';
    if (raw.length < 2 || raw.codeUnitAt(0) != 0x22 || raw.codeUnitAt(raw.length - 1) != 0x22) {
      return _sanitizeSurrogates(raw);
    }
    final sb = StringBuffer();
    final end = raw.length - 1;
    var i = 1;
    while (i < end) {
      final cu = raw.codeUnitAt(i++);
      if (cu != 0x5C || i >= end) {
        sb.writeCharCode(cu);
        continue;
      }
      final esc = raw.codeUnitAt(i++);
      switch (esc) {
        case 0x22:
          sb.write('"');
        case 0x5C:
          sb.write(r'\');
        case 0x2F:
          sb.write('/');
        case 0x62:
          sb.write('\b');
        case 0x66:
          sb.write('\f');
        case 0x6E:
          sb.write('\n');
        case 0x72:
          sb.write('\r');
        case 0x74:
          sb.write('\t');
        case 0x75:
          final parsed = i + 4 <= end ? _parseHex4(raw, i) : null;
          if (parsed != null) {
            sb.writeCharCode(parsed);
            i += 4;
          } else {
            sb.write(r'\u');
          }
        default:
          sb.writeCharCode(esc);
      }
    }
    return _sanitizeSurrogates(sb.toString());
  }

  static int? _parseHex4(String s, int start) {
    var acc = 0;
    for (var k = 0; k < 4; k++) {
      final cu = s.codeUnitAt(start + k);
      final int digit;
      if (cu >= 0x30 && cu <= 0x39) {
        digit = cu - 0x30;
      } else if (cu >= 0x61 && cu <= 0x66) {
        digit = cu - 0x61 + 10;
      } else if (cu >= 0x41 && cu <= 0x46) {
        digit = cu - 0x41 + 10;
      } else {
        return null;
      }
      acc = (acc << 4) | digit;
    }
    return acc;
  }

  static String _sanitizeSurrogates(String s) {
    StringBuffer? sb;
    var copyStart = 0;
    for (var i = 0; i < s.length; i++) {
      final cu = s.codeUnitAt(i);
      if (cu >= 0xD800 && cu <= 0xDBFF) {
        if (i + 1 < s.length && (s.codeUnitAt(i + 1) & 0xFC00) == 0xDC00) {
          i++;
          continue;
        }
        (sb ??= StringBuffer())
          ..write(s.substring(copyStart, i))
          ..writeCharCode(0xFFFD);
        copyStart = i + 1;
      } else if (cu >= 0xDC00 && cu <= 0xDFFF) {
        (sb ??= StringBuffer())
          ..write(s.substring(copyStart, i))
          ..writeCharCode(0xFFFD);
        copyStart = i + 1;
      }
    }
    if (sb == null) return s;
    if (copyStart < s.length) sb.write(s.substring(copyStart));
    return sb.toString();
  }

  static const List<String> _hex = <String>[
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f',
  ];

  static int _asciiLower(int cu) => (cu >= 0x41 && cu <= 0x5A) ? cu + 32 : cu;

  static bool _startsWithIgnoreAsciiCase(String s, String lowerPrefix) {
    if (s.length <= lowerPrefix.length) return false;
    for (var i = 0; i < lowerPrefix.length; i++) {
      if (_asciiLower(s.codeUnitAt(i)) != lowerPrefix.codeUnitAt(i)) return false;
    }
    return true;
  }

  static bool _equalsIgnoreAsciiCase(String s, String lowerExact) {
    if (s.length != lowerExact.length) return false;
    for (var i = 0; i < lowerExact.length; i++) {
      if (_asciiLower(s.codeUnitAt(i)) != lowerExact.codeUnitAt(i)) return false;
    }
    return true;
  }

  static bool _hasValidAuthority(String s, int start) {
    var len = 0;
    for (var i = start; i < s.length; i++) {
      final cu = s.codeUnitAt(i);
      if (cu == 0x2F || cu == 0x3F || cu == 0x23) break; // '/', '?', '#'
      if (cu == 0x20) return false;
      len++;
    }
    return len > 0;
  }
}
