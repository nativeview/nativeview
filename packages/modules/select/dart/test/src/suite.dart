import 'dart:typed_data';

import 'package:nativeview_select_dart/nativeview_select_dart.dart';

final class SelectCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void eq<T>(T actual, T expected, String label) {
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
      failures.add('$label: expected true');
    }
  }
}

void runSelectSuite(SelectCheck c) {
  // Generated table + policy sanity.
  c.eq(SelectTable.words, 10, 'SelectTable.words');
  c.eq(SelectTable.eventChange, 0, 'SelectTable.eventChange');
  c.ok(nvSelectDefaultWidth == 180.0, 'defaultWidth');
  c.ok(nvSelectDefaultHeight == 36.0, 'defaultHeight');
  c.ok(nvSelectMinWidth == 64.0, 'minWidth');
  c.ok(nvSelectCornerRadius == 6.0, 'cornerRadius');
  c.ok(nvSelectPaddingX == 10.0, 'paddingX');
  c.ok(nvSelectChevronSize == 14.0, 'chevronSize');
  c.eq(nvSelectDisabledOpacity, 0.5, 'disabledOpacity');
  c.eq(nvSelectDefaultBgRgba, NvSelectPolicy.selectBgRgba, 'bgRgba');
  c.eq(nvSelectDefaultBorderRgba, NvSelectPolicy.selectBorderRgba, 'borderRgba');
  c.eq(nvSelectDefaultTextRgba, NvSelectPolicy.selectTextRgba, 'textRgba');
  c.eq(nvSelectDefaultPlaceholderRgba, NvSelectPolicy.selectPlaceholderRgba, 'placeholderRgba');
  c.eq(nvSelectDefaultTintRgba, NvSelectPolicy.selectTintRgba, 'tintRgba');

  // Index payload codec.
  c.eq(encodeSelectIndex(0), 0, 'encode 0');
  c.eq(encodeSelectIndex(42), 42, 'encode 42');
  c.eq(encodeSelectIndex(null), nvSelectNone, 'encode null');
  c.eq(encodeSelectIndex(-1), nvSelectNone, 'encode -1');
  c.eq(decodeSelectIndex(0), 0, 'decode 0');
  c.eq(decodeSelectIndex(42), 42, 'decode 42');
  c.eq(decodeSelectIndex(nvSelectNone), null, 'decode none');

  // SelectOptions flat-word roundtrip + strict validation.
  const opts = <NvSelectOption>[
    NvSelectOption(value: 'a', label: 'Alpha'),
    NvSelectOption(value: 'b', label: 'Beta', disabled: true),
    NvSelectOption(value: 'c', label: 'Γάμμα'),
  ];
  final encoded = encodeSelectOptions(opts);
  c.ok(encoded != null, 'encodeSelectOptions non-null');
  final decoded = decodeSelectOptions(encoded!);
  c.ok(decoded != null && decoded.length == 3, 'decodeSelectOptions length');
  c.eq(decoded![0], opts[0], 'opt 0');
  c.eq(decoded[1], opts[1], 'opt 1');
  c.eq(decoded[2], opts[2], 'opt 2');

  // Empty options.
  final emptyBytes = encodeSelectOptions(const <NvSelectOption>[]);
  c.eq(emptyBytes!.length, 4, 'empty bytes length');
  c.eq(decodeSelectOptions(emptyBytes)!.length, 0, 'empty decoded length');

  // Reject malformed buffers.
  c.eq(decodeSelectOptions(Uint8List(0)), null, 'reject empty');
  c.eq(decodeSelectOptions(Uint8List(3)), null, 'reject unaligned');

  final badFlags = Uint8List.fromList(encoded);
  ByteData.sublistView(badFlags).setUint32(4, 0x02, Endian.little);
  c.eq(decodeSelectOptions(badFlags), null, 'reject upper flag bits');

  final badPad = Uint8List.fromList(encoded);
  badPad[13] = 0x42; // padding byte after 'a'
  c.eq(decodeSelectOptions(badPad), null, 'reject non-zero padding');

  final badUtf8 = Uint8List.fromList(encoded);
  badUtf8[12] = 0xFF;
  c.eq(decodeSelectOptions(badUtf8), null, 'reject invalid utf8');

  final trailing = Uint8List(encoded.length + 4)..setAll(0, encoded);
  c.eq(decodeSelectOptions(trailing), null, 'reject trailing word');

  final truncated = Uint8List.sublistView(encoded, 0, encoded.length - 4);
  c.eq(decodeSelectOptions(truncated), null, 'reject truncated');

  // Style resolution & explicitZeroRadius.
  final defStyle = resolveSelectStyle();
  c.eq(defStyle.radius, nvSelectCornerRadius, 'default radius');
  c.eq(defStyle.opacity, 1.0, 'default opacity');
  final zeroRad = resolveSelectStyle(explicitZeroRadius: true, disabled: true);
  c.eq(zeroRad.radius, 0.0, 'explicit zero radius');
  c.eq(zeroRad.opacity, nvSelectDisabledOpacity, 'disabled opacity');
  final explicitOp = resolveSelectStyle(disabled: true, explicitOpacity: 0.25);
  c.eq(explicitOp.opacity, 0.25, 'explicit opacity overrides disabled');
  c.ok(explicitOp.hasExplicitOpacity, 'hasExplicitOpacity');
}
