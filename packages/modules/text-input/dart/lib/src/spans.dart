/// Pure-Dart wire decoder, canonical encoder, and UTF-8-to-UTF-16 clamper for
/// `nv.res.text_input_spans` flat resources (VM + `dart2js` safe, zero `dart:ffi` / `dart:io`).
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart'
    show Key64, Xxh64Hasher, read32LE, write32LE;

import 'nv_text_input_spans_policy.generated.dart';
import 'nv_text_input_tables.generated.dart';

/// Maximum span count permitted by [NvTextInputSpansPolicy].
const int nvMaxTextInputSpans = NvTextInputSpansPolicy.maxTextInputSpans;

/// Italic / oblique slant flag from [NvTextInputSpansPolicy].
const int nvTextInputSpanFlagItalic = NvTextInputSpansPolicy.textInputSpanFlagItalic;

/// Baseline underline flag from [NvTextInputSpansPolicy].
const int nvTextInputSpanFlagUnderline = NvTextInputSpansPolicy.textInputSpanFlagUnderline;

/// Horizontal strikethrough flag from [NvTextInputSpansPolicy].
const int nvTextInputSpanFlagStrikethrough = NvTextInputSpansPolicy.textInputSpanFlagStrikethrough;

/// Monospace font family flag from [NvTextInputSpansPolicy].
const int nvTextInputSpanFlagMonospace = NvTextInputSpansPolicy.textInputSpanFlagMonospace;

/// Bitmask of all valid style flags.
const int nvKnownTextInputSpanFlagsMask = nvTextInputSpanFlagItalic |
    nvTextInputSpanFlagUnderline |
    nvTextInputSpanFlagStrikethrough |
    nvTextInputSpanFlagMonospace;

/// Packs 8-bit sRGB channels `(r, g, b, a)` into wire little-endian RGBA `u32` (exact on VM + `dart2js`).
int packTextInputSpanRgba(int r, int g, int b, [int a = 255]) =>
    ((r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24)) & 0xFFFFFFFF;

/// One decoded styled UTF-8 byte span from `nv.res.text_input_spans`.
final class NvTextInputSpan {
  const NvTextInputSpan({
    required this.startByte,
    required this.endByte,
    this.colorRgba = 0,
    this.backgroundRgba = 0,
    this.fontWeight = 0,
    this.flags = 0,
  });

  /// Inclusive UTF-8 byte start offset (unsigned 32-bit).
  final int startByte;

  /// Exclusive UTF-8 byte end offset (unsigned 32-bit, strictly `> startByte`).
  final int endByte;

  /// Packed little-endian RGBA foreground color (`0` = inherit).
  final int colorRgba;

  /// Packed little-endian RGBA background highlight color (`0` = transparent/none).
  final int backgroundRgba;

  /// Explicit CSS font weight (`0` = inherit, `1..=1000` = explicit).
  final int fontWeight;

  /// Inline style/decoration flags ([nvKnownTextInputSpanFlagsMask]).
  final int flags;

  bool get italic => (flags & nvTextInputSpanFlagItalic) != 0;
  bool get underline => (flags & nvTextInputSpanFlagUnderline) != 0;
  bool get strikethrough => (flags & nvTextInputSpanFlagStrikethrough) != 0;
  bool get monospace => (flags & nvTextInputSpanFlagMonospace) != 0;

  /// Returns `true` when foreground color has non-zero alpha (not inherited).
  bool get hasColor => (colorRgba >>> 24) != 0;

  /// Returns `true` when background color has non-zero alpha (visible highlight).
  bool get hasBackground => (backgroundRgba >>> 24) != 0;

  /// Returns `true` when at least one visual style attribute is set on this span.
  bool get hasStyle =>
      hasColor || hasBackground || fontWeight != 0 || (flags & nvKnownTextInputSpanFlagsMask) != 0;

  /// Unpacks [colorRgba] as `(r, g, b, a)` 0..255 channels, or `null` when inherited (`alpha == 0`).
  (int, int, int, int)? get colorChannels => !hasColor
      ? null
      : (colorRgba & 0xFF, (colorRgba >>> 8) & 0xFF, (colorRgba >>> 16) & 0xFF, (colorRgba >>> 24) & 0xFF);

  /// Unpacks [backgroundRgba] as `(r, g, b, a)` 0..255 channels, or `null` when none (`alpha == 0`).
  (int, int, int, int)? get backgroundChannels => !hasBackground
      ? null
      : (
          backgroundRgba & 0xFF,
          (backgroundRgba >>> 8) & 0xFF,
          (backgroundRgba >>> 16) & 0xFF,
          (backgroundRgba >>> 24) & 0xFF,
        );

  @override
  bool operator ==(Object other) =>
      other is NvTextInputSpan &&
      other.startByte == startByte &&
      other.endByte == endByte &&
      other.colorRgba == colorRgba &&
      other.backgroundRgba == backgroundRgba &&
      other.fontWeight == fontWeight &&
      other.flags == flags;

  @override
  int get hashCode => Object.hash(startByte, endByte, colorRgba, backgroundRgba, fontWeight, flags);
}

/// Decoded, validated `nv.res.text_input_spans` payload plus its 64-bit `XXH64` [contentHash].
final class NvTextInputSpans {
  /// Number of little-endian 32-bit words in the resource header (`[count, hash_lo, hash_hi]`).
  static const int headerWords = NvTextInputSpansPolicy.textInputSpansHeaderWords;

  /// Number of little-endian 32-bit words per span entry.
  static const int entryWords = NvTextInputSpansPolicy.textInputSpanEntryWords;

  /// Maximum valid explicit CSS font weight (`0` = inherit, `1..=1000` = explicit weight).
  static const int maxFontWeight = NvTextInputSpansPolicy.maxTextInputSpanFontWeight;

  NvTextInputSpans({
    required this.contentHash,
    required List<NvTextInputSpan> spans,
  }) : spans = List<NvTextInputSpan>.unmodifiable(spans);

  /// Deterministic 64-bit `XXH64` content hash from header words `[1, 2]` (exact on VM + `dart2js`).
  final Key64 contentHash;

  /// Canonical sorted, strictly non-overlapping spans.
  final List<NvTextInputSpan> spans;

  int get length => spans.length;
  bool get isEmpty => spans.isEmpty;
  bool get isNotEmpty => spans.isNotEmpty;
  NvTextInputSpan operator [](int index) => spans[index];

  /// Visits every span whose clamped UTF-16 code-unit range inside [text] is non-empty in a
  /// single O(text.length + spans.length) linear pass (identical semantics to [clampSpanUtf8ToUtf16]).
  void forEachClamped(
    String text,
    void Function(NvTextInputSpan span, int utf16Start, int utf16End) visit,
  ) {
    final n = text.length;
    if (n == 0 || spans.isEmpty) return;

    var bytePos = 0;
    var u16Pos = 0;

    for (final span in spans) {
      final targetStart = span.startByte;
      final targetEnd = span.endByte;

      while (u16Pos < n && bytePos < targetStart) {
        final (stepU16, stepUtf8) = _advanceCodePoint(text, u16Pos, n);
        u16Pos += stepU16;
        bytePos += stepUtf8;
      }
      if (bytePos < targetStart) {
        break;
      }
      final u16Start = u16Pos;
      var u16End = bytePos <= targetEnd ? u16Pos : -1;

      while (u16Pos < n && bytePos < targetEnd) {
        final (stepU16, stepUtf8) = _advanceCodePoint(text, u16Pos, n);
        u16Pos += stepU16;
        bytePos += stepUtf8;
        if (bytePos <= targetEnd) {
          u16End = u16Pos;
        }
      }
      if (u16End > u16Start) {
        visit(span, u16Start, u16End);
      }
    }
  }

  @override
  bool operator ==(Object other) {
    if (identical(this, other)) return true;
    if (other is! NvTextInputSpans || other.contentHash != contentHash || other.spans.length != spans.length) {
      return false;
    }
    for (var i = 0; i < spans.length; i++) {
      if (other.spans[i] != spans[i]) return false;
    }
    return true;
  }

  @override
  int get hashCode => Object.hash(contentHash, Object.hashAll(spans));
}

/// Validates and decodes raw little-endian `nv.res.text_input_spans` wire bytes, or returns
/// `null` when null, truncated, misaligned, out-of-order, overlapping, oversized, or tampered.
NvTextInputSpans? decodeTextInputSpans(Uint8List? bytes) {
  if (bytes == null) return null;
  final byteLen = bytes.length;
  if (byteLen < NvTextInputSpans.headerWords * 4 || (byteLen % 4) != 0) {
    return null;
  }
  final wordCount = byteLen >>> 2;
  final count = read32LE(bytes, 0);
  if (count > nvMaxTextInputSpans) {
    return null;
  }
  final expectedWords = NvTextInputSpans.headerWords + count * NvTextInputSpans.entryWords;
  if (wordCount != expectedWords) {
    return null;
  }

  final storedHash = Key64(read32LE(bytes, 4), read32LE(bytes, 8));
  final decoded = <NvTextInputSpan>[];
  var prevEnd = 0;
  for (var i = 0; i < count; i++) {
    final base = (NvTextInputSpans.headerWords + i * NvTextInputSpans.entryWords) << 2;
    final startByte = read32LE(bytes, base);
    final endByte = read32LE(bytes, base + 4);
    final colorRgba = read32LE(bytes, base + 8);
    final backgroundRgba = read32LE(bytes, base + 12);
    final styleWord = read32LE(bytes, base + 16);
    final fontWeight = styleWord & 0xFFFF;
    final flags = (styleWord >>> 16) & 0xFFFF;
    if (startByte >= endByte ||
        (i > 0 && startByte < prevEnd) ||
        fontWeight > NvTextInputSpans.maxFontWeight ||
        (flags & ~nvKnownTextInputSpanFlagsMask) != 0) {
      return null;
    }
    prevEnd = endByte;
    decoded.add(
      NvTextInputSpan(
        startByte: startByte,
        endByte: endByte,
        colorRgba: colorRgba,
        backgroundRgba: backgroundRgba,
        fontWeight: fontWeight,
        flags: flags,
      ),
    );
  }

  final expectedHash =
      (Xxh64Hasher(TextInputTable.spansResourceKind)..update(bytes, 12, byteLen)).digest();
  if (storedHash != expectedHash) {
    return null;
  }
  return NvTextInputSpans(contentHash: storedHash, spans: decoded);
}

/// Canonicalizes and encodes [spans] into little-endian `nv.res.text_input_spans` wire bytes
/// matching Rust `TextInputSpans::from_spans` + `write_words`.
Uint8List encodeTextInputSpans(Iterable<NvTextInputSpan> spans) {
  final filtered = <NvTextInputSpan>[];
  for (final s in spans) {
    final start = s.startByte & 0xFFFFFFFF;
    final end = s.endByte & 0xFFFFFFFF;
    if (start >= end) continue;
    final weight = s.fontWeight < 0
        ? 0
        : (s.fontWeight > NvTextInputSpans.maxFontWeight ? NvTextInputSpans.maxFontWeight : s.fontWeight);
    final flags = s.flags & nvKnownTextInputSpanFlagsMask;
    filtered.add(
      NvTextInputSpan(
        startByte: start,
        endByte: end,
        colorRgba: s.colorRgba & 0xFFFFFFFF,
        backgroundRgba: s.backgroundRgba & 0xFFFFFFFF,
        fontWeight: weight,
        flags: flags,
      ),
    );
  }
  filtered.sort((a, b) {
    final c = a.startByte.compareTo(b.startByte);
    return c != 0 ? c : a.endByte.compareTo(b.endByte);
  });

  final canonical = <NvTextInputSpan>[];
  var prevEnd = 0;
  for (final s in filtered) {
    if (canonical.length >= nvMaxTextInputSpans) break;
    if (canonical.isNotEmpty && s.startByte < prevEnd) continue;
    canonical.add(s);
    prevEnd = s.endByte;
  }

  final count = canonical.length;
  final out = Uint8List((NvTextInputSpans.headerWords + count * NvTextInputSpans.entryWords) << 2);
  write32LE(out, 0, count);
  for (var i = 0; i < count; i++) {
    final s = canonical[i];
    final base = (NvTextInputSpans.headerWords + i * NvTextInputSpans.entryWords) << 2;
    write32LE(out, base, s.startByte);
    write32LE(out, base + 4, s.endByte);
    write32LE(out, base + 8, s.colorRgba);
    write32LE(out, base + 12, s.backgroundRgba);
    write32LE(out, base + 16, (s.fontWeight & 0xFFFF) | ((s.flags & 0xFFFF) << 16));
  }
  final hash = (Xxh64Hasher(TextInputTable.spansResourceKind)..update(out, 12, out.length)).digest();
  write32LE(out, 4, hash.lo);
  write32LE(out, 8, hash.hi);
  return out;
}

/// Clamps a UTF-8 byte range `[startByte, endByte)` to a valid Dart UTF-16 code-unit range
/// `(utf16Start, utf16End)` inside [text], matching Rust `clamp_span_to_text`:
/// rounds [startByte] up to the next scalar boundary and [endByte] down to the previous scalar
/// boundary without ever splitting UTF-16 surrogate pairs.
(int, int)? clampSpanUtf8ToUtf16(String text, int startByte, int endByte) {
  final n = text.length;
  if (n == 0 || startByte < 0 || endByte < 0 || startByte >= endByte) {
    return null;
  }
  var bytePos = 0;
  var u16Pos = 0;
  var u16Start = -1;
  var u16End = 0;

  while (u16Pos < n) {
    if (u16Start < 0 && bytePos >= startByte) {
      u16Start = u16Pos;
    }
    if (bytePos <= endByte) {
      u16End = u16Pos;
    }
    if (bytePos >= endByte) {
      break;
    }
    final (stepU16, stepUtf8) = _advanceCodePoint(text, u16Pos, n);
    u16Pos += stepU16;
    bytePos += stepUtf8;
  }
  if (u16Start < 0 && bytePos >= startByte) {
    u16Start = u16Pos;
  }
  if (bytePos <= endByte) {
    u16End = u16Pos;
  }
  return (u16Start >= 0 && u16Start < u16End) ? (u16Start, u16End) : null;
}

(int, int) _advanceCodePoint(String text, int u16Pos, int n) {
  final c = text.codeUnitAt(u16Pos);
  if (c < 0x80) return (1, 1);
  if (c < 0x800) return (1, 2);
  if (c >= 0xD800 && c <= 0xDBFF && u16Pos + 1 < n) {
    final next = text.codeUnitAt(u16Pos + 1);
    if (next >= 0xDC00 && next <= 0xDFFF) {
      return (2, 4);
    }
  }
  return (1, 3);
}
