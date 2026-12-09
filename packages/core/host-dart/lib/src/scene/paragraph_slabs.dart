/// Decoded compiled-paragraph descriptors (`NvParagraphSpan`, `NvTextRun`) for [SceneReader].
library;

/// `NvTextRun.run_flags`: run has an inline `Interaction` listener/cursor/`StateRules` or interactive ARIA role.
const int textRunFlagInteractive = 1 << 1;

/// `NvTextRun.run_flags`: run has `white_space` = `NoWrap` or `Pre`.
const int textRunFlagNowrap = 1 << 2;

/// `NvTextRun.run_flags`: run has `Visibility::Hidden` (occupies layout space, skipped during paint).
const int textRunFlagHidden = 1 << 3;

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
    required this.verticalAlign,
    required this.runFlags,
    this.fontVariations = 0,
  });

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
  final int verticalAlign;
  final int runFlags;
  final int fontVariations;
}
