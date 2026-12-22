/**
 * Zero-copy validator/decoder and resolver for `nv.res.box_borders` (`Visual::box_borders`),
 * word-identical to Rust `nativeview_tables::tables::BoxBorders`.
 */
import {
  NV_BORDER_DOUBLE_MIN_WIDTH_TENTHS,
  NV_BOX_BORDERS_ANY_SIDE_MASK,
  NV_BOX_BORDERS_BORDER_STYLE_MAX,
  NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS,
  NV_BOX_BORDERS_FLAG_LOGICAL_INLINE,
  NV_BOX_BORDERS_FLAG_RING_COLOR,
  NV_BOX_BORDERS_FLAG_RING_INSET,
  NV_BOX_BORDERS_FLAG_RING_INSET_SET,
  NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR,
  NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH,
  NV_BOX_BORDERS_FLAG_RING_WIDTH,
  NV_BOX_BORDERS_HEADER_WORDS,
  NV_BOX_BORDERS_RING_ANY_MASK,
  NV_BOX_BORDERS_RING_WORDS,
  NV_BOX_BORDERS_SEMANTIC_WORDS,
  NV_BOX_BORDERS_SIDES_WORDS,
  NV_BOX_BORDERS_SIDE_COLOR_SHIFT,
  NV_BOX_BORDERS_SIDE_STYLE_SHIFT,
  NV_BOX_BORDERS_SIDE_WIDTH_SHIFT,
  NV_BOX_BORDERS_STYLE_BITS_PER_SIDE,
  NV_BOX_BORDERS_STYLE_BITS_SHIFT,
  NV_BOX_BORDERS_STYLE_MASK,
  NV_SEMANTIC_COLOR_COUNT,
  NV_SEMANTIC_SLOT_ALPHA_FLAG,
  NV_SEMANTIC_SLOT_NONE_RAW,
  NV_SEMANTIC_SLOT_ROLE_MASK,
} from '../generated/nv_abi.generated.ts';
import { NvBorderStyle, VisualTable } from '../generated/nv_tables.generated.ts';

/** Resource kind key of `nv.res.box_borders` (`BoxBorders::KIND`). */
export const NV_BOX_BORDERS_KIND = VisualTable.resourceKinds.boxBorders;

/** Default Tailwind v4 focus ring color (`rgba(59, 130, 246, 128)`). */
export const NV_DEFAULT_RING_COLOR_RGBA = 0x80f6823b;

/** Minimum border/outline width (`1.5px`) required to render twin lines for `BorderStyle::Double`. */
export const NV_BORDER_DOUBLE_MIN_WIDTH = NV_BORDER_DOUBLE_MIN_WIDTH_TENTHS * 0.1;

export interface BoxBorders {
  readonly sideWidthMask: number;
  readonly sideColorMask: number;
  readonly sideStyleMask: number;
  readonly logicalInline: boolean;
  readonly widths: readonly [number, number, number, number];
  readonly colors: readonly [number, number, number, number];
  readonly styles: readonly [number, number, number, number];
  readonly ringFlags: number;
  readonly ringWidth: number;
  readonly ringColor: number;
  readonly ringOffsetWidth: number;
  readonly ringOffsetColor: number;
  readonly ringInset: boolean;
}

export interface ResolvedSideBorder {
  readonly width: number;
  readonly color: number;
  readonly style: number;
}

export interface ResolvedRing {
  readonly width: number;
  readonly color: number;
  readonly offsetWidth: number;
  readonly offsetColor: number;
  readonly inset: boolean;
}

export interface ResolvedBoxBorders {
  readonly sides: readonly [ResolvedSideBorder, ResolvedSideBorder, ResolvedSideBorder, ResolvedSideBorder];
  readonly ring: ResolvedRing | null;
}

const NEG_ZERO_BITS = 0x80000000;

/** Validates and decodes an `nv.res.box_borders` payload; `null` when malformed. */
export function decodeBoxBorders(bytes: Uint8Array): BoxBorders | null {
  if ((bytes.byteLength & 3) !== 0 || bytes.byteLength < NV_BOX_BORDERS_HEADER_WORDS * 4) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const words = bytes.byteLength >>> 2;
  const flags = view.getUint32(0, true);
  const hasSides = (flags & NV_BOX_BORDERS_ANY_SIDE_MASK) !== 0;
  const hasRing = (flags & NV_BOX_BORDERS_RING_ANY_MASK) !== 0;
  const hasSem = (flags & NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS) !== 0;
  if (!hasSides && !hasRing) return null;
  if ((flags & NV_BOX_BORDERS_FLAG_RING_INSET) !== 0 && (flags & NV_BOX_BORDERS_FLAG_RING_INSET_SET) === 0) {
    return null;
  }
  if ((flags & NV_BOX_BORDERS_FLAG_LOGICAL_INLINE) !== 0 && !hasSides) return null;

  const ss = (flags >>> NV_BOX_BORDERS_SIDE_STYLE_SHIFT) & 0x0f;
  const styles: [number, number, number, number] = [0, 0, 0, 0];
  for (let i = 0; i < 4; i++) {
    const st = (flags >>> (NV_BOX_BORDERS_STYLE_BITS_SHIFT + i * NV_BOX_BORDERS_STYLE_BITS_PER_SIDE)) &
      NV_BOX_BORDERS_STYLE_MASK;
    if ((ss & (1 << i)) !== 0) {
      if (st > NV_BOX_BORDERS_BORDER_STYLE_MAX) return null;
      styles[i] = st;
    } else if (st !== 0) {
      return null;
    }
  }

  const expectedWords =
    NV_BOX_BORDERS_HEADER_WORDS +
    (hasSides ? NV_BOX_BORDERS_SIDES_WORDS : 0) +
    (hasRing ? NV_BOX_BORDERS_RING_WORDS : 0) +
    (hasSem ? NV_BOX_BORDERS_SEMANTIC_WORDS : 0);
  if (words !== expectedWords) return null;

  const sw = (flags >>> NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) & 0x0f;
  const sc = (flags >>> NV_BOX_BORDERS_SIDE_COLOR_SHIFT) & 0x0f;
  let cursor = NV_BOX_BORDERS_HEADER_WORDS;

  const widths: [number, number, number, number] = [0, 0, 0, 0];
  const colors: [number, number, number, number] = [0, 0, 0, 0];
  if (hasSides) {
    for (let i = 0; i < 4; i++) {
      const rawW = view.getUint32((cursor + i) * 4, true);
      if ((sw & (1 << i)) !== 0) {
        if (rawW === NEG_ZERO_BITS) return null;
        const w = view.getFloat32((cursor + i) * 4, true);
        if (!Number.isFinite(w) || w < 0) return null;
        widths[i] = w;
      } else if (rawW !== 0) {
        return null;
      }
      const rawC = view.getUint32((cursor + 4 + i) * 4, true);
      if ((sc & (1 << i)) !== 0) {
        colors[i] = rawC;
      } else if (rawC !== 0) {
        return null;
      }
    }
    cursor += NV_BOX_BORDERS_SIDES_WORDS;
  }

  let ringWidth = 0;
  let ringColor = 0;
  let ringOffsetWidth = 0;
  let ringOffsetColor = 0;
  if (hasRing) {
    const rawRw = view.getUint32(cursor * 4, true);
    if ((flags & NV_BOX_BORDERS_FLAG_RING_WIDTH) !== 0) {
      if (rawRw === NEG_ZERO_BITS) return null;
      ringWidth = view.getFloat32(cursor * 4, true);
      if (!Number.isFinite(ringWidth) || ringWidth < 0) return null;
    } else if (rawRw !== 0) {
      return null;
    }
    const rawRc = view.getUint32((cursor + 1) * 4, true);
    if ((flags & NV_BOX_BORDERS_FLAG_RING_COLOR) !== 0) {
      ringColor = rawRc;
    } else if (rawRc !== 0) {
      return null;
    }
    const rawOw = view.getUint32((cursor + 2) * 4, true);
    if ((flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH) !== 0) {
      if (rawOw === NEG_ZERO_BITS) return null;
      ringOffsetWidth = view.getFloat32((cursor + 2) * 4, true);
      if (!Number.isFinite(ringOffsetWidth) || ringOffsetWidth < 0) return null;
    } else if (rawOw !== 0) {
      return null;
    }
    const rawOc = view.getUint32((cursor + 3) * 4, true);
    if ((flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) !== 0) {
      ringOffsetColor = rawOc;
    } else if (rawOc !== 0) {
      return null;
    }
    cursor += NV_BOX_BORDERS_RING_WORDS;
  }

  if (hasSem) {
    const s0 = view.getUint32(cursor * 4, true);
    const s1 = view.getUint32((cursor + 1) * 4, true);
    const s2 = view.getUint32((cursor + 2) * 4, true);
    const slots = [s0 & 0xffff, s0 >>> 16, s1 & 0xffff, s1 >>> 16, s2 & 0xffff, s2 >>> 16];
    const present = [
      (sc & 1) !== 0, (sc & 2) !== 0, (sc & 4) !== 0, (sc & 8) !== 0,
      (flags & NV_BOX_BORDERS_FLAG_RING_COLOR) !== 0,
      (flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) !== 0,
    ];
    let anyBound = false;
    for (let i = 0; i < 6; i++) {
      const raw = slots[i]!;
      if (raw === NV_SEMANTIC_SLOT_NONE_RAW) continue;
      if (!present[i]) return null;
      if ((raw & NV_SEMANTIC_SLOT_ROLE_MASK) >= NV_SEMANTIC_COLOR_COUNT) return null;
      if ((raw & NV_SEMANTIC_SLOT_ALPHA_FLAG) === 0 && (raw >>> 8) !== 0) return null;
      anyBound = true;
    }
    if (!anyBound) return null;
  }

  return {
    sideWidthMask: sw,
    sideColorMask: sc,
    sideStyleMask: ss,
    logicalInline: (flags & NV_BOX_BORDERS_FLAG_LOGICAL_INLINE) !== 0,
    widths,
    colors,
    styles,
    ringFlags: (flags & NV_BOX_BORDERS_RING_ANY_MASK) >>> 0,
    ringWidth,
    ringColor,
    ringOffsetWidth,
    ringOffsetColor,
    ringInset: (flags & NV_BOX_BORDERS_FLAG_RING_INSET) !== 0,
  };
}

function cleanNonNeg(v: number): number {
  return Number.isFinite(v) && v > 0 ? v : 0;
}

/** Resolves physical per-side borders (`[Top, Right, Bottom, Left]`) and optional focus ring. */
export function resolveBoxBorders(
  baseWidth: number,
  baseColor: number,
  baseStyle: number,
  borders: BoxBorders | null,
  isRtl = false,
): ResolvedBoxBorders {
  const effBaseStyle =
    baseStyle >= 0 && baseStyle <= NV_BOX_BORDERS_BORDER_STYLE_MAX ? baseStyle : NvBorderStyle.SOLID;
  const rawBase = cleanNonNeg(baseWidth);
  const effBaseW = effBaseStyle === NvBorderStyle.NONE ? 0 : rawBase;
  const def: ResolvedSideBorder = { width: effBaseW, color: baseColor >>> 0, style: effBaseStyle };
  if (borders === null) {
    return { sides: [def, def, def, def], ring: null };
  }

  const hasSides = (borders.sideWidthMask | borders.sideColorMask | borders.sideStyleMask) !== 0;
  const resolveSide = (phys: number): ResolvedSideBorder => {
    if (!hasSides) return def;
    const slot = borders.logicalInline && isRtl ? (phys === 1 ? 3 : phys === 3 ? 1 : phys) : phys;
    const bit = 1 << slot;
    const st = (borders.sideStyleMask & bit) !== 0 ? borders.styles[slot]! : effBaseStyle;
    const w =
      st === NvBorderStyle.NONE
        ? 0
        : (borders.sideWidthMask & bit) !== 0
          ? cleanNonNeg(borders.widths[slot]!)
          : rawBase;
    const c = (borders.sideColorMask & bit) !== 0 ? borders.colors[slot]! >>> 0 : baseColor >>> 0;
    return { width: w, color: c, style: st };
  };

  let ring: ResolvedRing | null = null;
  if ((borders.ringFlags & NV_BOX_BORDERS_FLAG_RING_WIDTH) !== 0 && Number.isFinite(borders.ringWidth) && borders.ringWidth > 0) {
    ring = {
      width: borders.ringWidth,
      color: (borders.ringFlags & NV_BOX_BORDERS_FLAG_RING_COLOR) !== 0 ? borders.ringColor >>> 0 : NV_DEFAULT_RING_COLOR_RGBA,
      offsetWidth: (borders.ringFlags & NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH) !== 0 ? cleanNonNeg(borders.ringOffsetWidth) : 0,
      offsetColor: (borders.ringFlags & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) !== 0 ? borders.ringOffsetColor >>> 0 : 0,
      inset: (borders.ringFlags & NV_BOX_BORDERS_FLAG_RING_INSET_SET) !== 0 && borders.ringInset,
    };
  }

  return {
    sides: [resolveSide(0), resolveSide(1), resolveSide(2), resolveSide(3)],
    ring,
  };
}
