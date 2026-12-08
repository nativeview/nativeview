import 'dart:typed_data';

import 'package:nativeview_segmented_control_dart/nativeview_segmented_control_dart.dart';

final class SegmentedCheck {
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

void runSegmentedControlSuite(SegmentedCheck c) {
  // Generated table + policy sanity.
  c.eq(SegmentedControlTable.eventChange, 0, 'SegmentedControlTable.eventChange');
  c.ok(nvSegmentedControlDefaultHeight == 32.0, 'defaultHeight');
  c.ok(nvSegmentedControlMinSegmentWidth == 64.0, 'minSegmentWidth');
  c.ok(nvSegmentedControlSegmentPaddingX == 12.0, 'segmentPaddingX');
  c.ok(nvSegmentedControlOuterRadius == 8.0, 'outerRadius');
  c.ok(nvSegmentedControlPillRadius == 6.0, 'pillRadius');
  c.ok(nvSegmentedControlInnerInset == 2.0, 'innerInset');
  c.eq(nvSegmentedControlDisabledOpacity, 0.5, 'disabledOpacity');
  c.eq(nvSegmentedControlTrackRgba(), NvSegmentedControlPolicy.segmentedControlTrackRgba[0], 'lightTrack');
  c.eq(nvSegmentedControlTrackRgba(dark: true), NvSegmentedControlPolicy.segmentedControlTrackRgba[1], 'darkTrack');
  c.eq(nvSegmentedControlPillRgba(), NvSegmentedControlPolicy.segmentedControlPillRgba[0], 'lightPill');
  c.eq(nvSegmentedControlPillRgba(dark: true), NvSegmentedControlPolicy.segmentedControlPillRgba[1], 'darkPill');
  c.eq(nvSegmentedControlBorderRgba(), NvSegmentedControlPolicy.segmentedControlBorderRgba[0], 'lightBorder');
  c.eq(nvSegmentedControlTextRgba(dark: true), NvSegmentedControlPolicy.segmentedControlTextRgba[1], 'darkText');
  c.eq(nvSegmentedControlAccentRgba(), NvSegmentedControlPolicy.segmentedControlAccentRgba[0], 'lightAccent');

  // Index payload codec.
  c.eq(encodeSegmentIndex(0), 0, 'encode 0');
  c.eq(encodeSegmentIndex(5), 5, 'encode 5');
  c.eq(encodeSegmentIndex(null), nvSegmentNone, 'encode null');
  c.eq(encodeSegmentIndex(-1), nvSegmentNone, 'encode -1');
  c.eq(decodeSegmentIndex(0), 0, 'decode 0');
  c.eq(decodeSegmentIndex(5), 5, 'decode 5');
  c.eq(decodeSegmentIndex(nvSegmentNone), null, 'decode none');

  // SegmentedOptions flat-word roundtrip + strict validation.
  const opts = <NvSegmentOption>[
    NvSegmentOption(value: 'day', label: 'Day'),
    NvSegmentOption(value: 'week', label: 'Week', disabled: true),
    NvSegmentOption(value: 'month', label: 'Μήνας'),
  ];
  final encoded = encodeSegmentedOptions(opts);
  c.ok(encoded != null, 'encodeSegmentedOptions non-null');
  final decoded = decodeSegmentedOptions(encoded!);
  c.ok(decoded != null && decoded.length == 3, 'decodeSegmentedOptions length');
  c.eq(decoded![0], opts[0], 'opt 0');
  c.eq(decoded[1], opts[1], 'opt 1');
  c.eq(decoded[2], opts[2], 'opt 2');
  c.eq(segmentDisabledMask(decoded), 1 << 1, 'disabledMask');

  // Empty options.
  final emptyBytes = encodeSegmentedOptions(const <NvSegmentOption>[]);
  c.eq(emptyBytes!.length, 4, 'empty bytes length');
  c.eq(decodeSegmentedOptions(emptyBytes)!.length, 0, 'empty decoded length');

  // Reject malformed buffers.
  c.eq(decodeSegmentedOptions(Uint8List(0)), null, 'reject empty');
  c.eq(decodeSegmentedOptions(Uint8List(3)), null, 'reject unaligned');
  c.eq(decodeSegmentedOptions(Uint8List(8)), null, 'reject zero count with trailing word');

  final badFlags = Uint8List.fromList(encoded);
  ByteData.sublistView(badFlags).setUint32(4, 0x02, Endian.little);
  c.eq(decodeSegmentedOptions(badFlags), null, 'reject upper flag bits');

  final badPad = Uint8List.fromList(encoded);
  badPad[15] = 0x77; // padding byte after 'day'
  c.eq(decodeSegmentedOptions(badPad), null, 'reject non-zero padding');

  final badUtf8 = Uint8List.fromList(encoded);
  badUtf8[12] = 0xFF;
  c.eq(decodeSegmentedOptions(badUtf8), null, 'reject invalid utf8');

  final trailing = Uint8List(encoded.length + 4)..setAll(0, encoded);
  c.eq(decodeSegmentedOptions(trailing), null, 'reject trailing word');

  final truncated = Uint8List.sublistView(encoded, 0, encoded.length - 4);
  c.eq(decodeSegmentedOptions(truncated), null, 'reject truncated');

  // Exceeding nvMaxSegments (33) rejected on both encode and decode.
  final tooMany = List<NvSegmentOption>.generate(
    nvMaxSegments + 1,
    (i) => NvSegmentOption(value: 'v$i', label: 'L$i'),
  );
  c.eq(encodeSegmentedOptions(tooMany), null, 'reject encode > nvMaxSegments');
  final overCount = Uint8List(4);
  ByteData.sublistView(overCount).setUint32(0, nvMaxSegments + 1, Endian.little);
  c.eq(decodeSegmentedOptions(overCount), null, 'reject decode > nvMaxSegments');

  // Exceeding nvMaxSegmentStrBytes rejected on encode.
  final overStr = 'x' * (nvMaxSegmentStrBytes + 1);
  c.eq(
    encodeSegmentedOptions(<NvSegmentOption>[NvSegmentOption(value: overStr, label: 'ok')]),
    null,
    'reject encode value > max',
  );

  // Hit-testing from normalized coordinate (LTR and RTL).
  c.eq(segmentIndexFromNorm(0.0, 3), 0, 'norm 0.0 LTR');
  c.eq(segmentIndexFromNorm(0.5, 3), 1, 'norm 0.5 LTR');
  c.eq(segmentIndexFromNorm(1.0, 3), 2, 'norm 1.0 LTR');
  c.eq(segmentIndexFromNorm(0.0, 3, isRtl: true), 2, 'norm 0.0 RTL');
  c.eq(segmentIndexFromNorm(0.99, 3, isRtl: true), 0, 'norm 0.99 RTL');
  c.eq(segmentIndexFromNorm(double.nan, 3), null, 'norm NaN');
  c.eq(segmentIndexFromNorm(0.5, 0), null, 'norm count 0');

  // Keyboard navigation skips disabled segment 1 and wraps in LTR & RTL.
  const mask = 1 << 1;
  c.eq(resolveSegmentNavKey('ArrowRight', 0, mask, 3), 2, 'LTR ArrowRight skips 1');
  c.eq(resolveSegmentNavKey('ArrowRight', 2, mask, 3), 0, 'LTR ArrowRight wraps');
  c.eq(resolveSegmentNavKey('ArrowLeft', 0, mask, 3), 2, 'LTR ArrowLeft wraps');
  c.eq(resolveSegmentNavKey('ArrowLeft', 0, mask, 3, isRtl: true), 2, 'RTL ArrowLeft advances');
  c.eq(resolveSegmentNavKey('ArrowRight', 0, mask, 3, isRtl: true), 2, 'RTL ArrowRight retreats');
  c.eq(resolveSegmentNavKey('Home', 2, 1 << 0, 3), 1, 'Home skips disabled 0');
  c.eq(resolveSegmentNavKey('End', 0, 1 << 2, 3), 1, 'End skips disabled 2');
  c.eq(resolveSegmentNavKey('ArrowRight', 0, 0x7, 3), null, 'all disabled returns null');

  // Style resolution (light/dark, tint contrast, explicitZeroRadius, opacity).
  final light = resolveSegmentedControlStyle();
  c.eq(light.outerRadius, nvSegmentedControlOuterRadius, 'default outerRadius');
  c.eq(light.pillRadius, nvSegmentedControlPillRadius, 'default pillRadius');
  c.eq(light.opacity, 1.0, 'default opacity');
  final dark = resolveSegmentedControlStyle(dark: true, disabled: true);
  c.eq(dark.trackRgba, nvSegmentedControlTrackRgba(dark: true), 'dark track');
  c.eq(dark.pillRgba, nvSegmentedControlPillRgba(dark: true), 'dark pill');
  c.eq(dark.opacity, nvSegmentedControlDisabledOpacity, 'disabled opacity');
  final tinted = resolveSegmentedControlStyle(tintRgba: 0xFFEB6325, explicitZeroRadius: true);
  c.eq(tinted.pillRgba, 0xFFEB6325, 'tinted pill');
  c.eq(tinted.selectedTextRgba, 0xFFFFFFFF, 'white text on dark blue tint');
  c.eq(tinted.outerRadius, 0.0, 'explicit zero outerRadius');
  c.eq(tinted.pillRadius, 0.0, 'explicit zero pillRadius');
  final explicitOp = resolveSegmentedControlStyle(disabled: true, explicitOpacity: 0.3);
  c.eq(explicitOp.opacity, 0.3, 'explicit opacity overrides disabled');
}
