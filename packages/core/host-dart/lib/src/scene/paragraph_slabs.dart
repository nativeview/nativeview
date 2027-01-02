/// Decoded compiled-paragraph descriptors (`NvParagraphSpan`, `NvTextRun`) for [SceneReader].
library;

import 'dart:typed_data';

import '../generated/nv_abi_const.generated.dart'
    show nvTextDecorationSetColor, nvTextDecorationSetOffset, nvTextDecorationSetThickness;

/// `NvTextRun.run_flags`: run is an inline embedded widget box placeholder (`Display::InlineBlock` / `InlineFlex`).
const int textRunFlagPlaceholder = 1 << 0;

/// `NvTextRun.run_flags`: run has an inline `Interaction` listener/cursor/`StateRules` or interactive ARIA role.
const int textRunFlagInteractive = 1 << 1;

/// `NvTextRun.run_flags`: run has `white_space` = `NoWrap` or `Pre`.
const int textRunFlagNowrap = 1 << 2;

/// `NvTextRun.run_flags`: run has `Visibility::Hidden` (occupies layout space, skipped during paint).
const int textRunFlagHidden = 1 << 3;

/// `NvParagraphSpan.flags`: at least one run is an inline widget placeholder (`NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS`).
const int paragraphFlagHasPlaceholders = 1 << 3;

/// `NvTextRun.line_height_unit`: absolute line height in points.
const int lineHeightPoints = 0;

/// `NvTextRun.line_height_unit`: multiplier × 100 of `font_size`.
const int lineHeightPercent = 1;

/// `NvTextRun.line_height_unit`: `normal` (the font's own line height).
const int lineHeightAuto = 2;

/// `NvParagraphSpan.base_direction`: infer from first strong character (`NV_BASE_DIR_AUTO`).
const int baseDirAuto = 0;

/// `NvParagraphSpan.base_direction`: explicit left-to-right (`NV_BASE_DIR_LTR`).
const int baseDirLtr = 1;

/// `NvParagraphSpan.base_direction`: explicit right-to-left (`NV_BASE_DIR_RTL`).
const int baseDirRtl = 2;

/// Decoded `NvParagraphSpan` descriptor.
final class ParagraphSpan {
  const ParagraphSpan({
    required this.ownerNodeId,
    required this.textOff,
    required this.textLen,
    required this.runOff,
    required this.runLen,
    required this.maxLines,
    required this.textAlign,
    required this.whiteSpace,
    required this.wordBreak,
    required this.overflowWrap,
    required this.baseDirection,
    required this.flags,
    required this.fullTextOff,
    required this.fullTextLen,
  });

  final int ownerNodeId;
  final int textOff;
  final int textLen;
  final int runOff;
  final int runLen;
  final int maxLines;
  final int textAlign;
  final int whiteSpace;
  final int wordBreak;
  final int overflowWrap;
  final int baseDirection;
  final int flags;

  /// Byte offset of the logical (never truncated) text, in the same slab as [textOff].
  final int fullTextOff;

  /// Byte length of the logical text ([textLen] is the painted, possibly cut, text).
  final int fullTextLen;

  /// `true` while the painted text is a `text-overflow` cut of the logical text.
  bool get truncated => textOff != fullTextOff || textLen != fullTextLen;
}

/// Decoded `NvTextRun` descriptor.
final class TextRun {
  const TextRun({
    required this.textOff,
    required this.textLen,
    required this.nodeId,
    required this.color,
    required this.background,
    required this.fontSize,
    required this.letterSpacing,
    required this.lineHeight,
    required this.fontFamilyOff,
    required this.fontFamilyLen,
    required this.fontWeight,
    required this.lineHeightUnit,
    required this.fontStyle,
    required this.textDecoration,
    required this.runFlags,
    this.textDecorationStyle = 0,
    this.textDecorationColor,
    this.textDecorationThickness,
    this.textUnderlineOffset,
    this.fontVariations = 0,
    this.fontVarOff = 0,
    this.fontVarLen = 0,
    this.fontFeatures = 0,
    this.fontFeatOff = 0,
    this.fontFeatLen = 0,
    this.baselineShift = 0,
    this.fontFamily = 0,
  });

  /// Decodes the 21-word `NvTextRun` at word [b] of [w] ([f] aliases the same words as `f32`).
  factory TextRun.decode(Uint32List w, Float32List f, int b) {
    final w10 = w[b + 10];
    final w11 = w[b + 11];
    final w13 = w[b + 13];
    final w15 = w[b + 15];
    final set = w11 >>> 24;
    return TextRun(
      textOff: w[b],
      textLen: w[b + 1],
      nodeId: w[b + 2],
      color: w[b + 3],
      background: w[b + 4],
      fontSize: f[b + 5],
      letterSpacing: f[b + 6],
      lineHeight: f[b + 7],
      fontFamilyOff: w[b + 8],
      fontFamilyLen: w[b + 9],
      fontWeight: w10 & 0xFFFF,
      lineHeightUnit: (w10 >>> 16) & 0xFF,
      fontStyle: (w10 >>> 24) & 0xFF,
      textDecoration: w11 & 0xFF,
      runFlags: (w11 >>> 8) & 0xFF,
      textDecorationStyle: (w11 >>> 16) & 0xFF,
      textDecorationColor: set & nvTextDecorationSetColor != 0 ? w[b + 18] : null,
      textDecorationThickness: set & nvTextDecorationSetThickness != 0 ? f[b + 19] : null,
      textUnderlineOffset: set & nvTextDecorationSetOffset != 0 ? f[b + 20] : null,
      fontVariations: w[b + 12],
      fontVarOff: w13 & 0xFFFF,
      fontVarLen: w13 >>> 16,
      fontFeatures: w[b + 14],
      fontFeatOff: w15 & 0xFFFF,
      fontFeatLen: w15 >>> 16,
      baselineShift: f[b + 16],
      fontFamily: w[b + 17],
    );
  }

  final int textOff;
  final int textLen;
  final int nodeId;
  final int color;
  final int background;
  final double fontSize;
  final double letterSpacing;
  final double lineHeight;
  final int fontFamilyOff;
  final int fontFamilyLen;
  final int fontWeight;
  final int lineHeightUnit;
  final int fontStyle;
  final int textDecoration;
  final int runFlags;
  final int textDecorationStyle;

  /// RGBA color of the decoration lines (`null` = [color]).
  final int? textDecorationColor;

  /// Thickness of the decoration lines in logical points (`null` = the host's own).
  final double? textDecorationThickness;

  /// Distance from the baseline down to the underline in logical points (`null` = the host's own).
  final double? textUnderlineOffset;
  final int fontVariations;

  /// Start index of this run's axes in a measured paragraph's `fontSettings`.
  final int fontVarOff;

  /// Number of this run's axes.
  final int fontVarLen;

  /// `nv.res.font_features` resource id (`0` = normal).
  final int fontFeatures;

  /// Start index of this run's OpenType features in a measured paragraph's `fontSettings`.
  final int fontFeatOff;

  /// Number of this run's features.
  final int fontFeatLen;

  /// Core-resolved superscript / subscript baseline shift in logical points (positive raises).
  final double baselineShift;

  /// `nv.res.text` resource id for `Typography::font_family` (`0` = host default).
  final int fontFamily;
}
