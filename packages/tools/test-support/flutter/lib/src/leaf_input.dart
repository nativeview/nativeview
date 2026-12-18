/// [NvLeafMeasureInput] builder for host intrinsic leaf-measurer tests.
library;

import 'dart:convert' show utf8;
import 'dart:typed_data';

import 'package:nativeview_flutter/nativeview_flutter.dart';

/// [NvLeafMeasureInput] for a leaf whose table row ([words] long) carries [strs] (UTF-8 in the text
/// slab) and [bits] (packed into their words), at max-content size unless overridden.
NvLeafMeasureInput leafMeasureInput(
  int words, {
  Map<FieldSpec, String> strs = const <FieldSpec, String>{},
  Map<FieldSpec, int> bits = const <FieldSpec, int>{},
  int flags = 0,
  int availWidthKind = nvAvailSpaceMaxContent,
  double availWidth = double.nan,
  double knownWidth = double.nan,
  double knownHeight = double.nan,
  double paddingX = 0.0,
  double paddingY = 0.0,
  double borderWidth = 0.0,
  double fontSize = 14.0,
  int fontWeight = 400,
}) {
  final row = Uint32List(words);
  final slab = BytesBuilder(copy: false);
  for (final MapEntry(key: spec, value: text) in strs.entries) {
    final bytes = utf8.encode(text);
    row[spec.word] = slab.length;
    row[spec.word + 1] = bytes.length;
    slab.add(bytes);
  }
  for (final MapEntry(key: spec, value: value) in bits.entries) {
    final mask = spec.bits >= 32 ? 0xFFFFFFFF : (1 << spec.bits) - 1;
    row[spec.word] = (row[spec.word] & ~(mask << spec.shift)) | ((value & mask) << spec.shift);
  }
  return NvLeafMeasureInput(
    flags: flags,
    knownWidth: knownWidth,
    knownHeight: knownHeight,
    availWidth: availWidth,
    availWidthKind: availWidthKind,
    availHeightKind: nvAvailSpaceMaxContent,
    paddingX: paddingX,
    paddingY: paddingY,
    borderWidth: borderWidth,
    fontSize: fontSize,
    fontWeight: fontWeight,
    rowWords: row,
    textSlab: slab.takeBytes(),
  );
}
