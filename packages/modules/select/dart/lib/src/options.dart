/// Strict validated `nv.res.select_options` flat-word codec and `SelectEvent` index payload
/// helpers matching `nativeview-select` Rust semantics across VM and Web.
library;

import 'dart:convert';
import 'dart:typed_data';

/// Maximum number of options permitted in one `nv.res.select_options` resource.
const int nvMaxSelectOptions = 2048;

/// Maximum UTF-8 byte length permitted for any option `value` or `label`.
const int nvMaxSelectStrBytes = 1024;

/// Option flags bit 0: option is disabled and cannot be selected.
const int nvSelectOptionFlagDisabled = 1 << 0;

/// Sentinel `u32` event payload word indicating no option is selected (`None`).
const int nvSelectNone = 0xFFFFFFFF;

/// Encodes an optional zero-based option index into a `u32` `payload[0]` word (`nvSelectNone` for
/// `null`, negative, or out-of-range indices).
int encodeSelectIndex(int? index) {
  if (index == null || index < 0 || index >= nvSelectNone) {
    return nvSelectNone;
  }
  return index;
}

/// Decodes a `u32` `payload[0]` word back into an optional zero-based option index (`null` for
/// [nvSelectNone]).
int? decodeSelectIndex(int word) {
  final u = word & 0xFFFFFFFF;
  return u == nvSelectNone ? null : u;
}

/// Immutable decoded option entry from `nv.res.select_options`.
final class NvSelectOption {
  const NvSelectOption({
    required this.value,
    required this.label,
    this.disabled = false,
  });

  final String value;
  final String label;
  final bool disabled;

  @override
  bool operator ==(Object other) =>
      other is NvSelectOption &&
      other.value == value &&
      other.label == label &&
      other.disabled == disabled;

  @override
  int get hashCode => Object.hash(value, label, disabled);
}

const Utf8Decoder _strictUtf8 = Utf8Decoder(allowMalformed: false);

/// Strictly validates and decodes an `nv.res.select_options` little-endian word buffer matching
/// `SelectOptions::validate`, returning an unmodifiable list of [NvSelectOption] or `null` when
/// malformed.
List<NvSelectOption>? decodeSelectOptions(Uint8List bytes) {
  if (bytes.length < 4 || (bytes.length & 3) != 0) {
    return null;
  }
  final data = ByteData.sublistView(bytes);
  final totalWords = bytes.length >>> 2;
  final count = data.getUint32(0, Endian.little);
  if (count > nvMaxSelectOptions) {
    return null;
  }
  if (count == 0) {
    return totalWords == 1 ? const <NvSelectOption>[] : null;
  }
  final out = <NvSelectOption>[];
  var pos = 1;
  for (var i = 0; i < count; i++) {
    if (pos >= totalWords) return null;
    final flags = data.getUint32(pos << 2, Endian.little);
    if ((flags & ~nvSelectOptionFlagDisabled) != 0) return null;
    pos++;

    final valueRes = _readStrWords(bytes, data, totalWords, pos);
    if (valueRes == null) return null;
    pos = valueRes.nextPos;

    final labelRes = _readStrWords(bytes, data, totalWords, pos);
    if (labelRes == null) return null;
    pos = labelRes.nextPos;

    out.add(NvSelectOption(
      value: valueRes.text,
      label: labelRes.text,
      disabled: (flags & nvSelectOptionFlagDisabled) != 0,
    ));
  }
  if (pos != totalWords) return null;
  return List<NvSelectOption>.unmodifiable(out);
}

({String text, int nextPos})? _readStrWords(
  Uint8List bytes,
  ByteData data,
  int totalWords,
  int pos,
) {
  if (pos >= totalWords) return null;
  final byteLen = data.getUint32(pos << 2, Endian.little);
  if (byteLen > nvMaxSelectStrBytes) return null;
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

/// Encodes [items] into the canonical `nv.res.select_options` little-endian flat word buffer,
/// returning `null` if [items] exceeds [nvMaxSelectOptions] or any UTF-8 string exceeds
/// [nvMaxSelectStrBytes].
Uint8List? encodeSelectOptions(List<NvSelectOption> items) {
  if (items.length > nvMaxSelectOptions) return null;
  final valBytes = <Uint8List>[];
  final lblBytes = <Uint8List>[];
  var totalWords = 1;
  for (var i = 0; i < items.length; i++) {
    final vb = utf8.encode(items[i].value);
    final lb = utf8.encode(items[i].label);
    if (vb.length > nvMaxSelectStrBytes || lb.length > nvMaxSelectStrBytes) {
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
    data.setUint32(pos << 2, items[i].disabled ? nvSelectOptionFlagDisabled : 0, Endian.little);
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
