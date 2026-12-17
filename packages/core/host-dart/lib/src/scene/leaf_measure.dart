/// Pure-Dart (web-safe, zero `dart:ffi`, zero `dart:io`) types and zero-copy row decoding helpers
/// for host intrinsic leaf measurement (`NvRuntimeApi::set_leaf_measurer`, ABI v19).
library;

import 'dart:convert' show utf8;
import 'dart:math' as math;
import 'dart:typed_data';

import '../generated/nv_abi_const.generated.dart'
    show
        nvAvailSpaceDefinite,
        nvAvailSpaceMinContent,
        nvLeafMeasureFontSizeExplicit,
        nvLeafMeasureFontWeightExplicit,
        nvLeafMeasureHasVisualChildren;
import 'table_reader.dart' show FieldSpec;

/// Intrinsic content-box dimensions returned by an [NvLeafMeasurer] or [NvLeafTextMeasurer].
final class NvLeafMeasureSize {
  const NvLeafMeasureSize(this.width, this.height);

  static const NvLeafMeasureSize zero = NvLeafMeasureSize(0.0, 0.0);

  final double width;
  final double height;

  @override
  bool operator ==(Object other) => other is NvLeafMeasureSize && other.width == width && other.height == height;

  @override
  int get hashCode => Object.hash(width, height);

  @override
  String toString() => 'NvLeafMeasureSize($width, $height)';
}

/// Callback measuring UTF-8 [text] via the surface's active `TextMeasurer` during layout.
typedef NvLeafTextMeasurer = NvLeafMeasureSize Function(
  String text, {
  required double fontSize,
  int fontWeight,
  double maxWidth,
});

/// Widths of a newline-joined label list ([nvLeafMeasureLines]).
final class NvLeafLineWidths {
  const NvLeafLineWidths({this.maxWidth = 0.0, this.sumWidth = 0.0, this.maxHeight = 0.0, this.count = 0});

  /// Widest line (rounded up).
  final double maxWidth;

  /// Sum of line widths (each rounded up).
  final double sumWidth;

  /// Tallest line (rounded up).
  final double maxHeight;

  /// Lines, empty ones included (`0` for empty text).
  final int count;
}

/// Measures each line of [lines] (labels joined one per line, e.g. a `sizing_labels` row field)
/// unwrapped with [measure]. Mirrors C++ `nv::host::leaf_measure_lines`.
NvLeafLineWidths nvLeafMeasureLines(NvLeafTextMeasurer measure, String lines,
    {required double fontSize, int fontWeight = 400}) {
  if (lines.isEmpty) return const NvLeafLineWidths();
  var maxWidth = 0.0;
  var sumWidth = 0.0;
  var maxHeight = 0.0;
  var count = 0;
  for (final line in lines.split('\n')) {
    count++;
    if (line.isEmpty) continue;
    final s = measure(line, fontSize: fontSize, fontWeight: fontWeight, maxWidth: double.infinity);
    final w = NvLeafMeasureInput.clampNonNeg(s.width).ceilToDouble();
    if (w > maxWidth) maxWidth = w;
    sumWidth += w;
    final h = NvLeafMeasureInput.clampNonNeg(s.height).ceilToDouble();
    if (h > maxHeight) maxHeight = h;
  }
  return NvLeafLineWidths(maxWidth: maxWidth, sumWidth: sumWidth, maxHeight: maxHeight, count: count);
}

/// Host intrinsic leaf-measurement callback invoked during runtime layout.
/// Return `null` to defer (always return `null` when `input.hasVisualChildren` is `true`).
typedef NvLeafMeasurer = NvLeafMeasureSize? Function(
  NvLeafMeasureInput input,
  NvLeafTextMeasurer textMeasurer,
);

/// Pure-Dart view of one `NvLeafMeasureInput` handed to [NvLeafMeasurer] during layout.
final class NvLeafMeasureInput {
  NvLeafMeasureInput({
    this.nodeId = 0,
    this.flags = 0,
    this.knownWidth = double.nan,
    this.knownHeight = double.nan,
    this.availWidth = 0.0,
    this.availHeight = 0.0,
    this.availWidthKind = nvAvailSpaceDefinite,
    this.availHeightKind = nvAvailSpaceDefinite,
    this.paddingX = 0.0,
    this.paddingY = 0.0,
    this.borderWidth = 0.0,
    this.aspectRatio = double.nan,
    this.fontSize = 14.0,
    this.fontWeight = 400,
    Uint32List? rowWords,
    Uint8List? textSlab,
  })  : rowWords = rowWords ?? _emptyU32,
        textSlab = textSlab ?? _emptyU8;

  static final Uint32List _emptyU32 = Uint32List(0);
  static final Uint8List _emptyU8 = Uint8List(0);

  final int nodeId;
  final int flags;
  final double knownWidth;
  final double knownHeight;
  final double availWidth;
  final double availHeight;
  final int availWidthKind;
  final int availHeightKind;
  final double paddingX;
  final double paddingY;
  final double borderWidth;
  final double aspectRatio;
  final double fontSize;
  final int fontWeight;
  final Uint32List rowWords;
  final Uint8List textSlab;

  static double clampNonNeg(double v) => v.isFinite && v >= 0.0 ? v : 0.0;
  static bool hasKnown(double v) => v.isFinite;

  /// `true` when the node owns at least one visual (non-`Display::None`) child.
  bool get hasVisualChildren => (flags & nvLeafMeasureHasVisualChildren) != 0;

  /// `true` when the node explicitly authored `Typography::font_size`.
  bool get hasExplicitFontSize => (flags & nvLeafMeasureFontSizeExplicit) != 0;

  /// `true` when the node explicitly authored `Typography::font_weight`.
  bool get hasExplicitFontWeight => (flags & nvLeafMeasureFontWeightExplicit) != 0;

  /// Reads an unsigned packed bitfield (`bool`, `enum`, `u32`) from [rowWords], or [fallback].
  int rowBits(FieldSpec spec, {int fallback = 0}) {
    if (spec.word < 0 || spec.word >= rowWords.length) return fallback;
    final w = rowWords[spec.word];
    if (spec.bits >= 32) return w;
    final mask = (1 << spec.bits) - 1;
    return (w >>> spec.shift) & mask;
  }

  /// Reads a two-word `Str` (`{offset, len}`) slice from [rowWords] into [textSlab], or `''`.
  String rowStr(FieldSpec spec) {
    if (spec.word < 0 || spec.word + 1 >= rowWords.length || textSlab.isEmpty) return '';
    final off = rowWords[spec.word];
    final len = rowWords[spec.word + 1];
    if (len <= 0 || off < 0 || off > textSlab.length || len > textSlab.length - off) return '';
    return utf8.decode(Uint8List.sublistView(textSlab, off, off + len), allowMalformed: true);
  }

  /// Resolves content-box size for a fixed-size leaf control (e.g. switch capsule or checkbox),
  /// returning `null` when [hasVisualChildren] is `true`, subtracting explicit padding/border,
  /// and honoring definite [knownWidth]/[knownHeight].
  NvLeafMeasureSize? measureFixedBox(double boxWidth, double boxHeight) {
    if (hasVisualChildren) return null;
    final insetX = clampNonNeg(paddingX) + clampNonNeg(borderWidth) * 2.0;
    final insetY = clampNonNeg(paddingY) + clampNonNeg(borderWidth) * 2.0;
    final contentW = math.max(0.0, boxWidth - insetX);
    final contentH = math.max(0.0, boxHeight - insetY);
    return NvLeafMeasureSize(
      hasKnown(knownWidth) ? clampNonNeg(knownWidth) : contentW,
      hasKnown(knownHeight) ? clampNonNeg(knownHeight) : contentH,
    );
  }

  /// Resolves content-box size for a horizontally clampable leaf control (e.g. progress, select,
  /// date picker, segmented control, color picker), returning `null` when [hasVisualChildren] is
  /// `true`, clamping definite [availWidth], and using [minWidth] under `MinContent`.
  NvLeafMeasureSize? measureClampedBox(double defaultWidth, double defaultHeight, {double minWidth = 0.0}) {
    if (hasVisualChildren) return null;
    final insetX = clampNonNeg(paddingX) + clampNonNeg(borderWidth) * 2.0;
    final insetY = clampNonNeg(paddingY) + clampNonNeg(borderWidth) * 2.0;
    final contentW = math.max(0.0, defaultWidth - insetX);
    final contentH = math.max(0.0, defaultHeight - insetY);
    final minFloorW = math.max(0.0, minWidth - insetX);
    var intrinsicW = contentW;
    if (availWidthKind == nvAvailSpaceDefinite) {
      intrinsicW = math.min(contentW, clampNonNeg(availWidth));
    } else if (availWidthKind == nvAvailSpaceMinContent) {
      intrinsicW = minFloorW;
    }
    return NvLeafMeasureSize(
      hasKnown(knownWidth) ? clampNonNeg(knownWidth) : intrinsicW,
      hasKnown(knownHeight) ? clampNonNeg(knownHeight) : contentH,
    );
  }
}
