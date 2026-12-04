/// Wire codec for `FlatResource` `nve.res.image_src` (Rust `nve_image::ImageSrc`).
library;

import 'dart:convert' show utf8;
import 'dart:typed_data';

import 'package:nve_host/nve_host.dart'
    show BinCodecException, BinReader, Key64, isValidUtf8, xxh64;

import 'nve_image_tables.generated.dart' show ImageTable;

/// Canonical `FlatResource` kind key for `ImageSrc` payloads (`nve.res.image_src`).
const Key64 imageSrcResourceKind = ImageTable.srcResourceKind;

/// Decoded `nve.res.image_src` payload (Rust `nve_image::ImageSrc`).
sealed class NveImageSource {
  const NveImageSource();
}

/// `ImageSrc::Url` (tag 0).
final class NveImageUrl extends NveImageSource {
  const NveImageUrl(this.uri);
  final String uri;
}

/// `ImageSrc::EncodedBytes` (tag 1). [bytes] borrows the input buffer; copy if outliving the frame.
final class NveImageBytes extends NveImageSource {
  const NveImageBytes(this.bytes);
  final Uint8List bytes;
}

/// Stable cache key matching C++ `nve::image::image_cache_key`: the URL itself, or
/// `bytes:<xxh64 hex>:<len>` for inline encoded bytes.
String imageCacheKey(NveImageSource source) => switch (source) {
      NveImageUrl(:final uri) => uri,
      NveImageBytes(:final bytes) => () {
          final h = xxh64(bytes);
          final hi = h.hi.toRadixString(16).padLeft(8, '0');
          final lo = h.lo.toRadixString(16).padLeft(8, '0');
          return 'bytes:$hi$lo:${bytes.length}';
        }(),
    };

/// Decodes `FlatResource` `nve.res.image_src` (`u32 tag, u32 byte_len, payload zero-padded to 4 B`);
/// returns `null` for an unknown tag, invalid UTF-8 URL, non-zero padding, unaligned buffer,
/// truncation, or trailing bytes.
NveImageSource? decodeImageSource(Uint8List payload) {
  if (payload.length < 8 || (payload.length & 3) != 0) {
    return null;
  }
  final r = BinReader(payload);
  try {
    final tag = r.u32();
    final len = r.u32();
    final maxLen = switch (tag) {
      0 => 256 * 1024,
      1 => 32 * 1024 * 1024,
      _ => -1,
    };
    if (maxLen < 0 || len > maxLen) {
      return null;
    }
    final padded = (len + 3) & ~3;
    final raw = r.take(padded);
    if (!r.isAtEnd) {
      return null;
    }
    for (var i = len; i < padded; i++) {
      if (raw[i] != 0) {
        return null;
      }
    }
    final bytes = Uint8List.sublistView(raw, 0, len);
    return switch (tag) {
      0 => isValidUtf8(bytes) ? NveImageUrl(utf8.decode(bytes)) : null,
      1 => NveImageBytes(bytes),
      _ => null,
    };
  } on BinCodecException {
    return null;
  }
}

/// Encodes a URL into the canonical `nve.res.image_src` wire format (tag 0).
Uint8List encodeImageUrl(String uri) => _encodeTagged(0, Uint8List.fromList(utf8.encode(uri)));

/// Encodes inline image bytes into the canonical `nve.res.image_src` wire format (tag 1).
Uint8List encodeImageBytes(Uint8List bytes) => _encodeTagged(1, bytes);

Uint8List _encodeTagged(int tag, Uint8List payload) {
  final padded = (payload.length + 3) & ~3;
  final out = Uint8List(8 + padded);
  final bd = ByteData.sublistView(out);
  bd.setUint32(0, tag, Endian.little);
  bd.setUint32(4, payload.length, Endian.little);
  out.setRange(8, 8 + payload.length, payload);
  return out;
}
