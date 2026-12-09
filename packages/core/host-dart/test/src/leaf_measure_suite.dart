import 'dart:convert' show utf8;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

void runLeafMeasure(Check c) {
  // rowBits and rowStr decode packed words and UTF-8 slab safely.
  final slab = Uint8List.fromList(utf8.encode('Hello World'));
  final words = Uint32List.fromList(<int>[0, 5, 6, 5, 0x0000_000A]);
  final input = NvLeafMeasureInput(
    nodeId: 7,
    flags: nvLeafMeasureFontSizeExplicit | nvLeafMeasureFontWeightExplicit,
    fontSize: 16.0,
    fontWeight: 700,
    rowWords: words,
    textSlab: slab,
  );
  final labelSpec = FieldSpec(
    0,
    FieldKind.str,
    shift: 0,
    bits: 32,
    opt: OptEncoding.required,
    valWord: 0xFF,
    explicitBit: 0xFF,
    inherits: false,
  );
  final secondSpec = FieldSpec(
    2,
    FieldKind.str,
    shift: 0,
    bits: 32,
    opt: OptEncoding.required,
    valWord: 0xFF,
    explicitBit: 0xFF,
    inherits: false,
  );
  final oobStrSpec = FieldSpec(
    9,
    FieldKind.str,
    shift: 0,
    bits: 32,
    opt: OptEncoding.required,
    valWord: 0xFF,
    explicitBit: 0xFF,
    inherits: false,
  );
  final bitsSpec = FieldSpec(
    4,
    FieldKind.enumeration,
    shift: 1,
    bits: 3,
    opt: OptEncoding.required,
    valWord: 0xFF,
    explicitBit: 0xFF,
    inherits: false,
  );

  c.that(!input.hasVisualChildren, 'hasVisualChildren false');
  c.that(input.hasExplicitFontSize, 'hasExplicitFontSize true');
  c.that(input.hasExplicitFontWeight, 'hasExplicitFontWeight true');
  c.eq(input.rowStr(labelSpec), 'Hello', 'rowStr(labelSpec)');
  c.eq(input.rowStr(secondSpec), 'World', 'rowStr(secondSpec)');
  c.eq(input.rowStr(oobStrSpec), '', 'rowStr(oobStrSpec)');
  c.eq(input.rowBits(bitsSpec), 5, 'rowBits(bitsSpec)');

  // measureFixedBox and measureClampedBox honor visual children, padding/border, known & avail space.
  final withKids = NvLeafMeasureInput(flags: nvLeafMeasureHasVisualChildren);
  c.eq(withKids.measureFixedBox(44.0, 24.0), null, 'measureFixedBox skips nodes with visual children');
  c.eq(withKids.measureClampedBox(160.0, 36.0, minWidth: 100.0), null, 'measureClampedBox skips nodes with visual children');

  final padded = NvLeafMeasureInput(paddingX: 8.0, paddingY: 4.0, borderWidth: 1.0);
  c.eq(padded.measureFixedBox(44.0, 24.0), const NvLeafMeasureSize(34.0, 18.0), 'measureFixedBox subtracts padding & border');

  final known = NvLeafMeasureInput(knownWidth: 120.0, knownHeight: 40.0);
  c.eq(known.measureFixedBox(44.0, 24.0), const NvLeafMeasureSize(120.0, 40.0), 'measureFixedBox honors known size');

  final clampedDef = NvLeafMeasureInput(availWidthKind: nvAvailSpaceDefinite, availWidth: 110.0);
  c.eq(clampedDef.measureClampedBox(180.0, 36.0, minWidth: 64.0), const NvLeafMeasureSize(110.0, 36.0), 'measureClampedBox definite');

  final clampedMin = NvLeafMeasureInput(availWidthKind: nvAvailSpaceMinContent);
  c.eq(clampedMin.measureClampedBox(180.0, 36.0, minWidth: 64.0), const NvLeafMeasureSize(64.0, 36.0), 'measureClampedBox minContent');

  final clampedMax = NvLeafMeasureInput(availWidthKind: nvAvailSpaceMaxContent);
  c.eq(clampedMax.measureClampedBox(180.0, 36.0, minWidth: 64.0), const NvLeafMeasureSize(180.0, 36.0), 'measureClampedBox maxContent');
}
