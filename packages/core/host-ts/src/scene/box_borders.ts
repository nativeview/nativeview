/**
 * Zero-copy validator/decoder and resolver for `nv.res.box_borders` (`Visual::box_borders`),
 * word-identical to Rust `nativeview_tables::tables::BoxBorders`.
 */
import {
  NV_BORDER_DOUBLE_MIN_WIDTH_TENTHS,
  NV_BOX_BORDERS_ANY_SIDE_MASK,
  NV_BOX_BORDERS_BORDER_STYLE_MAX,
  NV_BOX_BORDERS_DASH_ALIGN_MASK,
  NV_BOX_BORDERS_DASH_ALIGN_SHIFT,
  NV_BOX_BORDERS_DASH_CAP_MASK,
  NV_BOX_BORDERS_DASH_WORDS,
  NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS,
  NV_BOX_BORDERS_FLAG_LOGICAL_INLINE,
  NV_BOX_BORDERS_FLAG_RING_COLOR,
  NV_BOX_BORDERS_FLAG_RING_INSET,
  NV_BOX_BORDERS_FLAG_RING_INSET_SET,
  NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR,
  NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH,
  NV_BOX_BORDERS_FLAG_RING_WIDTH,
  NV_BOX_BORDERS_HEADER_WORDS,
  NV_BOX_BORDERS_MAX_WORDS,
  NV_BOX_BORDERS_RING_ANY_MASK,
  NV_BOX_BORDERS_RING_WORDS,
  NV_BOX_BORDERS_SEMANTIC_WORDS,
  NV_BOX_BORDERS_SIDES_WORDS,
  NV_BOX_BORDERS_SIDE_COLOR_SHIFT,
  NV_BOX_BORDERS_SIDE_STYLE_SHIFT,
  NV_BOX_BORDERS_SIDE_WIDTH_SHIFT,
  NV_BOX_BORDERS_STRIPE_SEM_MASK,
  NV_BOX_BORDERS_STRIPE_SEM_NONE,
  NV_BOX_BORDERS_STRIPE_SEM_SHIFT,
  NV_BOX_BORDERS_STRIPE_SIDE_MASK,
  NV_BOX_BORDERS_STRIPE_SIDE_SHIFT,
  NV_BOX_BORDERS_STRIPE_USED_MASK,
  NV_BOX_BORDERS_STRIPE_WIDTH_MASK,
  NV_BOX_BORDERS_STRIPE_WIDTH_SHIFT,
  NV_BOX_BORDERS_STRIPE_WORDS,
  NV_BOX_BORDERS_STYLE_BITS_PER_SIDE,
  NV_BOX_BORDERS_STYLE_BITS_SHIFT,
  NV_BOX_BORDERS_STYLE_MASK,
  NV_DASH_ALIGN_EVEN,
  NV_DASH_ALIGN_MAX,
  NV_DASH_ALIGN_RAW,
  NV_EDGE_STRIPE_SIDE_BOTTOM,
  NV_EDGE_STRIPE_SIDE_END,
  NV_EDGE_STRIPE_SIDE_LEFT,
  NV_EDGE_STRIPE_SIDE_MAX,
  NV_EDGE_STRIPE_SIDE_RIGHT,
  NV_EDGE_STRIPE_SIDE_START,
  NV_EDGE_STRIPE_SIDE_TOP,
  NV_SEMANTIC_COLOR_COUNT,
  NV_SEMANTIC_SLOT_ALPHA_FLAG,
  NV_SEMANTIC_SLOT_NONE_RAW,
  NV_SEMANTIC_SLOT_ROLE_MASK,
  NV_STROKE_CAP_BUTT,
  NV_STROKE_CAP_MAX,
  NV_STROKE_CAP_ROUND,
} from '../generated/nv_abi.generated.ts';
import { NvBorderStyle, NvCornerCurve, VisualTable } from '../generated/nv_tables.generated.ts';

/** Resource kind key of `nv.res.box_borders` (`BoxBorders::KIND`). */
export const NV_BOX_BORDERS_KIND = VisualTable.resourceKinds.boxBorders;

/** Default Tailwind v4 focus ring color (`rgba(59, 130, 246, 128)`). */
export const NV_DEFAULT_RING_COLOR_RGBA = 0x80f6823b;

/** Minimum border/outline width (`1.5px`) required to render twin lines for `BorderStyle::Double`. */
export const NV_BORDER_DOUBLE_MIN_WIDTH = NV_BORDER_DOUBLE_MIN_WIDTH_TENTHS * 0.1;

export interface DashPattern {
  readonly on: number;
  readonly off: number;
  readonly cap: number;
  readonly align: number;
}

export interface ResolvedDash {
  readonly on: number;
  readonly off: number;
  readonly cap: number;
}

export interface EdgeStripe {
  readonly side: number;
  readonly semanticRole: number;
  readonly width: number;
  readonly color: number;
}

export interface ResolvedEdgeStripe {
  readonly side: number;
  readonly width: number;
  readonly color: number;
}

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
  readonly dash: DashPattern | null;
  readonly stripe: EdgeStripe | null;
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
  readonly dash: DashPattern | null;
  readonly followCurve: boolean;
  readonly stripe: ResolvedEdgeStripe | null;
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

  const baseWords =
    NV_BOX_BORDERS_HEADER_WORDS +
    (hasSides ? NV_BOX_BORDERS_SIDES_WORDS : 0) +
    (hasRing ? NV_BOX_BORDERS_RING_WORDS : 0) +
    (hasSem ? NV_BOX_BORDERS_SEMANTIC_WORDS : 0);
  if (words < baseWords || words > NV_BOX_BORDERS_MAX_WORDS) return null;
  const extra = words - baseWords;
  const dashPlusStripe = NV_BOX_BORDERS_DASH_WORDS + NV_BOX_BORDERS_STRIPE_WORDS;
  const hasDash = extra === NV_BOX_BORDERS_DASH_WORDS || extra === dashPlusStripe;
  const hasStripe = extra === NV_BOX_BORDERS_STRIPE_WORDS || extra === dashPlusStripe;
  if (extra !== 0 && !hasDash && !hasStripe) return null;
  if (!hasSides && !hasRing && !hasDash && !hasStripe) return null;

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
    cursor += NV_BOX_BORDERS_SEMANTIC_WORDS;
  }

  let dash: DashPattern | null = null;
  if (hasDash) {
    const rawOn = view.getUint32(cursor * 4, true);
    const rawOff = view.getUint32((cursor + 1) * 4, true);
    const meta = view.getUint32((cursor + 2) * 4, true);
    if (rawOn === NEG_ZERO_BITS || rawOff === NEG_ZERO_BITS) return null;
    const on = view.getFloat32(cursor * 4, true);
    const off = view.getFloat32((cursor + 1) * 4, true);
    if (!Number.isFinite(on) || on < 0 || !Number.isFinite(off) || off < 0) return null;
    const period = on + off;
    if (!Number.isFinite(period) || !(period > 0)) return null;
    const usedMask =
      NV_BOX_BORDERS_DASH_CAP_MASK | (NV_BOX_BORDERS_DASH_ALIGN_MASK << NV_BOX_BORDERS_DASH_ALIGN_SHIFT);
    if ((meta & ~usedMask) !== 0) return null;
    const cap = meta & NV_BOX_BORDERS_DASH_CAP_MASK;
    const align = (meta >>> NV_BOX_BORDERS_DASH_ALIGN_SHIFT) & NV_BOX_BORDERS_DASH_ALIGN_MASK;
    if (cap > NV_STROKE_CAP_MAX || align > NV_DASH_ALIGN_MAX) return null;
    dash = { on, off, cap, align };
    cursor += NV_BOX_BORDERS_DASH_WORDS;
  }

  let stripe: EdgeStripe | null = null;
  if (hasStripe) {
    const rgba = view.getUint32(cursor * 4, true) >>> 0;
    const meta = view.getUint32((cursor + 1) * 4, true);
    if ((meta & ~NV_BOX_BORDERS_STRIPE_USED_MASK) !== 0) return null;
    const side = (meta >>> NV_BOX_BORDERS_STRIPE_SIDE_SHIFT) & NV_BOX_BORDERS_STRIPE_SIDE_MASK;
    if (side > NV_EDGE_STRIPE_SIDE_MAX) return null;
    const sem = (meta >>> NV_BOX_BORDERS_STRIPE_SEM_SHIFT) & NV_BOX_BORDERS_STRIPE_SEM_MASK;
    if (sem !== NV_BOX_BORDERS_STRIPE_SEM_NONE && sem >= NV_SEMANTIC_COLOR_COUNT) return null;
    const wh = (meta >>> NV_BOX_BORDERS_STRIPE_WIDTH_SHIFT) & NV_BOX_BORDERS_STRIPE_WIDTH_MASK;
    if (wh === 0) return null;
    stripe = { side, semanticRole: sem, width: wh / 100, color: rgba };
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
    dash,
    stripe,
  };
}

function cleanNonNeg(v: number): number {
  return Number.isFinite(v) && v > 0 ? v : 0;
}

function physicalStripeSide(side: number, isRtl: boolean): number {
  switch (side) {
    case NV_EDGE_STRIPE_SIDE_TOP: return 0;
    case NV_EDGE_STRIPE_SIDE_RIGHT: return 1;
    case NV_EDGE_STRIPE_SIDE_BOTTOM: return 2;
    case NV_EDGE_STRIPE_SIDE_LEFT: return 3;
    case NV_EDGE_STRIPE_SIDE_START: return isRtl ? 1 : 3;
    case NV_EDGE_STRIPE_SIDE_END: return isRtl ? 3 : 1;
    default: return 0;
  }
}

/** Resolves physical per-side borders (`[Top, Right, Bottom, Left]`), focus ring, and stripe. */
export function resolveBoxBorders(
  baseWidth: number,
  baseColor: number,
  baseStyle: number,
  borders: BoxBorders | null,
  isRtl = false,
  followCurve = false,
): ResolvedBoxBorders {
  const effBaseStyle =
    baseStyle >= 0 && baseStyle <= NV_BOX_BORDERS_BORDER_STYLE_MAX ? baseStyle : NvBorderStyle.SOLID;
  const rawBase = cleanNonNeg(baseWidth);
  const effBaseW = effBaseStyle === NvBorderStyle.NONE ? 0 : rawBase;
  const def: ResolvedSideBorder = { width: effBaseW, color: baseColor >>> 0, style: effBaseStyle };
  if (borders === null) {
    return { sides: [def, def, def, def], ring: null, dash: null, followCurve, stripe: null };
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

  let stripe: ResolvedEdgeStripe | null = null;
  if (
    borders.stripe !== null &&
    Number.isFinite(borders.stripe.width) &&
    borders.stripe.width > 0 &&
    ((borders.stripe.color >>> 24) & 0xff) > 0
  ) {
    stripe = {
      side: physicalStripeSide(borders.stripe.side, isRtl),
      width: borders.stripe.width,
      color: borders.stripe.color >>> 0,
    };
  }

  return {
    sides: [resolveSide(0), resolveSide(1), resolveSide(2), resolveSide(3)],
    ring,
    dash: borders.dash,
    followCurve,
    stripe,
  };
}

/** Returns `true` when physical side `idx` is structurally present (ignoring `alpha == 0`). */
export function sidePresent(resolved: ResolvedBoxBorders, idx: number): boolean {
  if (idx < 0 || idx >= 4) return false;
  const s = resolved.sides[idx]!;
  return s.width > 0 && s.style !== NvBorderStyle.NONE;
}

/** Universal flat-clip predicate matching Rust `ResolvedBoxBorders::is_flat_clipped_side`. */
export function isFlatClippedSide(resolved: ResolvedBoxBorders, idx: number): boolean {
  if (resolved.followCurve || idx < 0 || idx >= 4) return false;
  const s = resolved.sides[idx]!;
  return (
    s.width > 0 &&
    s.style === NvBorderStyle.SOLID &&
    ((s.color >>> 24) & 0xff) > 0 &&
    !sidePresent(resolved, (idx + 1) & 3) &&
    !sidePresent(resolved, (idx + 3) & 3)
  );
}

/** Returns `true` when at least one physical side qualifies for flat-clipped rendering. */
export function hasAnyFlatClippedSide(resolved: ResolvedBoxBorders): boolean {
  return (
    isFlatClippedSide(resolved, 0) ||
    isFlatClippedSide(resolved, 1) ||
    isFlatClippedSide(resolved, 2) ||
    isFlatClippedSide(resolved, 3)
  );
}

/**
 * Effective uniform border width (`BorderStyle::None -> 0`); for non-uniform sides returns
 * the minimum side width so inset geometry (such as inset shadows) never clips into thinner edges.
 */
export function uniformWidth(resolved: ResolvedBoxBorders): number {
  const eff = (s: ResolvedSideBorder): number =>
    s.style === NvBorderStyle.NONE || !Number.isFinite(s.width) || s.width <= 0 ? 0 : s.width;
  const [t, r, b, l] = resolved.sides;
  return Math.min(eff(t), eff(r), eff(b), eff(l));
}

/**
 * Resolves a border's `BorderStyle` and optional custom `DashPattern` into path-level `ResolvedDash`
 * intervals matching Rust `nativeview_engine::resolve_dash_pattern`, preserving
 * `path_on + path_off == v_on + v_off` under round/square cap compensation.
 */
export function resolveDashPattern(
  borderStyle: number,
  strokeWidth: number,
  perimeterPx: number,
  pattern: DashPattern | null = null,
): ResolvedDash | null {
  if (!Number.isFinite(strokeWidth) || !(strokeWidth > 0)) return null;
  if (borderStyle !== NvBorderStyle.DASHED && borderStyle !== NvBorderStyle.DOTTED) return null;
  let vOn: number;
  let vOff: number;
  let cap: number;
  let align: number;
  if (pattern !== null) {
    vOn = cleanNonNeg(pattern.on);
    vOff = cleanNonNeg(pattern.off);
    cap = pattern.cap >= 0 && pattern.cap <= NV_STROKE_CAP_MAX ? pattern.cap : NV_STROKE_CAP_BUTT;
    align = pattern.align >= 0 && pattern.align <= NV_DASH_ALIGN_MAX ? pattern.align : NV_DASH_ALIGN_RAW;
  } else if (borderStyle === NvBorderStyle.DASHED) {
    vOn = Math.max(strokeWidth * 3, 3);
    vOff = Math.max(strokeWidth * 2, 2);
    cap = NV_STROKE_CAP_BUTT;
    align = NV_DASH_ALIGN_RAW;
  } else {
    const step = Math.max(strokeWidth * 2, 2);
    vOn = strokeWidth;
    vOff = Math.max(step - strokeWidth, strokeWidth);
    cap = NV_STROKE_CAP_ROUND;
    align = NV_DASH_ALIGN_RAW;
  }
  if (!(vOff > 0)) return null;
  const rawPeriod = vOn + vOff;
  if (!Number.isFinite(rawPeriod) || !(rawPeriod > 0)) return null;

  if (align === NV_DASH_ALIGN_EVEN && Number.isFinite(perimeterPx) && perimeterPx > 0) {
    const count = Math.max(Math.round(perimeterPx / rawPeriod), 1);
    if (Number.isFinite(count) && count > 0) {
      const targetPeriod = perimeterPx / count;
      if (Number.isFinite(targetPeriod) && targetPeriod > 0) {
        const scale = targetPeriod / rawPeriod;
        vOn *= scale;
        vOff *= scale;
      }
    }
  }

  const period = vOn + vOff;
  if (!Number.isFinite(period) || !(period > 0)) return null;

  let on = vOn;
  let off = vOff;
  if (cap !== NV_STROKE_CAP_BUTT) {
    on = Math.max(vOn - strokeWidth, 0);
    off = Math.max(period - on, 0);
  }
  if (!Number.isFinite(on) || !Number.isFinite(off) || !(off > 0)) return null;
  return { on, off, cap };
}

const GL_NODES = [0.04691008, 0.23076534, 0.5, 0.76923466, 0.95308992] as const;
const GL_WEIGHTS = [0.11846344, 0.23931434, 0.28444444, 0.23931434, 0.11846344] as const;

function cubicArcLength(
  p0x: number, p0y: number, p1x: number, p1y: number,
  p2x: number, p2y: number, p3x: number, p3y: number,
): number {
  const ax = p1x - p0x, ay = p1y - p0y;
  const bx = p2x - p1x, by = p2y - p1y;
  const cx = p3x - p2x, cy = p3y - p2y;
  let sum = 0;
  for (let i = 0; i < 5; i++) {
    const t = GL_NODES[i]!;
    const mt = 1 - t;
    const dx = 3 * mt * mt * ax + 6 * mt * t * bx + 3 * t * t * cx;
    const dy = 3 * mt * mt * ay + 6 * mt * t * by + 3 * t * t * cy;
    sum += GL_WEIGHTS[i]! * Math.hypot(dx, dy);
  }
  return sum;
}

/** Exact perimeter in logical pixels of a rounded rectangle `(w x h)` with uniform radius `r`. */
export function rrectPerimeter(
  w: number,
  h: number,
  r: number,
  cornerCurve: number = NvCornerCurve.CIRCULAR,
): number {
  if (!Number.isFinite(w) || !Number.isFinite(h) || !(w > 0) || !(h > 0)) return 0;
  const rc = Number.isFinite(r) && r > 0 ? Math.min(r, 0.5 * w, 0.5 * h) : 0;
  if (!(rc > 0)) return 2 * (w + h);
  const circular = 2 * (w + h) - (8 - 2 * Math.PI) * rc;
  if (cornerCurve !== NvCornerCurve.CONTINUOUS) return circular;
  const ext = 1.528665;
  const maxP = Math.min(w * 0.5, h * 0.5);
  const s = Math.max(0, Math.min(1, (maxP / rc - 1) / (ext - 1)));
  if (s <= 1e-4) return circular;
  const alpha = s * ((27 * Math.PI) / 180);
  const sinA = Math.sin(alpha);
  const cosA = Math.cos(alpha);
  const u1x = 1 - sinA;
  const u1y = 1 - cosA;
  const d = Math.tan(alpha * 0.5);
  const xb = u1x + d * cosA;
  const xa = xb + (1.5 * d * d) / sinA;
  const p = (1 + (ext - 1) * s) * rc;
  const delta = Math.PI * 0.5 - 2 * alpha;
  const arcK = (4 / 3) * Math.tan(delta * 0.25);
  const c2ax = (u1x - arcK * cosA) * rc;
  const c2ay = (u1y + arcK * sinA) * rc;
  const straight = 2 * Math.max(w - 2 * p, 0) + 2 * Math.max(h - 2 * p, 0);
  const seg1 = cubicArcLength(p, 0, xa * rc, 0, xb * rc, 0, u1x * rc, u1y * rc);
  const seg2 = cubicArcLength(u1x * rc, u1y * rc, c2ax, c2ay, c2ay, c2ax, u1y * rc, u1x * rc);
  return straight + 4 * (2 * seg1 + seg2);
}
