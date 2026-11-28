/// Decoded compiled-paragraph descriptors (`NveParagraphSpan`, `NveTextRun`) for [SceneReader].
library;

/// `NveTextRun.run_flags`: run has an inline `Link` ancestor inside its paragraph.
const int textRunFlagLink = 1 << 0;

/// `NveTextRun.run_flags`: run has an inline `Interaction` listener/cursor/`StateRules`.
const int textRunFlagInteractive = 1 << 1;

/// `NveTextRun.run_flags`: run has `white_space` = `NoWrap` or `Pre`.
const int textRunFlagNowrap = 1 << 2;

/// `NveTextRun.run_flags`: run has `Visibility::Hidden` (occupies layout space, skipped during paint).
const int textRunFlagHidden = 1 << 3;

/// `NveTextRun.line_height_unit`: absolute line height in points.
const int lineHeightPoints = 0;

/// `NveTextRun.line_height_unit`: multiplier × 100 of `font_size`.
const int lineHeightPercent = 1;

/// `NveTextRun.line_height_unit`: `normal` (the font's own line height).
const int lineHeightAuto = 2;

/// `NveParagraphSpan.base_direction`: infer from first strong character (`NVE_BASE_DIR_AUTO`).
const int baseDirAuto = 0;

/// `NveParagraphSpan.base_direction`: explicit left-to-right (`NVE_BASE_DIR_LTR`).
const int baseDirLtr = 1;

/// `NveParagraphSpan.base_direction`: explicit right-to-left (`NVE_BASE_DIR_RTL`).
const int baseDirRtl = 2;

/// Decoded `NveParagraphSpan` descriptor.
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

/// Decoded `NveTextRun` descriptor.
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
}
