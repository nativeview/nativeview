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
  c.eq(SelectTable.words, 12, 'SelectTable.words');
  c.eq(SelectTable.eventChange, 0, 'SelectTable.eventChange');
  c.ok(nvSelectDefaultHeight == 36.0, 'defaultHeight');
  c.ok(nvSelectMinWidth == 64.0, 'minWidth');
  c.ok(nvSelectCornerRadius == 6.0, 'cornerRadius');
  c.ok(nvSelectPaddingX == 10.0, 'paddingX');
  c.ok(nvSelectChevronSize == 14.0, 'chevronSize');
  c.ok(nvSelectChevronGap == 6.0, 'chevronGap');
  c.ok(nvSelectFontSize == 14.0, 'fontSize');
  // Content-sized trigger: label + padding + chevron + gap, floored at the minimum width.
  c.ok(nvSelectPreferredTriggerWidth(0.0) == nvSelectMinWidth, 'preferredWidth floor');
  c.ok(nvSelectPreferredTriggerWidth(100.0) == 140.0, 'preferredWidth label');
  c.ok(nvSelectPreferredTriggerWidth(100.0, paddingX: 32.0, borderWidth: 2.0) == 156.0, 'preferredWidth explicit padding');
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

  // Empty count with trailing words must be rejected.
  c.eq(decodeSelectOptions(Uint8List(8)), null, 'reject zero count with trailing word');

  // Count exceeding nvMaxSelectOptions (2049) must be rejected on both encode and decode.
  final tooManyOpts = List<NvSelectOption>.generate(
    nvMaxSelectOptions + 1,
    (i) => NvSelectOption(value: 'v$i', label: 'L$i'),
  );
  c.eq(encodeSelectOptions(tooManyOpts), null, 'reject encode count > nvMaxSelectOptions');
  final overCountBytes = Uint8List(4);
  ByteData.sublistView(overCountBytes).setUint32(0, nvMaxSelectOptions + 1, Endian.little);
  c.eq(decodeSelectOptions(overCountBytes), null, 'reject decode count > nvMaxSelectOptions');

  // String byte length exceeding nvMaxSelectStrBytes (1025) must be rejected on encode and decode.
  final overStr = 'x' * (nvMaxSelectStrBytes + 1);
  c.eq(
    encodeSelectOptions(<NvSelectOption>[NvSelectOption(value: overStr, label: 'ok')]),
    null,
    'reject encode value > nvMaxSelectStrBytes',
  );
  c.eq(
    encodeSelectOptions(<NvSelectOption>[NvSelectOption(value: 'ok', label: overStr)]),
    null,
    'reject encode label > nvMaxSelectStrBytes',
  );
  const overValLen = nvMaxSelectStrBytes + 1;
  const overValPadded = (overValLen + 3) & ~3;
  final overLenBuf = Uint8List(4 + 12 + overValPadded);
  final overLenView = ByteData.sublistView(overLenBuf);
  overLenView.setUint32(0, 1, Endian.little); // count = 1
  overLenView.setUint32(4, 0, Endian.little); // flags = 0
  overLenView.setUint32(8, overValLen, Endian.little); // valueLen = 1025
  overLenView.setUint32(12, 0, Endian.little); // labelLen = 0
  overLenBuf.fillRange(16, 16 + overValLen, 0x61); // 'a'
  c.eq(decodeSelectOptions(overLenBuf), null, 'reject decode byteLen > nvMaxSelectStrBytes');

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
  final darkScheme = resolveSelectStyle(dark: true);
  c.eq(darkScheme.bgRgba, nvSelectDarkBgRgba, 'dark scheme default background');
  c.eq(darkScheme.borderRgba, nvSelectDarkBorderRgba, 'dark scheme default border');
  c.eq(darkScheme.textRgba, nvSelectDarkTextRgba, 'dark scheme default text');
  c.eq(darkScheme.chevronRgba, nvSelectDarkTextRgba, 'dark scheme untinted chevron matches light text');
  final lightOnDark = resolveSelectStyle(visBackgroundRgba: nvSelectDarkBgRgba, explicitTextRgba: 0xFFF9F5F1);
  c.eq(lightOnDark.bgRgba, nvSelectDarkBgRgba, 'explicit dark background preserved');
  c.eq(lightOnDark.chevronRgba, 0xFFF9F5F1, 'chevron inherits explicit light text on dark surface');
  final tintedDark = resolveSelectStyle(
    visBackgroundRgba: nvSelectDarkBgRgba,
    explicitTextRgba: 0xFFF9F5F1,
    tintRgba: 0xFFEB6325,
  );
  c.eq(tintedDark.chevronRgba, 0xFFEB6325, 'explicit tint overrides text color for chevron');
  final translucentPopup = resolveSelectPopupBgRgba(0x802B1E10, dark: true, resolvedTextRgba: 0xFFF9F5F1);
  c.eq((translucentPopup >>> 24) & 0xFF, 0xFF, 'translucent popup background composites to opaque');
}
