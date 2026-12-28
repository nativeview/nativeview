/// Pure-Dart (web-safe, zero `dart:ffi`) view of one `NvTextParagraphView` handed to a host
/// paragraph measurer / hit-tester (`NvRuntimeApi::set_paragraph_measurer`).
library;

import 'dart:typed_data';

import '../codec/utf8.dart' show decodeUtf8PreserveBom;
import 'leaf_measure.dart' show NvLeafMeasureSize;
import 'paragraph_slabs.dart' show TextRun;

/// One compiled paragraph during runtime layout or hit-testing: contiguous UTF-8 [text], its
/// styled [runs] (offsets relative to [text]), and the paragraph-level wrap / align attributes.
///
/// The byte views borrow runtime memory: they are valid only inside the measurer / hit-tester
/// call that received this paragraph.
final class NvMeasuredParagraph {
  NvMeasuredParagraph({
    required this.text,
    required this.fontFamilies,
    required this.runs,
    required this.fontSettings,
    this.maxLines = 0,
    this.textAlign = 0,
    this.whiteSpace = 0,
    this.wordBreak = 0,
    this.overflowWrap = 0,
    this.baseDirection = 0,
    this.flags = 0,
  });

  /// Contiguous UTF-8 paragraph text.
  final Uint8List text;

  /// UTF-8 slab holding every run's `font_family_{off,len}` list.
  final Uint8List fontFamilies;

  /// Styled runs in paragraph order.
  final List<TextRun> runs;

  /// Flat `NvFontSetting` words (`tag`, `value` as `f32` bits) referenced by
  /// [TextRun.fontVarOff] / [TextRun.fontVarLen] (axes) and [TextRun.fontFeatOff] /
  /// [TextRun.fontFeatLen] (features).
  final Uint32List fontSettings;

  /// Maximum painted lines (`0` = unlimited).
  final int maxLines;

  /// `NvTextAlign` word value.
  final int textAlign;

  /// `NV_WHITE_SPACE_*`.
  final int whiteSpace;

  /// `NV_WORD_BREAK_*`.
  final int wordBreak;

  /// `NV_OVERFLOW_WRAP_*`.
  final int overflowWrap;

  /// `NV_BASE_DIR_{AUTO,LTR,RTL}`.
  final int baseDirection;

  /// `NV_PARAGRAPH_FLAG_*` bitflags.
  final int flags;

  /// UTF-8 text of [run].
  String runText(TextRun run) {
    final end = run.textOff + run.textLen;
    if (run.textLen == 0 || end > text.length) return '';
    return decodeUtf8PreserveBom(Uint8List.sublistView(text, run.textOff, end));
  }

  /// Font-family list of [run] (empty for the host's default UI font).
  String runFontFamily(TextRun run) {
    final end = run.fontFamilyOff + run.fontFamilyLen;
    if (run.fontFamilyLen == 0 || end > fontFamilies.length) return '';
    return decodeUtf8PreserveBom(Uint8List.sublistView(fontFamilies, run.fontFamilyOff, end));
  }

  /// `(tag, value)` OpenType variation axes of [run] (empty when it has none).
  List<(int, double)> runVariations(TextRun run) => _settings(run.fontVarOff, run.fontVarLen);

  /// `(tag, value)` OpenType features of [run] (empty when it has none).
  List<(int, double)> runFeatures(TextRun run) => _settings(run.fontFeatOff, run.fontFeatLen);

  List<(int, double)> _settings(int off, int len) {
    final end = off + len;
    if (len == 0 || end * 2 > fontSettings.length) return const [];
    final values = Float32List.sublistView(fontSettings);
    return [for (var i = off; i < end; i++) (fontSettings[i * 2], values[i * 2 + 1])];
  }
}

/// Paragraph-content-local placement of one inline embedded widget placeholder (`WidgetSpan` /
/// `Display::InlineBlock` / `Display::InlineFlex`) returned by [NvParagraphPlaceholderLayout].
final class NvPlaceholderBox {
  const NvPlaceholderBox({
    required this.nodeId,
    required this.x,
    required this.y,
    required this.width,
    required this.height,
  });

  final int nodeId;
  final double x;
  final double y;
  final double width;
  final double height;
}

/// Host paragraph measurer: the content-box size of [paragraph] laid out within [maxWidth]
/// (`double.infinity` when unconstrained). Return `null` to report an empty `0 x 0` box.
typedef NvParagraphMeasurer = NvLeafMeasureSize? Function(NvMeasuredParagraph paragraph, double maxWidth);

/// Host inline placeholder layout callback: measures [paragraph] at [maxWidth] and returns its
/// `(size, boxes)` where every box is paragraph-content-local matching the painted `U+FFFC` hole.
typedef NvParagraphPlaceholderLayout = (NvLeafMeasureSize, List<NvPlaceholderBox>)? Function(
  NvMeasuredParagraph paragraph,
  double maxWidth,
);

/// Host per-run glyph hit-tester: the raw `NodeId` of the run under paragraph-local
/// ([localX], [localY]) inside a paragraph laid out at [boxWidth], or `0` for no glyph.
typedef NvParagraphHitTester = int Function(
  NvMeasuredParagraph paragraph,
  double boxWidth,
  double localX,
  double localY,
);
