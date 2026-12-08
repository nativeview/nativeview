/// Strict validated `nv.res.segmented_options` flat-word codec, index payload codec,
/// hit-test mapping, and RTL-aware keyboard navigation helpers matching
/// `nativeview-segmented-control` Rust semantics across VM and Web.
library;

import 'dart:convert';
import 'dart:typed_data';

/// Maximum number of segments permitted in one `nv.res.segmented_options` resource.
const int nvMaxSegments = 32;

/// Maximum UTF-8 byte length permitted for any segment `value` or `label`.
const int nvMaxSegmentStrBytes = 1024;

/// Segment option flags bit 0: segment is disabled and cannot be selected.
const int nvSegmentOptionFlagDisabled = 1 << 0;

/// Sentinel `u32` event payload word indicating no segment is selected (`None`).
const int nvSegmentNone = 0xFFFFFFFF;

/// Encodes an optional zero-based segment index into a `u32` `payload[0]` word
/// ([nvSegmentNone] for `null`, negative, or out-of-range indices).
int encodeSegmentIndex(int? index) {
  if (index == null || index < 0 || index >= nvSegmentNone) {
    return nvSegmentNone;
  }
  return index;
}

/// Decodes a `u32` `payload[0]` word back into an optional zero-based segment index
/// (`null` for [nvSegmentNone]).
int? decodeSegmentIndex(int word) {
  final u = word & 0xFFFFFFFF;
  return u == nvSegmentNone ? null : u;
}

/// Maps a target-local normalized horizontal coordinate `normX` in `[0.0, 1.0]` to a
/// zero-based segment index for a control with `count` equal-width segments (mirrored
/// when `isRtl` is `true`). Returns `null` when `count <= 0` or `normX` is non-finite.
int? segmentIndexFromNorm(double normX, int count, {bool isRtl = false}) {
  if (count <= 0 || !normX.isFinite) return null;
  final clamped = normX < 0.0 ? 0.0 : (normX > 1.0 ? 1.0 : normX);
  final logical = isRtl ? 1.0 - clamped : clamped;
  final idx = (logical * count).floor();
  return idx >= count ? count - 1 : idx;
}

/// Computes a 32-bit bitmask where bit `i` is set iff `options[i].disabled` is `true`.
int segmentDisabledMask(List<NvSegmentOption> options) {
  var mask = 0;
  final limit = options.length < nvMaxSegments ? options.length : nvMaxSegments;
  for (var i = 0; i < limit; i++) {
    if (options[i].disabled) {
      mask |= 1 << i;
    }
  }
  return mask;
}

/// Resolves RTL-aware keyboard navigation (`ArrowLeft`, `ArrowRight`, `Home`, `End`)
/// over `count` segments (`<= 32`) using `disabledMask`, skipping disabled segments
/// and wrapping around per WAI-ARIA radiogroup semantics.
int? resolveSegmentNavKey(
  String key,
  int? current,
  int disabledMask,
  int count, {
  bool isRtl = false,
}) {
  final n = count < nvMaxSegments ? count : nvMaxSegments;
  if (n <= 0) return null;
  bool isEnabled(int i) => i >= 0 && i < n && (disabledMask & (1 << i)) == 0;
  int? firstEnabled() {
    for (var i = 0; i < n; i++) {
      if (isEnabled(i)) return i;
    }
    return null;
  }

  int? lastEnabled() {
    for (var i = n - 1; i >= 0; i--) {
      if (isEnabled(i)) return i;
    }
    return null;
  }

  switch (key) {
    case 'Home':
      return firstEnabled();
    case 'End':
      return lastEnabled();
    case 'ArrowRight':
    case 'ArrowLeft':
      final forward = (key == 'ArrowRight') != isRtl;
      if (current == null || current < 0 || current >= n) {
        return forward ? firstEnabled() : lastEnabled();
      }
      for (var step = 1; step <= n; step++) {
        final candidate = forward ? (current + step) % n : (current + n - (step % n)) % n;
        if (isEnabled(candidate)) return candidate;
      }
      return null;
    default:
      return null;
  }
}

/// Immutable decoded segment option entry from `nv.res.segmented_options`.
final class NvSegmentOption {
  const NvSegmentOption({
    required this.value,
    required this.label,
    this.disabled = false,
  });

  final String value;
  final String label;
  final bool disabled;

  @override
  bool operator ==(Object other) =>
      other is NvSegmentOption &&
      other.value == value &&
      other.label == label &&
      other.disabled == disabled;

  @override
  int get hashCode => Object.hash(value, label, disabled);
}

const Utf8Decoder _strictUtf8 = Utf8Decoder(allowMalformed: false);

/// Strictly validates and decodes an `nv.res.segmented_options` little-endian word buffer
/// matching `SegmentedOptions::validate`, returning an unmodifiable list of
/// [NvSegmentOption] or `null` when malformed.
List<NvSegmentOption>? decodeSegmentedOptions(Uint8List bytes) {
  if (bytes.length < 4 || (bytes.length & 3) != 0) {
    return null;
  }
  final data = ByteData.sublistView(bytes);
  final totalWords = bytes.length >>> 2;
  final count = data.getUint32(0, Endian.little);
  if (count > nvMaxSegments) {
    return null;
  }
  if (count == 0) {
    return totalWords == 1 ? const <NvSegmentOption>[] : null;
  }
  final out = <NvSegmentOption>[];
  var pos = 1;
  for (var i = 0; i < count; i++) {
    if (pos >= totalWords) return null;
    final flags = data.getUint32(pos << 2, Endian.little);
    if ((flags & ~nvSegmentOptionFlagDisabled) != 0) return null;
    pos++;

    final valueRes = _readStrWords(bytes, data, totalWords, pos);
    if (valueRes == null) return null;
    pos = valueRes.nextPos;

    final labelRes = _readStrWords(bytes, data, totalWords, pos);
    if (labelRes == null) return null;
    pos = labelRes.nextPos;

    out.add(NvSegmentOption(
      value: valueRes.text,
      label: labelRes.text,
      disabled: (flags & nvSegmentOptionFlagDisabled) != 0,
    ));
  }
  if (pos != totalWords) return null;
  return List<NvSegmentOption>.unmodifiable(out);
}

({String text, int nextPos})? _readStrWords(
  Uint8List bytes,
  ByteData data,
  int totalWords,
  int pos,
) {
  if (pos >= totalWords) return null;
  final byteLen = data.getUint32(pos << 2, Endian.little);
  if (byteLen > nvMaxSegmentStrBytes) return null;
  final wordLen = (byteLen + 3) >>> 2;
  if (pos + 1 + wordLen > totalWords) return null;
  final startByte = (pos + 1) << 2;
  final endByte = startByte + byteLen;
  final paddedEnd = startByte + (wordLen << 2);
  for (var b = endByte; b < paddedEnd; b++) {
    if (bytes[b] != 0) return null;
  }
  final String text;
  if (byteLen == 0) {
    text = '';
  } else {
    try {
      text = _strictUtf8.convert(bytes, startByte, endByte);
    } on FormatException {
      return null;
    }
  }
  return (text: text, nextPos: pos + 1 + wordLen);
}

/// Encodes [items] into the canonical `nv.res.segmented_options` little-endian flat word
/// buffer, returning `null` if [items] exceeds [nvMaxSegments] or any UTF-8 string
/// exceeds [nvMaxSegmentStrBytes].
Uint8List? encodeSegmentedOptions(List<NvSegmentOption> items) {
  if (items.length > nvMaxSegments) return null;
  final valBytes = <Uint8List>[];
  final lblBytes = <Uint8List>[];
  var totalWords = 1;
  for (var i = 0; i < items.length; i++) {
    final vb = utf8.encode(items[i].value);
    final lb = utf8.encode(items[i].label);
    if (vb.length > nvMaxSegmentStrBytes || lb.length > nvMaxSegmentStrBytes) {
      return null;
    }
    valBytes.add(vb);
    lblBytes.add(lb);
    totalWords += 1 + (1 + ((vb.length + 3) >>> 2)) + (1 + ((lb.length + 3) >>> 2));
  }
  final out = Uint8List(totalWords << 2);
  final data = ByteData.sublistView(out);
  data.setUint32(0, items.length, Endian.little);
  var pos = 1;
  for (var i = 0; i < items.length; i++) {
    data.setUint32(pos << 2, items[i].disabled ? nvSegmentOptionFlagDisabled : 0, Endian.little);
    pos++;
    pos = _writeStrWords(out, data, pos, valBytes[i]);
    pos = _writeStrWords(out, data, pos, lblBytes[i]);
  }
  return out;
}

int _writeStrWords(Uint8List out, ByteData data, int pos, Uint8List bytes) {
  data.setUint32(pos << 2, bytes.length, Endian.little);
  final startByte = (pos + 1) << 2;
  out.setRange(startByte, startByte + bytes.length, bytes);
  return pos + 1 + ((bytes.length + 3) >>> 2);
}
