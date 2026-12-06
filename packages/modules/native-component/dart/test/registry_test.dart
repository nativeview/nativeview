import 'dart:typed_data';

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

  test('props copy, absent, empty and over cap', () {
    final src = Uint8List.fromList([1, 2, 3]);
    final copy = nvNativeComponentProps(src);
    expect(copy, [1, 2, 3]);
    src[0] = 9;
    expect(copy[0], 1, reason: 'a copy outlives the frame payload');
    expect(nvNativeComponentProps(null), isEmpty);
    expect(nvNativeComponentProps(Uint8List(0)), isEmpty);
    expect(nvNativeComponentProps(Uint8List(maxProps)).length, maxProps);
    expect(nvNativeComponentProps(Uint8List(maxProps + 1)), isEmpty);
  });

  test('table mirror keys', () {
    expect(NativeComponentTable.words, 3);
    expect(NativeComponentTable.dense, isFalse);
  });
}
