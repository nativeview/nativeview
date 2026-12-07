import 'dart:typed_data';

import 'package:nativeview_native_component_dart/nativeview_native_component_dart.dart';
import 'package:test/test.dart';

import 'rating_card_codec.dart';

void main() {
  const maxName = NvNativeComponentPolicy.nativeComponentMaxNameBytes;
  const maxProps = NvNativeComponentPolicy.nativeComponentMaxPropsBytes;

  test('register, replace, unregister', () {
    final r = NvNativeComponentRegistry<String>()..register('RNGauge', 'a');
    expect(r.find('RNGauge'), 'a');
    r.register('RNGauge', 'b');
    expect(r.find('RNGauge'), 'b');
    expect(r.find('rngauge'), isNull, reason: 'names are case-sensitive');
    r.unregister('RNGauge');
    expect(r.find('RNGauge'), isNull);
  });

  test('name cap counts UTF-8 bytes, not UTF-16 units', () {
    final r = NvNativeComponentRegistry<int>();
    final atCap = 'x' * maxName;
    final overCap = 'x' * (maxName + 1);
    // 'é' is 2 UTF-8 bytes: maxName / 2 + 1 of them exceed the cap with fewer code units.
    final multiByte = 'é' * (maxName ~/ 2 + 1);
    r
      ..register(atCap, 1)
      ..register(overCap, 2)
      ..register(multiByte, 3);
    expect(r.find(atCap), 1);
    expect(r.find(overCap), isNull);
    expect(multiByte.length, lessThanOrEqualTo(maxName));
    expect(r.find(multiByte), isNull);
  });

  test('placeholder label', () {
    expect(nvNativeComponentPlaceholderLabel('Foo'), 'Unregistered native component: Foo');
    expect(nvNativeComponentPlaceholderLabel(''), 'Unregistered native component: ');
  });

  test('props copy, absent, empty, malformed framing/padding and over cap', () {
    final src = nvNativeComponentEncodePropsWords(Uint8List.fromList([1, 2, 3]));
    final copy = nvNativeComponentProps(src);
    expect(copy, [1, 2, 3]);
    src[4] = 9;
    expect(copy[0], 1, reason: 'a copy outlives the frame payload');
    expect(nvNativeComponentProps(null), isEmpty);
    expect(nvNativeComponentProps(Uint8List(0)), isEmpty);

    // Truncated < 4 bytes.
    for (final n in [1, 2, 3]) {
      expect(nvNativeComponentProps(Uint8List(n)), isEmpty, reason: 'truncated $n B rejected');
    }

    // Unaligned lengths (5, 6, 7 bytes).
    for (final n in [5, 6, 7]) {
      final unaligned = Uint8List(n);
      ByteData.sublistView(unaligned).setUint32(0, 1, Endian.little);
      expect(nvNativeComponentProps(unaligned), isEmpty, reason: 'unaligned $n B rejected');
    }

    // len == 0.
    expect(nvNativeComponentProps(Uint8List(4)), isEmpty, reason: 'len == 0 returns empty');
    expect(nvNativeComponentProps(Uint8List(8)), isEmpty, reason: 'len == 0 with trailing word rejected');

    // len > maxProps (matching buffer + high-bit / u32 max headers).
    final overCapLen = maxProps + 1;
    final overCapPadded = (overCapLen + 3) & ~3;
    final overCapBuf = Uint8List(4 + overCapPadded);
    ByteData.sublistView(overCapBuf).setUint32(0, overCapLen, Endian.little);
    expect(nvNativeComponentProps(overCapBuf), isEmpty, reason: 'over-cap len rejected');
    for (final badLen in [overCapLen, 0x80000000, 0xFFFFFFFF]) {
      final hdr = Uint8List(8);
      ByteData.sublistView(hdr).setUint32(0, badLen, Endian.little);
      expect(nvNativeComponentProps(hdr), isEmpty, reason: 'malformed header $badLen rejected');
    }

    // Mismatched payload length: short payload and trailing extra word.
    final shortPayload = Uint8List(8);
    ByteData.sublistView(shortPayload).setUint32(0, 8, Endian.little);
    expect(nvNativeComponentProps(shortPayload), isEmpty, reason: 'short payload rejected');

    final trailingWord = Uint8List(12);
    ByteData.sublistView(trailingWord).setUint32(0, 2, Endian.little);
    trailingWord[4] = 0xAA;
    trailingWord[5] = 0xBB;
    expect(nvNativeComponentProps(trailingWord), isEmpty, reason: 'trailing word rejected');

    final badPad = nvNativeComponentEncodePropsWords(Uint8List.fromList([1, 2]))..[7] = 0xFF;
    expect(nvNativeComponentProps(badPad), isEmpty, reason: 'non-zero padding is rejected');
    expect(nvNativeComponentProps(nvNativeComponentEncodePropsWords(Uint8List(maxProps))).length, maxProps);
    expect(nvNativeComponentEncodePropsWords(Uint8List(maxProps + 1)), isEmpty);
  });

  test('table mirror keys', () {
    expect(NativeComponentTable.words, 3);
    expect(NativeComponentTable.dense, isFalse);
  });

  test('RatingCard RN dogfood factory decodes NvBinValue props and encodes onRate', () {
    final registry = NvNativeComponentRegistry<String Function(Uint8List)>()
      ..register('RatingCard', decodeRatingCardSummary);
    final factory = registry.find('RatingCard')!;

    final propsCopy = nvNativeComponentProps(encodeRatingCardPropsWords(
      title: 'Release Readiness',
      rating: 4,
      interactive: true,
      variant: 'compact',
      accentColor: 0xFF0B9EF5,
      highlightOpacity: 0.75,
    ));
    expect(
      factory(propsCopy),
      'Release Readiness [4/5] compact interactive accent=ff0b9ef5 opacity=0.75',
    );

    final fields = decodeRatingCardRateEvent(encodeRatingCardRateEvent(5, 4, 'dart'));
    expect(fields, {'rating': 5, 'previousRating': 4, 'source': 'dart'});
  });
}
