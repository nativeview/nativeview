/// The `nv.res.*_options` flat word layout shared by option-list controls (`nv.select`,
/// `nv.segmented_control`): little-endian `u32` words
/// `[count, (flags, valueLen, value…, labelLen, label…) × count]`, each string UTF-8 padded with
/// zero bytes to a word boundary. One strict codec so every module validates identically.
library;

import 'dart:convert' show Utf8Decoder, utf8;
import 'dart:typed_data';

/// One decoded option: its flag word, `value`, and `label`.
typedef NvOptionWord = ({int flags, String value, String label});

const Utf8Decoder _strictUtf8 = Utf8Decoder(allowMalformed: false);

/// Words a string of [byteLen] UTF-8 bytes occupies (length word plus padded payload).
int _strWords(int byteLen) => 1 + ((byteLen + 3) >>> 2);

/// Strictly decodes an option-word buffer, or `null` when malformed: misaligned, more than
/// [maxItems] options, a flag outside [allowedFlags], a string over [maxStrBytes] bytes, non-zero
/// padding, invalid UTF-8, or trailing words.
List<NvOptionWord>? decodeOptionWords(
  Uint8List bytes, {
  required int maxItems,
  required int maxStrBytes,
  required int allowedFlags,
}) {
  if (bytes.length < 4 || (bytes.length & 3) != 0) return null;
  final data = ByteData.sublistView(bytes);
  final totalWords = bytes.length >>> 2;
  final count = data.getUint32(0, Endian.little);
  if (count > maxItems) return null;
  final out = <NvOptionWord>[];
  var pos = 1;
  String? readStr() {
    if (pos >= totalWords) return null;
    final byteLen = data.getUint32(pos << 2, Endian.little);
    if (byteLen > maxStrBytes) return null;
    final words = _strWords(byteLen);
    if (pos + words > totalWords) return null;
    final start = (pos + 1) << 2;
    final end = start + byteLen;
    for (var b = end; b < ((pos + words) << 2); b++) {
      if (bytes[b] != 0) return null;
    }
    pos += words;
    if (byteLen == 0) return '';
    try {
      return _strictUtf8.convert(bytes, start, end);
    } on FormatException {
      return null;
    }
  }

  for (var i = 0; i < count; i++) {
    if (pos >= totalWords) return null;
    final flags = data.getUint32(pos << 2, Endian.little);
    if ((flags & ~allowedFlags) != 0) return null;
    pos++;
    final value = readStr();
    if (value == null) return null;
    final label = readStr();
    if (label == null) return null;
    out.add((flags: flags, value: value, label: label));
  }
  return pos == totalWords ? out : null;
}

/// Encodes [items] as option words, or `null` when there are more than [maxItems] or a string
/// exceeds [maxStrBytes] UTF-8 bytes.
Uint8List? encodeOptionWords(List<NvOptionWord> items, {required int maxItems, required int maxStrBytes}) {
  if (items.length > maxItems) return null;
  final encoded = <(Uint8List, Uint8List)>[];
  var totalWords = 1;
  for (final item in items) {
    final value = utf8.encode(item.value);
    final label = utf8.encode(item.label);
    if (value.length > maxStrBytes || label.length > maxStrBytes) return null;
    encoded.add((value, label));
    totalWords += 1 + _strWords(value.length) + _strWords(label.length);
  }
  final out = Uint8List(totalWords << 2);
  final data = ByteData.sublistView(out)..setUint32(0, items.length, Endian.little);
  var pos = 1;
  void writeStr(Uint8List s) {
    data.setUint32(pos << 2, s.length, Endian.little);
    out.setRange((pos + 1) << 2, ((pos + 1) << 2) + s.length, s);
    pos += _strWords(s.length);
  }

  for (var i = 0; i < items.length; i++) {
    data.setUint32(pos << 2, items[i].flags, Endian.little);
    pos++;
    writeStr(encoded[i].$1);
    writeStr(encoded[i].$2);
  }
  return out;
}
