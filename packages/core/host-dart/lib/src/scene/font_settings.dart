/// Zero-copy decoder and canonical encoder for the OpenType settings resources `nv.res.font_variations`
/// (axes) and `nv.res.font_features` (features), one wire format `[count, (tag_be_u32, value_bits)*]`
/// bit-identical to `nativeview_tables::font_settings::{FontVariations, FontFeatures}`.
library;

import 'dart:typed_data';

/// Maximum number of settings in one font settings payload.
const int nvMaxFontSettings = 32;

/// Largest OpenType feature value (alternate indices are 16-bit).
const double nvMaxFontFeatureValue = 65535;

const int _negZeroBits = 0x80000000;

bool _isPrintableAsciiTag(int tagWord) {
  for (var shift = 24; shift >= 0; shift -= 8) {
    final b = (tagWord >>> shift) & 0xFF;
    if (b < 0x20 || b > 0x7E) return false;
  }
  return true;
}

int _packTag(String tag) {
  if (tag.length != 4) {
    throw ArgumentError.value(tag, 'tag', 'OpenType axis tag must be exactly 4 ASCII characters');
  }
  var word = 0;
  for (var i = 0; i < 4; i++) {
    final c = tag.codeUnitAt(i);
    if (c < 0x20 || c > 0x7E) {
      throw ArgumentError.value(tag, 'tag', 'OpenType axis tag must contain printable ASCII (0x20..=0x7E)');
    }
    word = (word << 8) | c;
  }
  return word;
}

/// Zero-copy view over a validated `nv.res.font_variations` payload.
final class NvFontSettingsView {
  const NvFontSettingsView._(this._data, this.length);

  final ByteData _data;
  final int length;
  bool get isEmpty => length == 0;

  /// Validates and wraps [bytes], returning `null` on malformed length, non-ASCII/unsorted/duplicate
  /// tags, `-0.0` bits, non-finite values, or `count > nvMaxFontSettings`; [features] payloads must
  /// also hold integers in `0..=65535`.
  static NvFontSettingsView? tryDecode(Uint8List bytes, {bool features = false}) {
    if ((bytes.length & 3) != 0 || bytes.length < 4) return null;
    final data = ByteData.sublistView(bytes);
    final count = data.getUint32(0, Endian.little);
    if (count > nvMaxFontSettings || bytes.length != (1 + count * 2) * 4) return null;
    var prevTag = -1;
    for (var i = 0; i < count; i++) {
      final off = (1 + i * 2) * 4;
      final tagWord = data.getUint32(off, Endian.little);
      if (!_isPrintableAsciiTag(tagWord) || tagWord <= prevTag) return null;
      prevTag = tagWord;
      final valBits = data.getUint32(off + 4, Endian.little);
      final v = data.getFloat32(off + 4, Endian.little);
      if (valBits == _negZeroBits || !v.isFinite) return null;
      if (features && (v < 0 || v > nvMaxFontFeatureValue || v != v.truncateToDouble())) return null;
    }
    return NvFontSettingsView._(data, count);
  }

  /// Big-endian packed 4-byte OpenType FourCC for axis [i].
  int tagWord(int i) => _data.getUint32((1 + i * 2) * 4, Endian.little);

  /// Four-character ASCII OpenType axis tag for axis [i] (e.g. `'wght'`).
  String tag(int i) {
    final w = tagWord(i);
    return String.fromCharCodes(<int>[(w >>> 24) & 0xFF, (w >>> 16) & 0xFF, (w >>> 8) & 0xFF, w & 0xFF]);
  }

  /// Finite coordinate value for axis [i].
  double value(int i) => _data.getFloat32((1 + i * 2) * 4 + 4, Endian.little);

  /// Formats this view as a CSS `font-variation-settings` value (`'normal'` when empty), escaping
  /// `\` and `"` inside quoted tags per CSS Syntax Level 3.
  String toCssString() {
    if (length == 0) return 'normal';
    final buf = StringBuffer();
    for (var i = 0; i < length; i++) {
      if (i > 0) buf.write(', ');
      final w = tagWord(i);
      buf.write('"');
      for (var shift = 24; shift >= 0; shift -= 8) {
        final b = (w >>> shift) & 0xFF;
        if (b == 0x5C) {
          buf.write(r'\\');
        } else if (b == 0x22) {
          buf.write(r'\"');
        } else {
          buf.writeCharCode(b);
        }
      }
      final v = value(i);
      final normalized = v == 0.0 ? 0.0 : v;
      final numStr = normalized.abs() < 1e7 && normalized == normalized.truncateToDouble()
          ? normalized.truncate().toString()
          : normalized.toString();
      buf
        ..write('" ')
        ..write(numStr);
    }
    return buf.toString();
  }
}

/// Encodes [axes] into a canonical `nv.res.font_variations` flat slab: skips non-finite values,
/// canonicalizes `-0.0` to `0.0`, keeps the last value for duplicate tags, caps at
/// [nvMaxFontSettings], and sorts strictly ascending by FourCC tag.
Uint8List encodeFontSettings(List<(String, double)> axes) {
  final list = <(int, double)>[];
  for (final (tag, rawValue) in axes) {
    final tagWord = _packTag(tag);
    if (!rawValue.isFinite) continue;
    final val = rawValue == 0.0 ? 0.0 : rawValue;
    final existing = list.indexWhere((e) => e.$1 == tagWord);
    if (existing >= 0) {
      list[existing] = (tagWord, val);
    } else if (list.length < nvMaxFontSettings) {
      list.add((tagWord, val));
    }
  }
  list.sort((a, b) => a.$1.compareTo(b.$1));
  final out = Uint8List((1 + list.length * 2) * 4);
  final d = ByteData.sublistView(out)..setUint32(0, list.length, Endian.little);
  for (var i = 0; i < list.length; i++) {
    final off = (1 + i * 2) * 4;
    d
      ..setUint32(off, list[i].$1, Endian.little)
      ..setFloat32(off + 4, list[i].$2, Endian.little);
  }
  return out;
}
