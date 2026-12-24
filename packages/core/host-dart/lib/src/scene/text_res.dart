/// Zero-copy decoder and canonical encoder for flat UTF-8 text resources (`nv.res.text`,
/// `nativeview_store::TextRes`), word-identical to Rust:
/// `[byte_len: u32, zero_padded_utf8_words...]`.
library;

import 'dart:typed_data';

import '../codec/key64.dart';
import '../codec/utf8.dart' show decodeUtf8PreserveBom, encodeUtf8Strict, isValidUtf8;
import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_tables.generated.dart';

/// Resource kind key of `nv.res.text` (`TextRes::KIND`).
const Key64 nvTextResKind = TypographyTable.fontFamilyResourceKind;

/// Validates an `nv.res.text` payload and returns a zero-copy borrowed [Uint8List] view of its
/// UTF-8 bytes, or `null` on malformed alignment, lying length, non-zero pad bytes, oversized
/// length, or invalid UTF-8.
Uint8List? tryDecodeTextResBytes(Uint8List bytes) {
  if ((bytes.length & 3) != 0 || bytes.length < 4) return null;
  final byteLen = bytes[0] | (bytes[1] << 8) | (bytes[2] << 16) | (bytes[3] << 24);
  if (byteLen > nvResTextMaxBytes) return null;
  final padded = (byteLen + 3) & ~3;
  if (bytes.length != 4 + padded) return null;
  for (var i = 4 + byteLen; i < bytes.length; i++) {
    if (bytes[i] != 0) return null;
  }
  if (byteLen == 0) return Uint8List.sublistView(bytes, 4, 4);
  if (!isValidUtf8(bytes, 4, 4 + byteLen)) return null;
  return Uint8List.sublistView(bytes, 4, 4 + byteLen);
}

/// Validates and decodes an `nv.res.text` payload into a [String], or `null` if malformed.
String? tryDecodeTextRes(Uint8List bytes) {
  final slice = tryDecodeTextResBytes(bytes);
  if (slice == null) return null;
  if (slice.isEmpty) return '';
  return decodeUtf8PreserveBom(slice);
}

/// Encodes [text] into canonical `nv.res.text` bytes, or throws [ArgumentError] if UTF-8 bytes
/// exceed [nvResTextMaxBytes].
Uint8List encodeTextRes(String text) {
  final utf8 = encodeUtf8Strict(text);
  if (utf8.length > nvResTextMaxBytes) {
    throw ArgumentError.value(text.length, 'text', 'TextRes exceeds $nvResTextMaxBytes UTF-8 bytes');
  }
  final padded = (utf8.length + 3) & ~3;
  final out = Uint8List(4 + padded);
  final n = utf8.length;
  out[0] = n & 0xFF;
  out[1] = (n >>> 8) & 0xFF;
  out[2] = (n >>> 16) & 0xFF;
  out[3] = (n >>> 24) & 0xFF;
  out.setRange(4, 4 + n, utf8);
  return out;
}
