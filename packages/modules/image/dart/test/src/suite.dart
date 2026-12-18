import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show constId, xxh64;
import 'package:nativeview_image_dart/nativeview_image_dart.dart';

final class ImageCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = [];

  void eq(Object? actual, Object? expected, String label) {
    if (actual == expected) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected $expected, got $actual');
    }
  }

  void ok(bool cond, String label) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add('$label: assertion failed');
    }
  }
}

void runImageSuite(ImageCheck c) {
  // Generated table metadata + shared media-fit values coexist with zero collisions.
  c.eq(ImageTable.words, 13, 'ImageTable.words');
  c.eq(ImageTable.dense, false, 'ImageTable.dense');
  c.eq(ImageTable.srcResourceKind, imageSrcResourceKind, 'imageSrcResourceKind uses ImageTable');
  c.eq(ImageTable.srcResourceKind, constId('nv.res.image_src'), 'imageSrcResourceKind hash');
  c.eq(NvImageTables.all.length, 1, 'NvImageTables.all.length');
  c.eq(NvImageTables.all.single.name, 'nv.image', 'NvImageTables.all.single.name');

  c.eq(NvImageFit.cover, 0, 'NvImageFit.cover');
  c.eq(NvImageFit.scaleDown, 4, 'NvImageFit.scaleDown');
  c.eq(NvImageSampling.auto, 0, 'NvImageSampling.auto');
  c.eq(NvImageSampling.high, 3, 'NvImageSampling.high');

  // URL roundtrip.
  final urlWire = encodeImageUrl('https://example.com/a.png');
  final decodedUrl = decodeImageSource(urlWire);
  c.ok(decodedUrl is NvImageUrl, 'decodedUrl type');
  if (decodedUrl is NvImageUrl) {
    c.eq(decodedUrl.uri, 'https://example.com/a.png', 'decodedUrl.uri');
    c.eq(imageCacheKey(decodedUrl), 'https://example.com/a.png', 'decodedUrl cache key');
  }

  // Empty URL ([0, 0]) and empty EncodedBytes ([1, 0]) both decode and have distinct cache keys.
  final emptyUrlWire = encodeImageUrl('');
  c.eq(emptyUrlWire.length, 8, 'empty URL wire length');
  final emptyUrl = decodeImageSource(emptyUrlWire);
  c.ok(emptyUrl is NvImageUrl && emptyUrl.uri.isEmpty, 'empty URL decode');

  final emptyBytesWire = encodeImageBytes(Uint8List(0));
  c.eq(emptyBytesWire.length, 8, 'empty bytes wire length');
  final emptyBytes = decodeImageSource(emptyBytesWire);
  c.ok(emptyBytes is NvImageBytes && emptyBytes.bytes.isEmpty, 'empty bytes decode');
  if (emptyUrl != null && emptyBytes != null) {
    c.eq(imageCacheKey(emptyUrl), '', 'empty URL cache key');
    c.eq(imageCacheKey(emptyBytes), 'bytes:ef46db3751d8e999:0', 'empty bytes exact XXH64 key');
    c.ok(imageCacheKey(emptyUrl) != imageCacheKey(emptyBytes), 'empty URL vs bytes distinct keys');
  }

  // Encoded bytes roundtrip + exact XXH64 hash equality.
  final rawBytes = Uint8List.fromList([0x89, 0x50, 0x4E, 0x47, 0x0D]);
  final bytesWire = encodeImageBytes(rawBytes);
  final decodedBytes = decodeImageSource(bytesWire);
  c.ok(decodedBytes is NvImageBytes, 'decodedBytes type');
  if (decodedBytes is NvImageBytes) {
    c.eq(decodedBytes.bytes.length, rawBytes.length, 'decodedBytes length');
    for (var i = 0; i < rawBytes.length; i++) {
      c.eq(decodedBytes.bytes[i], rawBytes[i], 'decodedBytes[$i]');
    }
    final h = xxh64(rawBytes);
    final hi = h.hi.toRadixString(16).padLeft(8, '0');
    final lo = h.lo.toRadixString(16).padLeft(8, '0');
    c.eq(imageCacheKey(decodedBytes), 'bytes:$hi$lo:5', 'exact XXH64 cache key');
  }

  // Non-zero padding rejected on BOTH URLs and EncodedBytes.
  final badUrlPad = Uint8List.fromList(urlWire);
  badUrlPad[badUrlPad.length - 1] = 1;
  c.eq(decodeImageSource(badUrlPad), null, 'non-zero URL padding rejected');

  final badBytesPad = Uint8List.fromList(bytesWire);
  badBytesPad[badBytesPad.length - 1] = 1;
  c.eq(decodeImageSource(badBytesPad), null, 'non-zero bytes padding rejected');

  // Unknown tag, unaligned, truncated, trailing, invalid UTF-8 rejected.
  final badTag = Uint8List.fromList(bytesWire)..[0] = 2;
  c.eq(decodeImageSource(badTag), null, 'unknown tag rejected');
  c.eq(decodeImageSource(Uint8List(9)), null, 'unaligned rejected');
  c.eq(decodeImageSource(Uint8List(4)), null, 'truncated rejected');
  final trailing = Uint8List(urlWire.length + 4)..setAll(0, urlWire);
  c.eq(decodeImageSource(trailing), null, 'trailing bytes rejected');

  final badUtf8 = Uint8List(12);
  final bdUtf8 = ByteData.sublistView(badUtf8);
  bdUtf8.setUint32(0, 0, Endian.little);
  bdUtf8.setUint32(4, 2, Endian.little);
  badUtf8[8] = 0xFF;
  badUtf8[9] = 0xFE;
  c.eq(decodeImageSource(badUtf8), null, 'invalid UTF-8 URL rejected');

  // Oversized URL (> 256 KiB), oversized EncodedBytes (> 32 MiB), and 0xFFFF_FFFF overflow guard.
  Uint8List headerOnly(int tag, int len) {
    final buf = Uint8List(8);
    final bd = ByteData.sublistView(buf);
    bd.setUint32(0, tag, Endian.little);
    bd.setUint32(4, len, Endian.little);
    return buf;
  }

  c.eq(decodeImageSource(headerOnly(0, 256 * 1024 + 1)), null, 'oversized URL > 256 KiB rejected');
  c.eq(decodeImageSource(headerOnly(1, 32 * 1024 * 1024 + 1)), null, 'oversized bytes > 32 MiB rejected');
  c.eq(decodeImageSource(headerOnly(0, 0xFFFFFFFF)), null, '0xFFFFFFFF URL overflow rejected');
  c.eq(decodeImageSource(headerOnly(1, 0xFFFFFFFF)), null, '0xFFFFFFFF bytes overflow rejected');
}
