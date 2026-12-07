import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_native_component_dart/nativeview_native_component_dart.dart';
import 'package:test/test.dart';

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

  test('props copy, absent, empty, malformed padding and over cap', () {
    final src = nvNativeComponentEncodePropsWords(Uint8List.fromList([1, 2, 3]));
    final copy = nvNativeComponentProps(src);
    expect(copy, [1, 2, 3]);
    src[4] = 9;
    expect(copy[0], 1, reason: 'a copy outlives the frame payload');
    expect(nvNativeComponentProps(null), isEmpty);
    expect(nvNativeComponentProps(Uint8List(0)), isEmpty);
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
    String decodeSummary(Uint8List bytes) {
      var title = 'RatingCard';
      var rating = 3;
      var maxRating = 5;
      var interactive = true;
      var variant = 'detailed';
      final r = BinReader(bytes);
      r.readMapScope((count) {
        for (var i = 0; i < count; i++) {
          switch (r.readMapKey()) {
            case 'title':
              title = r.readStr();
            case 'rating':
              rating = r.readI64();
            case 'maxRating':
              maxRating = r.readI64();
            case 'interactive':
              interactive = r.readBool();
            case 'variant':
              variant = r.readStr();
            default:
              r.skipValue();
          }
        }
      });
      return '$title [$rating/$maxRating] $variant ${interactive ? 'interactive' : 'readonly'}';
    }

    final registry = NvNativeComponentRegistry<String Function(Uint8List)>()
      ..register('RatingCard', decodeSummary);
    final factory = registry.find('RatingCard')!;

    final pw = BinWriter();
    final pm = pw.beginMap(5);
    pw
      ..writeMapKey('title')
      ..writeStr('Release Readiness')
      ..writeMapKey('rating')
      ..writeI64(4)
      ..writeMapKey('maxRating')
      ..writeI64(5)
      ..writeMapKey('interactive')
      ..writeBool(true)
      ..writeMapKey('variant')
      ..writeStr('compact')
      ..end(pm);
    final propsCopy = nvNativeComponentProps(nvNativeComponentEncodePropsWords(pw.toBytes()));
    expect(factory(propsCopy), 'Release Readiness [4/5] compact interactive');

    final ew = BinWriter();
    final em = ew.beginMap(3);
    ew
      ..writeMapKey('rating')
      ..writeI64(5)
      ..writeMapKey('previousRating')
      ..writeI64(4)
      ..writeMapKey('source')
      ..writeStr('dart')
      ..end(em);
    final evReader = BinReader(ew.toBytes());
    final fields = <String, Object>{};
    evReader.readMapScope((count) {
      for (var i = 0; i < count; i++) {
        final key = evReader.readMapKey();
        fields[key] = key == 'source' ? evReader.readStr() : evReader.readI64();
      }
    });
    expect(fields, {'rating': 5, 'previousRating': 4, 'source': 'dart'});
  });
}
