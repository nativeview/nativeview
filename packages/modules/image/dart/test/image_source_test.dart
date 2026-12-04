import 'dart:typed_data';

import 'package:nve_image_dart/nve_image_dart.dart';
import 'package:test/test.dart';

void main() {
  test('ImageTable metadata and shared media-fit values coexist cleanly', () {
    expect(ImageTable.words, 7);
    expect(ImageTable.dense, isFalse);
    expect(ImageTable.srcResourceKind, imageSrcResourceKind);
    expect(NveImageTables.all.length, 1);
    expect(NveImageTables.all.single.name, 'nve.image');

    // Shared value sets come from nve_media_fit with zero duplicate symbol collision.
    expect(NveImageFit.cover, 0);
    expect(NveImageFit.scaleDown, 4);
    expect(NveImageSampling.auto, 0);
    expect(NveImageSampling.high, 3);
  });

  test('decodeImageSource roundtrips URL and encoded bytes and rejects malformed payloads', () {
    final urlWire = encodeImageUrl('https://example.com/a.png');
    final decodedUrl = decodeImageSource(urlWire);
    expect(decodedUrl, isA<NveImageUrl>());
    expect((decodedUrl! as NveImageUrl).uri, 'https://example.com/a.png');
    expect(imageCacheKey(decodedUrl), 'https://example.com/a.png');

    final rawBytes = Uint8List.fromList([0x89, 0x50, 0x4E, 0x47, 0x0D]);
    final bytesWire = encodeImageBytes(rawBytes);
    final decodedBytes = decodeImageSource(bytesWire);
    expect(decodedBytes, isA<NveImageBytes>());
    expect((decodedBytes! as NveImageBytes).bytes, rawBytes);
    expect(imageCacheKey(decodedBytes), startsWith('bytes:'));
    expect(imageCacheKey(decodedBytes), endsWith(':5'));

    // Non-zero padding byte rejected.
    final badPad = Uint8List.fromList(bytesWire);
    badPad[badPad.length - 1] = 1;
    expect(decodeImageSource(badPad), isNull);

    // Unknown tag rejected.
    final badTag = Uint8List.fromList(bytesWire);
    badTag[0] = 2;
    expect(decodeImageSource(badTag), isNull);

    // Unaligned length rejected.
    expect(decodeImageSource(Uint8List(9)), isNull);

    // Truncated payload rejected.
    expect(decodeImageSource(Uint8List(4)), isNull);

    // Trailing bytes rejected.
    final trailing = Uint8List(urlWire.length + 4)..setAll(0, urlWire);
    expect(decodeImageSource(trailing), isNull);

    // Invalid UTF-8 URL rejected.
    final badUtf8 = Uint8List(12);
    final bd = ByteData.sublistView(badUtf8);
    bd.setUint32(0, 0, Endian.little);
    bd.setUint32(4, 2, Endian.little);
    badUtf8[8] = 0xFF;
    badUtf8[9] = 0xFE;
    expect(decodeImageSource(badUtf8), isNull);
  });
}
