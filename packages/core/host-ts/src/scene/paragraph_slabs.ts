/**
 * Decoded compiled-paragraph descriptors (`ParagraphSpan`, `TextRun`) and slab decoding helpers
 * shared by `SceneReader`.
 */
import {
  NV_PARAGRAPH_SPAN_LAYOUT,
  NV_TEXT_DECORATION_SET_COLOR,
  NV_TEXT_DECORATION_SET_OFFSET,
  NV_TEXT_DECORATION_SET_THICKNESS,
  NV_TEXT_RUN_LAYOUT,
} from '../generated/nv_abi.generated.ts';

const SPAN = NV_PARAGRAPH_SPAN_LAYOUT;
const RUN = NV_TEXT_RUN_LAYOUT;

export interface ParagraphSpan {
  readonly ownerNodeId: number;
  readonly textOff: number;
  readonly textLen: number;
  readonly runOff: number;
  readonly runLen: number;
  readonly maxLines: number;
  readonly textAlign: number;
  readonly whiteSpace: number;
  readonly wordBreak: number;
  readonly overflowWrap: number;
  readonly baseDirection: number;
  readonly flags: number;
  /** Byte offset of the logical (never truncated) text, in the same slab as `textOff`. */
  readonly fullTextOff: number;
  /** Byte length of the logical text (`textLen` is the painted, possibly cut, text). */
  readonly fullTextLen: number;
}

/** `true` while `span` paints a `text-overflow` cut of its logical text. */
export function isTruncated(span: ParagraphSpan): boolean {
  return span.textOff !== span.fullTextOff || span.textLen !== span.fullTextLen;
}

export interface TextRun {
  readonly textOff: number;
  readonly textLen: number;
  readonly nodeId: number;
  readonly color: number;
  readonly background: number;
  readonly fontSize: number;
  readonly letterSpacing: number;
  readonly lineHeight: number;
  readonly fontFamilyOff: number;
  readonly fontFamilyLen: number;
  readonly fontWeight: number;
  readonly lineHeightUnit: number;
  readonly fontStyle: number;
  readonly textDecoration: number;
  readonly runFlags: number;
  readonly textDecorationStyle: number;
  /** RGBA color of the decoration lines (`null` = `color`). */
  readonly textDecorationColor: number | null;
  /** Thickness of the decoration lines in logical points (`null` = the host's own). */
  readonly textDecorationThickness: number | null;
  /** Distance from the baseline down to the underline in logical points (`null` = the host's own). */
  readonly textUnderlineOffset: number | null;
  readonly fontVariations: number;
  /** `nv.res.font_features` resource id (`0` = normal). */
  readonly fontFeatures: number;
  /** Core-resolved superscript / subscript baseline shift in logical points (positive raises). */
  readonly baselineShift: number;
  /** `nv.res.text` resource id for `Typography::font_family` (`0` = host default). */
  readonly fontFamily: number;
}

export function decodeParagraphSpan(paras: DataView, slot: number): ParagraphSpan {
  const at = slot * SPAN.size;
  return {
    ownerNodeId: paras.getUint32(at + SPAN.ownerNodeId, true),
    textOff: paras.getUint32(at + SPAN.textOff, true),
    textLen: paras.getUint32(at + SPAN.textLen, true),
    runOff: paras.getUint32(at + SPAN.runOff, true),
    runLen: paras.getUint32(at + SPAN.runLen, true),
    maxLines: paras.getUint32(at + SPAN.maxLines, true),
    textAlign: paras.getUint8(at + SPAN.textAlign),
    whiteSpace: paras.getUint8(at + SPAN.whiteSpace),
    wordBreak: paras.getUint8(at + SPAN.wordBreak),
    overflowWrap: paras.getUint8(at + SPAN.overflowWrap),
    baseDirection: paras.getUint8(at + SPAN.baseDirection),
    flags: paras.getUint8(at + SPAN.flags),
    fullTextOff: paras.getUint32(at + SPAN.fullTextOff, true),
    fullTextLen: paras.getUint32(at + SPAN.fullTextLen, true),
  };
}

export function decodeParagraphRuns(paraRuns: DataView, runOff: number, runLen: number): TextRun[] {
  const out: TextRun[] = [];
  for (let k = 0; k < runLen; k++) {
    const at = (runOff + k) * RUN.size;
    const set = paraRuns.getUint8(at + RUN.textDecorationSet);
    out.push({
      textOff: paraRuns.getUint32(at + RUN.textOff, true),
      textLen: paraRuns.getUint32(at + RUN.textLen, true),
      nodeId: paraRuns.getUint32(at + RUN.nodeId, true),
      color: paraRuns.getUint32(at + RUN.color, true),
      background: paraRuns.getUint32(at + RUN.background, true),
      fontSize: paraRuns.getFloat32(at + RUN.fontSize, true),
      letterSpacing: paraRuns.getFloat32(at + RUN.letterSpacing, true),
      lineHeight: paraRuns.getFloat32(at + RUN.lineHeight, true),
      fontFamilyOff: paraRuns.getUint32(at + RUN.fontFamilyOff, true),
      fontFamilyLen: paraRuns.getUint32(at + RUN.fontFamilyLen, true),
      fontWeight: paraRuns.getUint16(at + RUN.fontWeight, true),
      lineHeightUnit: paraRuns.getUint8(at + RUN.lineHeightUnit),
      fontStyle: paraRuns.getUint8(at + RUN.fontStyle),
      textDecoration: paraRuns.getUint8(at + RUN.textDecoration),
      runFlags: paraRuns.getUint8(at + RUN.runFlags),
      textDecorationStyle: paraRuns.getUint8(at + RUN.textDecorationStyle),
      textDecorationColor:
        set & NV_TEXT_DECORATION_SET_COLOR ? paraRuns.getUint32(at + RUN.textDecorationColor, true) : null,
      textDecorationThickness:
        set & NV_TEXT_DECORATION_SET_THICKNESS ? paraRuns.getFloat32(at + RUN.textDecorationThickness, true) : null,
      textUnderlineOffset:
        set & NV_TEXT_DECORATION_SET_OFFSET ? paraRuns.getFloat32(at + RUN.textUnderlineOffset, true) : null,
      fontVariations: paraRuns.getUint32(at + RUN.fontVariations, true),
      fontFeatures: paraRuns.getUint32(at + RUN.fontFeatures, true),
      baselineShift: paraRuns.getFloat32(at + RUN.baselineShift, true),
      fontFamily: paraRuns.getUint32(at + RUN.fontFamily, true),
    });
  }
  return out;
}
