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
  /** Optional offscreen canvas factory for isolated morphology/spread layers (used in headless/Node tests). */
  readonly createOffscreenCanvas?: (width: number, height: number) => OffscreenCanvasLike | null;
}

export interface OffscreenCanvasLike {
  readonly width: number;
  readonly height: number;
  getContext(id: '2d'): CanvasRenderingContext2D | null;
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
export const SVG_OP_SET_LAYER_MORPHOLOGY = 16;
export const SVG_MAX_OPS = 1 << 20;
export const SVG_MAX_SCOPE_DEPTH = 32;
export const SVG_MAX_FILTER_SIGMA = 256;
export const SVG_MAX_MORPHOLOGY_RADIUS = 128;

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
    case SVG_OP_MOVE_TO: case SVG_OP_LINE_TO: case SVG_OP_GRADIENT_STOP: case SVG_OP_STROKE_DASH_PAIR: return 2;
    case SVG_OP_QUAD_TO: case SVG_OP_PAINT_PATH: case SVG_OP_SET_LAYER_MORPHOLOGY: return 4;
    case SVG_OP_CUBIC_TO: case SVG_OP_PUSH_LAYER: return 6;
    case SVG_OP_CLOSE: case SVG_OP_POP_CLIP: case SVG_OP_POP_LAYER: return 0;
    case SVG_OP_BEGIN_LINEAR_GRADIENT: return 12;
    case SVG_OP_BEGIN_RADIAL_GRADIENT: return 14;
    case SVG_OP_STROKE_DASH_OFFSET: case SVG_OP_PUSH_CLIP: return 1;
    default: return -1;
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
    opCount > SVG_MAX_OPS ||
    !Number.isFinite(viewBoxX) || !Number.isFinite(viewBoxY) ||
    !Number.isFinite(viewBoxW) || !Number.isFinite(viewBoxH) ||
    viewBoxW <= 0 || viewBoxH <= 0
  ) {
    return null;
  }
  const wordCount = bytes.byteLength >>> 2;
  let pos = SVG_HEADER_WORDS;
  let pendingMorph = false;
  let pendingMorphSpread = false;
  const scopes: number[] = [];
  for (let i = 0; i < opCount; i++) {
    if (pos >= wordCount) return null;
    const tag = view.getUint32(pos * 4, true);
    const payload = opPayloadWords(tag);
    if (payload < 0 || pos + 1 + payload > wordCount) return null;
    if (tag === SVG_OP_SET_LAYER_MORPHOLOGY) {
      if (pendingMorph || scopes.length >= SVG_MAX_SCOPE_DEPTH) return null;
      const morphOp = view.getUint32((pos + 1) * 4, true);
      const rx = view.getFloat32((pos + 2) * 4, true);
      const ry = view.getFloat32((pos + 3) * 4, true);
      const spread = view.getFloat32((pos + 4) * 4, true);
      if (
        morphOp > 1 ||
        !Number.isFinite(rx) || rx < 0 || rx > SVG_MAX_MORPHOLOGY_RADIUS ||
        !Number.isFinite(ry) || ry < 0 || ry > SVG_MAX_MORPHOLOGY_RADIUS ||
        !Number.isFinite(spread) || spread < -SVG_MAX_MORPHOLOGY_RADIUS || spread > SVG_MAX_MORPHOLOGY_RADIUS
      ) {
        return null;
      }
      const hasFg = rx > 0 || ry > 0, hasSpread = spread !== 0;
      if ((!hasFg && !hasSpread) || (!hasFg && morphOp !== 0)) return null;
      pendingMorph = true; pendingMorphSpread = hasSpread;
    } else if (tag === SVG_OP_PUSH_LAYER) {
      if (scopes.length >= SVG_MAX_SCOPE_DEPTH) return null;
      const op = view.getFloat32((pos + 1) * 4, true), bsig = view.getFloat32((pos + 2) * 4, true);
      const sdx = view.getFloat32((pos + 3) * 4, true), sdy = view.getFloat32((pos + 4) * 4, true);
      const ssig = view.getFloat32((pos + 5) * 4, true), shadowColor = view.getUint32((pos + 6) * 4, true);
      if (
        !Number.isFinite(op) || op < 0 || op > 1 ||
        !Number.isFinite(bsig) || bsig < 0 || bsig > SVG_MAX_FILTER_SIGMA ||
        !Number.isFinite(sdx) || !Number.isFinite(sdy) ||
        !Number.isFinite(ssig) || ssig < 0 || ssig > SVG_MAX_FILTER_SIGMA
      ) {
        return null;
      }
      const shadowAlpha = (shadowColor >>> 24) & 0xff;
      if (shadowAlpha === 0 && (sdx !== 0 || sdy !== 0 || ssig !== 0 || shadowColor !== 0)) return null;
      if (pendingMorphSpread && shadowAlpha === 0) return null;
      pendingMorph = false; pendingMorphSpread = false;
      scopes.push(2);
    } else {
      if (pendingMorph) return null;
      if (tag === SVG_OP_PUSH_CLIP) {
        if (scopes.length >= SVG_MAX_SCOPE_DEPTH) return null;
        scopes.push(1);
      } else if (tag === SVG_OP_POP_CLIP) {
        if (scopes.pop() !== 1) return null;
      } else if (tag === SVG_OP_POP_LAYER) {
        if (scopes.pop() !== 2) return null;
      }
    }
    pos += 1 + payload;
  }
  if (pos !== wordCount || pendingMorph || scopes.length !== 0) return null;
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
  return `rgba(${u & 0xff},${(u >>> 8) & 0xff},${(u >>> 16) & 0xff},${((u >>> 24) & 0xff) / 255})`;
}

interface PendingGradient {
  kind: 'linear' | 'radial';
  x1: number; y1: number; x2: number; y2: number;
  cx: number; cy: number; r: number; fx: number; fy: number; fr: number;
  stops: Array<{ offset: number; color: number }>;
}

function makeCanvasGradient(ctx: CanvasRenderingContext2D, g: PendingGradient): CanvasGradient | string | null {
  if (g.stops.length < 2) return null;
  const grad = g.kind === 'linear'
    ? ctx.createLinearGradient(g.x1, g.y1, g.x2, g.y2)
    : ctx.createRadialGradient(g.fx, g.fy, g.fr, g.cx, g.cy, g.r);
  for (const s of g.stops) grad.addColorStop(Math.max(0, Math.min(1, s.offset)), rgbaToCss(s.color));
  return grad;
}

/** O(len) 1D sliding-window monotonic deque erode/dilate with zero-padded boundaries. */
function morph1D(src: Uint8Array | Float32Array, dst: Uint8Array | Float32Array, len: number, stride: number, off0: number, r: number, dilate: boolean, q: Int32Array): void {
  let head = 0, tail = 0;
  const push = (p: number): void => {
    const v = src[off0 + p * stride]!;
    if (dilate) while (tail > head && src[off0 + q[tail - 1]! * stride]! <= v) tail--;
    else while (tail > head && src[off0 + q[tail - 1]! * stride]! >= v) tail--;
    q[tail++] = p;
  };
  for (let p = 0, lim = Math.min(r, len); p < lim; p++) push(p);
  for (let i = 0; i < len; i++) {
    if (i + r < len) push(i + r);
    while (head < tail && q[head]! + r < i) head++;
    dst[off0 + i * stride] = (!dilate && (i < r || i + r >= len)) ? 0 : src[off0 + q[head]! * stride]!;
  }
}

/** O(W * H) separable horizontal+vertical erode (`dilate=false`) or dilate (`dilate=true`) on straight RGBA ImageData. */
export function applyMorphologyRgba(data: Uint8ClampedArray, w: number, h: number, dilate: boolean, rxPx: number, ryPx: number): void {
  const rx = Math.max(0, Math.min(SVG_MAX_MORPHOLOGY_RADIUS, Math.round(Number.isFinite(rxPx) ? Math.max(0, rxPx) : 0)));
  const ry = Math.max(0, Math.min(SVG_MAX_MORPHOLOGY_RADIUS, Math.round(Number.isFinite(ryPx) ? Math.max(0, ryPx) : 0)));
  if (w <= 0 || h <= 0 || (rx === 0 && ry === 0)) return;
  const premul = new Uint8Array(w * h * 4), tmp = new Uint8Array(w * h * 4), q = new Int32Array(Math.max(w, h));
  for (let i = 0; i < w * h * 4; i += 4) {
    const a = data[i + 3]!;
    premul[i] = ((data[i]! * a + 127) / 255) | 0; premul[i + 1] = ((data[i + 1]! * a + 127) / 255) | 0;
    premul[i + 2] = ((data[i + 2]! * a + 127) / 255) | 0; premul[i + 3] = a;
  }
  if (rx > 0) {
    for (let y = 0; y < h; y++) for (let c = 0; c < 4; c++) morph1D(premul, tmp, w, 4, y * w * 4 + c, rx, dilate, q);
  } else { tmp.set(premul); }
  const out = ry > 0 ? premul : tmp;
  if (ry > 0) {
    for (let x = 0; x < w; x++) for (let c = 0; c < 4; c++) morph1D(tmp, premul, h, w * 4, x * 4 + c, ry, dilate, q);
  }
  for (let d = 0; d < w * h * 4; d += 4) {
    const a = out[d + 3]!;
    if (a === 0) { data[d] = data[d + 1] = data[d + 2] = data[d + 3] = 0; continue; }
    const r = out[d]!, g = out[d + 1]!, b = out[d + 2]!;
    data[d] = Math.min(255, (((r < a ? r : a) * 255 + (a >> 1)) / a) | 0);
    data[d + 1] = Math.min(255, (((g < a ? g : a) * 255 + (a >> 1)) / a) | 0);
    data[d + 2] = Math.min(255, (((b < a ? b : a) * 255 + (a >> 1)) / a) | 0);
    data[d + 3] = a;
  }
}

function makeGaussKernel(sigma: number): { rad: number; kern: Float32Array } {
  const rad = Math.max(0, Math.min(64, Number.isFinite(sigma) && sigma > 0.05 ? Math.ceil(sigma * 3) : 0));
  if (rad === 0) return { rad: 0, kern: new Float32Array(0) };
  const klen = 2 * rad + 1, kern = new Float32Array(klen), inv2 = 1 / (2 * sigma * sigma);
  let sum = 0;
  for (let i = -rad; i <= rad; i++) { const v = Math.exp(-(i * i) * inv2); kern[i + rad] = v; sum += v; }
  for (let i = 0; i < klen; i++) kern[i] = kern[i]! / sum;
  return { rad, kern };
}

/** Separable 2-pass Gaussian blur on straight RGBA ImageData with independent per-axis sigmas. */
export function applyBlurRgba(data: Uint8ClampedArray, w: number, h: number, sigmaX: number, sigmaY = sigmaX): void {
  const kx = makeGaussKernel(sigmaX), ky = makeGaussKernel(sigmaY);
  if (w <= 0 || h <= 0 || (kx.rad === 0 && ky.rad === 0)) return;
  const tmp = new Float32Array(w * h * 4);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const d = (y * w + x) * 4;
    if (kx.rad === 0) {
      const pa = data[d + 3]! / 255;
      tmp[d] = data[d]! * pa; tmp[d + 1] = data[d + 1]! * pa; tmp[d + 2] = data[d + 2]! * pa; tmp[d + 3] = pa;
      continue;
    }
    let r = 0, g = 0, b = 0, a = 0;
    for (let k = Math.max(-kx.rad, -x), end = Math.min(kx.rad, w - 1 - x); k <= end; k++) {
      const o = (y * w + x + k) * 4, kw = kx.kern[k + kx.rad]!, pa = data[o + 3]! / 255;
      if (pa === 0) continue;
      a += pa * kw; r += data[o]! * pa * kw; g += data[o + 1]! * pa * kw; b += data[o + 2]! * pa * kw;
    }
    tmp[d] = r; tmp[d + 1] = g; tmp[d + 2] = b; tmp[d + 3] = a;
  }
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const d = (y * w + x) * 4;
    let r = 0, g = 0, b = 0, a = 0;
    if (ky.rad === 0) {
      r = tmp[d]!; g = tmp[d + 1]!; b = tmp[d + 2]!; a = tmp[d + 3]!;
    } else {
      for (let k = Math.max(-ky.rad, -y), end = Math.min(ky.rad, h - 1 - y); k <= end; k++) {
        const o = ((y + k) * w + x) * 4, kw = ky.kern[k + ky.rad]!;
        r += tmp[o]! * kw; g += tmp[o + 1]! * kw; b += tmp[o + 2]! * kw; a += tmp[o + 3]! * kw;
      }
    }
    const a8 = Math.min(255, Math.round(a * 255));
    if (a8 === 0) { data[d] = data[d + 1] = data[d + 2] = data[d + 3] = 0; continue; }
    const invA = 1 / a;
    data[d] = Math.min(255, Math.round(r * invA)); data[d + 1] = Math.min(255, Math.round(g * invA));
    data[d + 2] = Math.min(255, Math.round(b * invA)); data[d + 3] = a8;
  }
}

/** Shifts source alpha by `(dx, dy)`, applies independent per-axis signed spread morphology + blur, and composites `src` over the tinted shadow. */
export function applyShadowSpreadRgba(
  src: Uint8ClampedArray, w: number, h: number, dx: number, dy: number,
  spreadX: number, sigmaX: number, shadowRgba: number, spreadY = spreadX, sigmaY = sigmaX,
): void {
  const n = w * h, alpha = new Float32Array(n);
  const idx = Math.round(Number.isFinite(dx) ? dx : 0), idy = Math.round(Number.isFinite(dy) ? dy : 0);
  for (let y = 0; y < h; y++) {
    const sy = y - idy;
    if (sy < 0 || sy >= h) continue;
    for (let x = 0; x < w; x++) {
      const sx = x - idx;
      if (sx >= 0 && sx < w) alpha[y * w + x] = src[(sy * w + sx) * 4 + 3]! / 255;
    }
  }
  const srX = Math.max(0, Math.min(SVG_MAX_MORPHOLOGY_RADIUS, Math.round(Number.isFinite(spreadX) ? Math.abs(spreadX) : 0)));
  const srY = Math.max(0, Math.min(SVG_MAX_MORPHOLOGY_RADIUS, Math.round(Number.isFinite(spreadY) ? Math.abs(spreadY) : 0)));
  if (srX > 0 || srY > 0) {
    const dil = (spreadX !== 0 ? spreadX : spreadY) > 0;
    const tmp = new Float32Array(n), q = new Int32Array(Math.max(w, h));
    if (srX > 0) for (let y = 0; y < h; y++) morph1D(alpha, tmp, w, 1, y * w, srX, dil, q);
    else tmp.set(alpha);
    if (srY > 0) for (let x = 0; x < w; x++) morph1D(tmp, alpha, h, w, x, srY, dil, q);
    else alpha.set(tmp);
  }
  const kx = makeGaussKernel(sigmaX), ky = makeGaussKernel(sigmaY);
  if (kx.rad > 0 || ky.rad > 0) {
    const tmp = new Float32Array(n);
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
      if (kx.rad === 0) { tmp[y * w + x] = alpha[y * w + x]!; continue; }
      let a = 0; for (let k = -kx.rad; k <= kx.rad; k++) if (x + k >= 0 && x + k < w) a += alpha[y * w + x + k]! * kx.kern[k + kx.rad]!; tmp[y * w + x] = a;
    }
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
      if (ky.rad === 0) { alpha[y * w + x] = tmp[y * w + x]!; continue; }
      let a = 0; for (let k = -ky.rad; k <= ky.rad; k++) if (y + k >= 0 && y + k < h) a += tmp[(y + k) * w + x]! * ky.kern[k + ky.rad]!; alpha[y * w + x] = a;
    }
  }
  const u = shadowRgba >>> 0, shR = u & 0xff, shG = (u >>> 8) & 0xff, shB = (u >>> 16) & 0xff, shA = ((u >>> 24) & 0xff) / 255;
  for (let i = 0; i < n; i++) {
    const o = i * 4, fa = src[o + 3]! / 255, sa = alpha[i]! * shA, oa = fa + sa * (1 - fa);
    if (oa <= 0) { src[o] = src[o + 1] = src[o + 2] = src[o + 3] = 0; continue; }
    src[o] = Math.min(255, Math.round((src[o]! * fa + shR * sa * (1 - fa)) / oa));
    src[o + 1] = Math.min(255, Math.round((src[o + 1]! * fa + shG * sa * (1 - fa)) / oa));
    src[o + 2] = Math.min(255, Math.round((src[o + 2]! * fa + shB * sa * (1 - fa)) / oa));
    src[o + 3] = Math.min(255, Math.round(oa * 255));
  }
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
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) return false;
  const opacity = options.opacity === undefined ? 1 : Number.isFinite(options.opacity) ? Math.max(0, Math.min(1, options.opacity)) : 1;
  if (opacity <= 0) return false;
  const bytes = toSvgPictureBytes(input);
  const hdr = parseSvgPictureHeader(bytes);
  if (!hdr) return false;

  const fit = options.fit ?? 'contain';
  const sx = fit === 'fill' ? width / hdr.viewBoxW : fit === 'cover' ? Math.max(width / hdr.viewBoxW, height / hdr.viewBoxH) : Math.min(width / hdr.viewBoxW, height / hdr.viewBoxH);
  const sy = fit === 'fill' ? height / hdr.viewBoxH : sx;
  if (!Number.isFinite(sx) || !Number.isFinite(sy) || sx <= 0 || sy <= 0) return false;
  const tx = (width - hdr.viewBoxW * sx) * 0.5 - hdr.viewBoxX * sx;
  const ty = (height - hdr.viewBoxH * sy) * 0.5 - hdr.viewBoxY * sy;

  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const callerCtm = typeof ctx.getTransform === 'function' ? ctx.getTransform() : null;
  const ctmSx = callerCtm ? Math.max(1e-3, Math.hypot(callerCtm.a, callerCtm.b)) : 1;
  const ctmSy = callerCtm ? Math.max(1e-3, Math.hypot(callerCtm.c, callerCtm.d)) : 1;
  ctx.save();
  if (opacity < 1) ctx.globalAlpha *= opacity;
  ctx.beginPath();
  ctx.rect(0, 0, width, height);
  ctx.clip();
  if (options.mirrorHorizontal) { ctx.translate(width, 0); ctx.scale(-1, 1); }
  ctx.translate(tx, ty);
  ctx.scale(sx, sy);

  let hasPath = false, open = false, startX = 0, startY = 0, curX = 0, curY = 0, dashOffset = 0;
  let fillGrad: PendingGradient | null = null, strokeGrad: PendingGradient | null = null, activeGrad: PendingGradient | null = null;
  const dashes: number[] = [];
  let pendingMorph: { op: number; rx: number; ry: number; spread: number } | null = null;
  const layerStack: Array<{ parent: CanvasRenderingContext2D; canvas: OffscreenCanvasLike | null; parentIsOffscreen: boolean; restoreCtm: DOMMatrix | null; prevSx: number; prevSy: number; actualSx: number; actualSy: number; opacity: number; blur: number; sdx: number; sdy: number; ssig: number; scolor: number; morph: { op: number; rx: number; ry: number; spread: number } | null }> = [];
  let activeCtx: CanvasRenderingContext2D = ctx;
  let curSx = ctmSx, curSy = ctmSy;
  const makeOffscreen = (w: number, h: number): OffscreenCanvasLike | null => {
    if (options.createOffscreenCanvas) return options.createOffscreenCanvas(w, h);
    if (typeof OffscreenCanvas !== 'undefined') return new OffscreenCanvas(w, h) as unknown as OffscreenCanvasLike;
    if (typeof document !== 'undefined' && typeof document.createElement === 'function') {
      const c = document.createElement('canvas'); c.width = w; c.height = h; return c as unknown as OffscreenCanvasLike;
    }
    return null;
  };
  const ensurePath = (): void => {
    if (!hasPath) { ctx.beginPath(); hasPath = true; }
    if (!open) { ctx.moveTo(curX, curY); startX = curX; startY = curY; open = true; }
  };

  let clipDepth = 0;
  let pos = SVG_HEADER_WORDS;
  try {
  for (let i = 0; i < hdr.opCount; i++) {
    const tag = view.getUint32(pos * 4, true);
    const payload = opPayloadWords(tag);
    switch (tag) {
      case SVG_OP_MOVE_TO: {
        activeGrad = null;
        if (!hasPath) { ctx.beginPath(); hasPath = true; }
        const x = view.getFloat32((pos + 1) * 4, true), y = view.getFloat32((pos + 2) * 4, true);
        ctx.moveTo(x, y); startX = curX = x; startY = curY = y; open = true;
        break;
      }
      case SVG_OP_LINE_TO: {
        activeGrad = null; ensurePath();
        const x = view.getFloat32((pos + 1) * 4, true), y = view.getFloat32((pos + 2) * 4, true);
        ctx.lineTo(x, y); curX = x; curY = y;
        break;
      }
      case SVG_OP_QUAD_TO: {
        activeGrad = null; ensurePath();
        const cx = view.getFloat32((pos + 1) * 4, true), cy = view.getFloat32((pos + 2) * 4, true);
        const x = view.getFloat32((pos + 3) * 4, true), y = view.getFloat32((pos + 4) * 4, true);
        ctx.quadraticCurveTo(cx, cy, x, y); curX = x; curY = y;
        break;
      }
      case SVG_OP_CUBIC_TO: {
        activeGrad = null; ensurePath();
        const c1x = view.getFloat32((pos + 1) * 4, true), c1y = view.getFloat32((pos + 2) * 4, true);
        const c2x = view.getFloat32((pos + 3) * 4, true), c2y = view.getFloat32((pos + 4) * 4, true);
        const x = view.getFloat32((pos + 5) * 4, true), y = view.getFloat32((pos + 6) * 4, true);
        ctx.bezierCurveTo(c1x, c1y, c2x, c2y, x, y); curX = x; curY = y;
        break;
      }
      case SVG_OP_CLOSE: {
        activeGrad = null;
        if (open) { ctx.closePath(); curX = startX; curY = startY; open = false; }
        break;
      }
      case SVG_OP_BEGIN_LINEAR_GRADIENT: {
        const slot = view.getUint32((pos + 1) * 4, true);
        const g: PendingGradient = {
          kind: 'linear', x1: view.getFloat32((pos + 3) * 4, true), y1: view.getFloat32((pos + 4) * 4, true),
          x2: view.getFloat32((pos + 5) * 4, true), y2: view.getFloat32((pos + 6) * 4, true),
          cx: 0, cy: 0, r: 0, fx: 0, fy: 0, fr: 0, stops: [],
        };
        if (slot === 0) fillGrad = g; else if (slot === 1) strokeGrad = g;
        activeGrad = g;
        break;
      }
      case SVG_OP_BEGIN_RADIAL_GRADIENT: {
        const slot = view.getUint32((pos + 1) * 4, true);
        const g: PendingGradient = {
          kind: 'radial', x1: 0, y1: 0, x2: 0, y2: 0,
          cx: view.getFloat32((pos + 3) * 4, true), cy: view.getFloat32((pos + 4) * 4, true),
          r: view.getFloat32((pos + 5) * 4, true), fx: view.getFloat32((pos + 6) * 4, true),
          fy: view.getFloat32((pos + 7) * 4, true), fr: view.getFloat32((pos + 8) * 4, true), stops: [],
        };
        if (slot === 0) fillGrad = g; else if (slot === 1) strokeGrad = g;
        activeGrad = g;
        break;
      }
      case SVG_OP_GRADIENT_STOP: {
        if (activeGrad) activeGrad.stops.push({ offset: view.getFloat32((pos + 1) * 4, true), color: view.getUint32((pos + 2) * 4, true) });
        break;
      }
      case SVG_OP_STROKE_DASH_PAIR: {
        activeGrad = null;
        dashes.push(view.getFloat32((pos + 1) * 4, true), view.getFloat32((pos + 2) * 4, true));
        break;
      }
      case SVG_OP_STROKE_DASH_OFFSET: {
        activeGrad = null; dashOffset = view.getFloat32((pos + 1) * 4, true);
        break;
      }
      case SVG_OP_PAINT_PATH: {
        activeGrad = null;
        const flags = view.getUint32((pos + 1) * 4, true), fillWord = view.getUint32((pos + 2) * 4, true);
        const strokeWord = view.getUint32((pos + 3) * 4, true), strokeWidth = view.getFloat32((pos + 4) * 4, true);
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
            ctx.lineCap = (flags & SVG_PAINT_STROKE_CAP_BUTT) !== 0 ? 'butt' : (flags & SVG_PAINT_STROKE_CAP_SQUARE) !== 0 ? 'square' : 'round';
            ctx.lineJoin = (flags & SVG_PAINT_STROKE_JOIN_MITER) !== 0 ? 'miter' : (flags & SVG_PAINT_STROKE_JOIN_BEVEL) !== 0 ? 'bevel' : 'round';
            if (typeof ctx.setLineDash === 'function') { ctx.setLineDash(dashes.length > 0 ? dashes : []); ctx.lineDashOffset = dashOffset; }
            if ((flags & SVG_PAINT_STROKE_GRADIENT) !== 0 && strokeGrad) {
              const style = makeCanvasGradient(ctx, strokeGrad);
              if (style) { ctx.strokeStyle = style; ctx.stroke(); }
            } else {
              const rgba = resolveSvgPaintRgba(strokeWord, (flags & SVG_PAINT_STROKE_CURRENT_COLOR) !== 0, options.tintRgba);
              if (((rgba >>> 24) & 0xff) !== 0) { ctx.strokeStyle = rgbaToCss(rgba); ctx.stroke(); }
            }
          }
        }
        hasPath = false; open = false; fillGrad = null; strokeGrad = null; dashes.length = 0; dashOffset = 0; pendingMorph = null;
        break;
      }
      case SVG_OP_PUSH_CLIP: {
        activeGrad = null; pendingMorph = null;
        const evenOdd = view.getUint32((pos + 1) * 4, true) !== 0;
        ctx.save(); clipDepth++;
        if (hasPath) ctx.clip(evenOdd ? 'evenodd' : 'nonzero');
        hasPath = false; open = false;
        break;
      }
      case SVG_OP_POP_CLIP: { activeGrad = null; pendingMorph = null; if (clipDepth > 0) { clipDepth--; ctx.restore(); } break; }
      case SVG_OP_SET_LAYER_MORPHOLOGY: {
        activeGrad = null;
        pendingMorph = { op: view.getUint32((pos + 1) * 4, true), rx: view.getFloat32((pos + 2) * 4, true), ry: view.getFloat32((pos + 3) * 4, true), spread: view.getFloat32((pos + 4) * 4, true) };
        break;
      }
      case SVG_OP_PUSH_LAYER: {
        activeGrad = null;
        const morph = pendingMorph; pendingMorph = null;
        const layerOpacity = view.getFloat32((pos + 1) * 4, true), blurSigma = view.getFloat32((pos + 2) * 4, true);
        const shadowDx = view.getFloat32((pos + 3) * 4, true), shadowDy = view.getFloat32((pos + 4) * 4, true);
        const shadowSigma = view.getFloat32((pos + 5) * 4, true), shadowColor = view.getUint32((pos + 6) * 4, true);
        const ow = Math.max(1, Math.min(4096, Math.ceil(width * curSx))), oh = Math.max(1, Math.min(4096, Math.ceil(height * curSy)));
        const actualSx = ow / width, actualSy = oh / height;
        const anisoFilter = (Math.abs(sx * actualSx - sy * actualSy) > 1e-4 || Math.abs(sx * curSx - sy * curSy) > 1e-4)
          && ((Number.isFinite(blurSigma) && blurSigma > 0) || ((shadowColor >>> 24) & 0xff) !== 0);
        const needsOffscreen = Boolean(morph && (morph.rx > 0 || morph.ry > 0 || morph.spread !== 0))
          || (Number.isFinite(blurSigma) && blurSigma > 0 && ((shadowColor >>> 24) & 0xff) !== 0)
          || anisoFilter;
        const parentIsOffscreen = layerStack.some((f) => f.canvas !== null);
        const restoreCtm = parentIsOffscreen ? null : callerCtm;
        const off = needsOffscreen ? makeOffscreen(ow, oh) : null;
        const offCtx = off?.getContext('2d') ?? null;
        if (off && offCtx) {
          offCtx.save();
          offCtx.scale(actualSx, actualSy);
          if (options.mirrorHorizontal) { offCtx.translate(width, 0); offCtx.scale(-1, 1); }
          offCtx.translate(tx, ty);
          offCtx.scale(sx, sy);
          layerStack.push({ parent: activeCtx, canvas: off, parentIsOffscreen, restoreCtm, prevSx: curSx, prevSy: curSy, actualSx, actualSy, opacity: layerOpacity, blur: blurSigma, sdx: shadowDx, sdy: shadowDy, ssig: shadowSigma, scolor: shadowColor, morph });
          curSx = actualSx; curSy = actualSy; activeCtx = offCtx; ctx = offCtx;
        } else {
          ctx.save();
          if (Number.isFinite(layerOpacity) && layerOpacity < 1) ctx.globalAlpha *= Math.max(0, layerOpacity);
          const filters: string[] = [];
          if (Number.isFinite(blurSigma) && blurSigma > 0) {
            filters.push(`blur(${Math.min(SVG_MAX_FILTER_SIGMA, blurSigma * sy * curSy)}px)`);
          }
          if (((shadowColor >>> 24) & 0xff) !== 0 && Number.isFinite(shadowDx) && Number.isFinite(shadowDy)) {
            const sdxPx = (options.mirrorHorizontal ? -shadowDx : shadowDx) * sx * curSx;
            const sdyPx = shadowDy * sy * curSy;
            const ssigPx = Number.isFinite(shadowSigma) && shadowSigma > 0 ? Math.min(SVG_MAX_FILTER_SIGMA, shadowSigma * sy * curSy) : 0;
            filters.push(`drop-shadow(${sdxPx}px ${sdyPx}px ${ssigPx}px ${rgbaToCss(shadowColor)})`);
          }
          if (filters.length > 0 && typeof ctx.filter === 'string') {
            ctx.filter = ctx.filter && ctx.filter !== 'none' ? `${ctx.filter} ${filters.join(' ')}` : filters.join(' ');
          }
          layerStack.push({ parent: activeCtx, canvas: null, parentIsOffscreen, restoreCtm, prevSx: curSx, prevSy: curSy, actualSx: curSx, actualSy: curSy, opacity: layerOpacity, blur: blurSigma, sdx: shadowDx, sdy: shadowDy, ssig: shadowSigma, scolor: shadowColor, morph });
        }
        break;
      }
      case SVG_OP_POP_LAYER: {
        activeGrad = null; pendingMorph = null;
        const frame = layerStack.pop();
        if (!frame) break;
        if (frame.canvas) {
          ctx.restore();
          if (typeof ctx.getImageData === 'function' && typeof ctx.putImageData === 'function') {
            const img = ctx.getImageData(0, 0, frame.canvas.width, frame.canvas.height);
            const effSx = sx * frame.actualSx, effSy = sy * frame.actualSy;
            if (frame.morph && (frame.morph.rx > 0 || frame.morph.ry > 0)) {
              applyMorphologyRgba(img.data, frame.canvas.width, frame.canvas.height, frame.morph.op === 1, frame.morph.rx * effSx, frame.morph.ry * effSy);
            }
            if (Number.isFinite(frame.blur) && frame.blur > 0) {
              applyBlurRgba(img.data, frame.canvas.width, frame.canvas.height, frame.blur * effSx, frame.blur * effSy);
            }
            if (((frame.scolor >>> 24) & 0xff) !== 0) {
              const dxPx = frame.sdx * (options.mirrorHorizontal ? -effSx : effSx), dyPx = frame.sdy * effSy;
              const spread = frame.morph?.spread ?? 0;
              applyShadowSpreadRgba(
                img.data, frame.canvas.width, frame.canvas.height, dxPx, dyPx,
                spread * effSx, frame.ssig * effSx, frame.scolor, spread * effSy, frame.ssig * effSy,
              );
            }
            ctx.putImageData(img, 0, 0);
          }
          curSx = frame.prevSx; curSy = frame.prevSy; activeCtx = frame.parent; ctx = frame.parent;
          ctx.save();
          if (frame.restoreCtm && typeof ctx.setTransform === 'function') {
            ctx.setTransform(frame.restoreCtm);
          } else if (frame.parentIsOffscreen && typeof ctx.setTransform === 'function') {
            ctx.setTransform(frame.prevSx, 0, 0, frame.prevSy, 0, 0);
          } else {
            ctx.scale(1 / sx, 1 / sy); ctx.translate(-tx, -ty);
            if (options.mirrorHorizontal) { ctx.scale(-1, 1); ctx.translate(-width, 0); }
          }
          if (Number.isFinite(frame.opacity) && frame.opacity < 1) ctx.globalAlpha *= Math.max(0, frame.opacity);
          if (typeof ctx.drawImage === 'function') ctx.drawImage(frame.canvas as unknown as CanvasImageSource, 0, 0, width, height);
          ctx.restore();
        } else {
          ctx.restore();
        }
        break;
      }
      default:
        break;
    }
    pos += 1 + payload;
  }
  } finally {
    while (layerStack.length > 0) {
      const f = layerStack.pop()!;
      ctx.restore();
      if (f.canvas) { curSx = f.prevSx; curSy = f.prevSy; activeCtx = f.parent; ctx = f.parent; }
    }
    while (clipDepth > 0) { clipDepth--; ctx.restore(); }
    ctx.restore();
  }
  return true;
}
