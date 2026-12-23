/**
 * Standalone Canvas2D renderer over canonical little-endian `nv.res.svg_picture` flat op streams.
 */

export type SvgFitMode = 'contain' | 'cover' | 'fill';

export interface SvgPictureHeader {
  readonly opCount: number;
  readonly hashLo: number;
  readonly hashHi: number;
  readonly viewBoxX: number;
  readonly viewBoxY: number;
  readonly viewBoxW: number;
  readonly viewBoxH: number;
}

export interface SvgRenderOptions {
  readonly fit?: SvgFitMode;
  /** Packed RGBA `r | (g << 8) | (b << 16) | (a << 24)` replacing `currentColor` paints. */
  readonly tintRgba?: number | null;
  readonly opacity?: number;
  readonly mirrorHorizontal?: boolean;
}

export const SVG_HEADER_WORDS = 7;

export const SVG_OP_MOVE_TO = 1;
export const SVG_OP_LINE_TO = 2;
export const SVG_OP_QUAD_TO = 3;
export const SVG_OP_CUBIC_TO = 4;
export const SVG_OP_CLOSE = 5;
export const SVG_OP_PAINT_PATH = 6;
export const SVG_OP_BEGIN_LINEAR_GRADIENT = 7;
export const SVG_OP_BEGIN_RADIAL_GRADIENT = 8;
export const SVG_OP_GRADIENT_STOP = 9;
export const SVG_OP_STROKE_DASH_PAIR = 10;
export const SVG_OP_STROKE_DASH_OFFSET = 11;
export const SVG_OP_PUSH_CLIP = 12;
export const SVG_OP_POP_CLIP = 13;
export const SVG_OP_PUSH_LAYER = 14;
export const SVG_OP_POP_LAYER = 15;

export const SVG_PAINT_FILL = 1 << 0;
export const SVG_PAINT_STROKE = 1 << 1;
export const SVG_PAINT_EVEN_ODD = 1 << 2;
export const SVG_PAINT_FILL_CURRENT_COLOR = 1 << 3;
export const SVG_PAINT_STROKE_CURRENT_COLOR = 1 << 4;
export const SVG_PAINT_STROKE_CAP_BUTT = 1 << 5;
export const SVG_PAINT_STROKE_CAP_SQUARE = 1 << 6;
export const SVG_PAINT_STROKE_JOIN_MITER = 1 << 7;
export const SVG_PAINT_STROKE_JOIN_BEVEL = 1 << 8;
export const SVG_PAINT_FILL_GRADIENT = 1 << 9;
export const SVG_PAINT_STROKE_GRADIENT = 1 << 10;

function opPayloadWords(tag: number): number {
  switch (tag) {
    case SVG_OP_MOVE_TO:
    case SVG_OP_LINE_TO:
    case SVG_OP_GRADIENT_STOP:
    case SVG_OP_STROKE_DASH_PAIR:
      return 2;
    case SVG_OP_QUAD_TO:
    case SVG_OP_PAINT_PATH:
      return 4;
    case SVG_OP_CUBIC_TO:
    case SVG_OP_PUSH_LAYER:
      return 6;
    case SVG_OP_CLOSE:
    case SVG_OP_POP_CLIP:
    case SVG_OP_POP_LAYER:
      return 0;
    case SVG_OP_BEGIN_LINEAR_GRADIENT:
      return 12;
    case SVG_OP_BEGIN_RADIAL_GRADIENT:
      return 14;
    case SVG_OP_STROKE_DASH_OFFSET:
    case SVG_OP_PUSH_CLIP:
      return 1;
    default:
      return -1;
  }
}

export function toSvgPictureBytes(input: Uint8Array | Uint32Array): Uint8Array {
  if (input instanceof Uint8Array) return input;
  return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
}

/** Parses and structurally validates the header + op framing of a canonical `nv.res.svg_picture`. */
export function parseSvgPictureHeader(input: Uint8Array | Uint32Array): SvgPictureHeader | null {
  const bytes = toSvgPictureBytes(input);
  if (bytes.byteLength < SVG_HEADER_WORDS * 4 || (bytes.byteLength & 3) !== 0) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const opCount = view.getUint32(0, true);
  const hashLo = view.getUint32(4, true);
  const hashHi = view.getUint32(8, true);
  const viewBoxX = view.getFloat32(12, true);
  const viewBoxY = view.getFloat32(16, true);
  const viewBoxW = view.getFloat32(20, true);
  const viewBoxH = view.getFloat32(24, true);
  if (
    !Number.isFinite(viewBoxX) ||
    !Number.isFinite(viewBoxY) ||
    !Number.isFinite(viewBoxW) ||
    !Number.isFinite(viewBoxH) ||
    viewBoxW <= 0 ||
    viewBoxH <= 0
  ) {
    return null;
  }
  const wordCount = bytes.byteLength >>> 2;
  let pos = SVG_HEADER_WORDS;
  for (let i = 0; i < opCount; i++) {
    if (pos >= wordCount) return null;
    const tag = view.getUint32(pos * 4, true);
    const payload = opPayloadWords(tag);
    if (payload < 0) return null;
    pos += 1 + payload;
    if (pos > wordCount) return null;
  }
  if (pos !== wordCount) return null;
  return { opCount, hashLo, hashHi, viewBoxX, viewBoxY, viewBoxW, viewBoxH };
}

export function validateSvgPictureBytes(input: Uint8Array | Uint32Array): boolean {
  return parseSvgPictureHeader(input) !== null;
}

export function resolveSvgPaintRgba(
  untintedRgba: number,
  currentColor: boolean,
  tintRgba: number | null | undefined,
): number {
  const u = untintedRgba >>> 0;
  if (!currentColor) return u;
  const alpha = (u >>> 24) & 0xff;
  if (tintRgba == null) return (alpha << 24) >>> 0;
  const t = tintRgba >>> 0;
  const ta = (t >>> 24) & 0xff;
  const outA = Math.floor((ta * alpha + 127) / 255);
  return ((t & 0x00ffffff) | ((outA & 0xff) << 24)) >>> 0;
}

export function rgbaToCss(packed: number): string {
  const u = packed >>> 0;
  const r = u & 0xff;
  const g = (u >>> 8) & 0xff;
  const b = (u >>> 16) & 0xff;
  const a = ((u >>> 24) & 0xff) / 255;
  return `rgba(${r},${g},${b},${a})`;
}

interface PendingGradient {
  kind: 'linear' | 'radial';
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  cx: number;
  cy: number;
  r: number;
  fx: number;
  fy: number;
  fr: number;
  stops: Array<{ offset: number; color: number }>;
}

function makeCanvasGradient(
  ctx: CanvasRenderingContext2D,
  g: PendingGradient,
): CanvasGradient | string | null {
  if (g.stops.length < 2) return null;
  const grad =
    g.kind === 'linear'
      ? ctx.createLinearGradient(g.x1, g.y1, g.x2, g.y2)
      : ctx.createRadialGradient(g.fx, g.fy, g.fr, g.cx, g.cy, g.r);
  for (const s of g.stops) {
    grad.addColorStop(Math.max(0, Math.min(1, s.offset)), rgbaToCss(s.color));
  }
  return grad;
}

/**
 * Replays a canonical flat `nv.res.svg_picture` onto a `CanvasRenderingContext2D` within
 * `(0, 0, width, height)`. Returns `false` if the buffer is invalid or the viewport is empty.
 */
export function renderSvgPictureToCanvas(
  ctx: CanvasRenderingContext2D,
  input: Uint8Array | Uint32Array,
  width: number,
  height: number,
  options: SvgRenderOptions = {},
): boolean {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    return false;
  }
  const opacity =
    options.opacity === undefined
      ? 1
      : Number.isFinite(options.opacity)
        ? Math.max(0, Math.min(1, options.opacity))
        : 1;
  if (opacity <= 0) return false;

  const bytes = toSvgPictureBytes(input);
  const hdr = parseSvgPictureHeader(bytes);
  if (!hdr) return false;

  const fit = options.fit ?? 'contain';
  let sx: number;
  let sy: number;
  if (fit === 'fill') {
    sx = width / hdr.viewBoxW;
    sy = height / hdr.viewBoxH;
  } else if (fit === 'cover') {
    const s = Math.max(width / hdr.viewBoxW, height / hdr.viewBoxH);
    sx = s;
    sy = s;
  } else {
    const s = Math.min(width / hdr.viewBoxW, height / hdr.viewBoxH);
    sx = s;
    sy = s;
  }
  if (!Number.isFinite(sx) || !Number.isFinite(sy) || sx <= 0 || sy <= 0) return false;

  const tx = (width - hdr.viewBoxW * sx) * 0.5 - hdr.viewBoxX * sx;
  const ty = (height - hdr.viewBoxH * sy) * 0.5 - hdr.viewBoxY * sy;

  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  ctx.save();
  if (opacity < 1) {
    ctx.globalAlpha *= opacity;
  }
  ctx.beginPath();
  ctx.rect(0, 0, width, height);
  ctx.clip();
  if (options.mirrorHorizontal) {
    ctx.translate(width, 0);
    ctx.scale(-1, 1);
  }
  ctx.translate(tx, ty);
  ctx.scale(sx, sy);

  let hasPath = false;
  let open = false;
  let startX = 0;
  let startY = 0;
  let curX = 0;
  let curY = 0;
  let fillGrad: PendingGradient | null = null;
  let strokeGrad: PendingGradient | null = null;
  let activeGrad: PendingGradient | null = null;
  const dashes: number[] = [];
  let dashOffset = 0;

  const ensurePath = (): void => {
    if (!hasPath) {
      ctx.beginPath();
      hasPath = true;
    }
    if (!open) {
      ctx.moveTo(curX, curY);
      startX = curX;
      startY = curY;
      open = true;
    }
  };

  let pos = SVG_HEADER_WORDS;
  for (let i = 0; i < hdr.opCount; i++) {
    const tag = view.getUint32(pos * 4, true);
    const payload = opPayloadWords(tag);
    switch (tag) {
      case SVG_OP_MOVE_TO: {
        activeGrad = null;
        if (!hasPath) {
          ctx.beginPath();
          hasPath = true;
        }
        const x = view.getFloat32((pos + 1) * 4, true);
        const y = view.getFloat32((pos + 2) * 4, true);
        ctx.moveTo(x, y);
        startX = x;
        startY = y;
        curX = x;
        curY = y;
        open = true;
        break;
      }
      case SVG_OP_LINE_TO: {
        activeGrad = null;
        ensurePath();
        const x = view.getFloat32((pos + 1) * 4, true);
        const y = view.getFloat32((pos + 2) * 4, true);
        ctx.lineTo(x, y);
        curX = x;
        curY = y;
        break;
      }
      case SVG_OP_QUAD_TO: {
        activeGrad = null;
        ensurePath();
        const cx = view.getFloat32((pos + 1) * 4, true);
        const cy = view.getFloat32((pos + 2) * 4, true);
        const x = view.getFloat32((pos + 3) * 4, true);
        const y = view.getFloat32((pos + 4) * 4, true);
        ctx.quadraticCurveTo(cx, cy, x, y);
        curX = x;
        curY = y;
        break;
      }
      case SVG_OP_CUBIC_TO: {
        activeGrad = null;
        ensurePath();
        const c1x = view.getFloat32((pos + 1) * 4, true);
        const c1y = view.getFloat32((pos + 2) * 4, true);
        const c2x = view.getFloat32((pos + 3) * 4, true);
        const c2y = view.getFloat32((pos + 4) * 4, true);
        const x = view.getFloat32((pos + 5) * 4, true);
        const y = view.getFloat32((pos + 6) * 4, true);
        ctx.bezierCurveTo(c1x, c1y, c2x, c2y, x, y);
        curX = x;
        curY = y;
        break;
      }
      case SVG_OP_CLOSE: {
        activeGrad = null;
        if (open) {
          ctx.closePath();
          curX = startX;
          curY = startY;
          open = false;
        }
        break;
      }
      case SVG_OP_BEGIN_LINEAR_GRADIENT: {
        const slot = view.getUint32((pos + 1) * 4, true);
        const g: PendingGradient = {
          kind: 'linear',
          x1: view.getFloat32((pos + 3) * 4, true),
          y1: view.getFloat32((pos + 4) * 4, true),
          x2: view.getFloat32((pos + 5) * 4, true),
          y2: view.getFloat32((pos + 6) * 4, true),
          cx: 0,
          cy: 0,
          r: 0,
          fx: 0,
          fy: 0,
          fr: 0,
          stops: [],
        };
        if (slot === 0) fillGrad = g;
        else if (slot === 1) strokeGrad = g;
        activeGrad = g;
        break;
      }
      case SVG_OP_BEGIN_RADIAL_GRADIENT: {
        const slot = view.getUint32((pos + 1) * 4, true);
        const g: PendingGradient = {
          kind: 'radial',
          x1: 0,
          y1: 0,
          x2: 0,
          y2: 0,
          cx: view.getFloat32((pos + 3) * 4, true),
          cy: view.getFloat32((pos + 4) * 4, true),
          r: view.getFloat32((pos + 5) * 4, true),
          fx: view.getFloat32((pos + 6) * 4, true),
          fy: view.getFloat32((pos + 7) * 4, true),
          fr: view.getFloat32((pos + 8) * 4, true),
          stops: [],
        };
        if (slot === 0) fillGrad = g;
        else if (slot === 1) strokeGrad = g;
        activeGrad = g;
        break;
      }
      case SVG_OP_GRADIENT_STOP: {
        if (activeGrad) {
          activeGrad.stops.push({
            offset: view.getFloat32((pos + 1) * 4, true),
            color: view.getUint32((pos + 2) * 4, true),
          });
        }
        break;
      }
      case SVG_OP_STROKE_DASH_PAIR: {
        activeGrad = null;
        dashes.push(
          view.getFloat32((pos + 1) * 4, true),
          view.getFloat32((pos + 2) * 4, true),
        );
        break;
      }
      case SVG_OP_STROKE_DASH_OFFSET: {
        activeGrad = null;
        dashOffset = view.getFloat32((pos + 1) * 4, true);
        break;
      }
      case SVG_OP_PAINT_PATH: {
        activeGrad = null;
        const flags = view.getUint32((pos + 1) * 4, true);
        const fillWord = view.getUint32((pos + 2) * 4, true);
        const strokeWord = view.getUint32((pos + 3) * 4, true);
        const strokeWidth = view.getFloat32((pos + 4) * 4, true);

        if (hasPath) {
          if ((flags & SVG_PAINT_FILL) !== 0) {
            const rule: CanvasFillRule = (flags & SVG_PAINT_EVEN_ODD) !== 0 ? 'evenodd' : 'nonzero';
            if ((flags & SVG_PAINT_FILL_GRADIENT) !== 0 && fillGrad) {
              const style = makeCanvasGradient(ctx, fillGrad);
              if (style) {
                ctx.fillStyle = style;
                ctx.fill(rule);
              }
            } else {
              const rgba = resolveSvgPaintRgba(
                fillWord,
                (flags & SVG_PAINT_FILL_CURRENT_COLOR) !== 0,
                options.tintRgba,
              );
              if (((rgba >>> 24) & 0xff) !== 0) {
                ctx.fillStyle = rgbaToCss(rgba);
                ctx.fill(rule);
              }
            }
          }

          if ((flags & SVG_PAINT_STROKE) !== 0 && strokeWidth > 0) {
            ctx.lineWidth = strokeWidth;
            ctx.lineCap =
              (flags & SVG_PAINT_STROKE_CAP_BUTT) !== 0
                ? 'butt'
                : (flags & SVG_PAINT_STROKE_CAP_SQUARE) !== 0
                  ? 'square'
                  : 'round';
            ctx.lineJoin =
              (flags & SVG_PAINT_STROKE_JOIN_MITER) !== 0
                ? 'miter'
                : (flags & SVG_PAINT_STROKE_JOIN_BEVEL) !== 0
                  ? 'bevel'
                  : 'round';
            if (typeof ctx.setLineDash === 'function') {
              ctx.setLineDash(dashes.length > 0 ? dashes : []);
              ctx.lineDashOffset = dashOffset;
            }
            if ((flags & SVG_PAINT_STROKE_GRADIENT) !== 0 && strokeGrad) {
              const style = makeCanvasGradient(ctx, strokeGrad);
              if (style) {
                ctx.strokeStyle = style;
                ctx.stroke();
              }
            } else {
              const rgba = resolveSvgPaintRgba(
                strokeWord,
                (flags & SVG_PAINT_STROKE_CURRENT_COLOR) !== 0,
                options.tintRgba,
              );
              if (((rgba >>> 24) & 0xff) !== 0) {
                ctx.strokeStyle = rgbaToCss(rgba);
                ctx.stroke();
              }
            }
          }
        }

        hasPath = false;
        open = false;
        fillGrad = null;
        strokeGrad = null;
        dashes.length = 0;
        dashOffset = 0;
        break;
      }
      case SVG_OP_PUSH_CLIP: {
        activeGrad = null;
        const evenOdd = view.getUint32((pos + 1) * 4, true) !== 0;
        ctx.save();
        if (hasPath) {
          ctx.clip(evenOdd ? 'evenodd' : 'nonzero');
        }
        hasPath = false;
        open = false;
        break;
      }
      case SVG_OP_POP_CLIP: {
        activeGrad = null;
        ctx.restore();
        break;
      }
      case SVG_OP_PUSH_LAYER: {
        activeGrad = null;
        const layerOpacity = view.getFloat32((pos + 1) * 4, true);
        ctx.save();
        if (Number.isFinite(layerOpacity) && layerOpacity < 1) {
          ctx.globalAlpha *= Math.max(0, layerOpacity);
        }
        break;
      }
      case SVG_OP_POP_LAYER: {
        activeGrad = null;
        ctx.restore();
        break;
      }
      default:
        break;
    }
    pos += 1 + payload;
  }

  ctx.restore();
  return true;
}
