import { NvLottieFit } from '../ts/nv_lottie_tables.generated.ts';

export const LOTTIE_CMD_MOVE = 0;
export const LOTTIE_CMD_LINE = 1;
export const LOTTIE_CMD_CUBIC = 2;
export const LOTTIE_CMD_CLOSE = 3;

const KAPPA = 0.5522848;

export function lottieClamp(v: number, lo: number, hi: number): number {
  return v < lo ? lo : v > hi ? hi : v;
}

export function lottiePosMod(x: number, m: number): number {
  const r = x % m;
  return r < 0.0 ? r + m : r;
}

/**
 * Growable typed-array path command buffer (zero per-command object allocations).
 */
export class LottiePathBuf {
  kinds: Uint8Array = new Uint8Array(256);
  coords: Float32Array = new Float32Array(256 * 6);
  count = 0;

  clear(): void {
    this.count = 0;
  }

  truncate(n: number): void {
    this.count = n;
  }

  private ensure(need: number): void {
    if (need <= this.kinds.length) return;
    let cap = this.kinds.length;
    while (cap < need) cap *= 2;
    const nk = new Uint8Array(cap);
    nk.set(this.kinds.subarray(0, this.count));
    const nc = new Float32Array(cap * 6);
    nc.set(this.coords.subarray(0, this.count * 6));
    this.kinds = nk;
    this.coords = nc;
  }

  moveTo(x: number, y: number): void {
    this.ensure(this.count + 1);
    const i = this.count++;
    this.kinds[i] = LOTTIE_CMD_MOVE;
    const o = i * 6;
    this.coords[o] = x;
    this.coords[o + 1] = y;
  }

  lineTo(x: number, y: number): void {
    this.ensure(this.count + 1);
    const i = this.count++;
    this.kinds[i] = LOTTIE_CMD_LINE;
    const o = i * 6;
    this.coords[o] = x;
    this.coords[o + 1] = y;
  }

  cubicTo(x1: number, y1: number, x2: number, y2: number, x3: number, y3: number): void {
    this.ensure(this.count + 1);
    const i = this.count++;
    this.kinds[i] = LOTTIE_CMD_CUBIC;
    const o = i * 6;
    this.coords[o] = x1;
    this.coords[o + 1] = y1;
    this.coords[o + 2] = x2;
    this.coords[o + 3] = y2;
    this.coords[o + 4] = x3;
    this.coords[o + 5] = y3;
  }

  close(): void {
    this.ensure(this.count + 1);
    this.kinds[this.count++] = LOTTIE_CMD_CLOSE;
  }

  appendSlice(src: LottiePathBuf, start: number, end: number): void {
    const n = end - start;
    if (n <= 0) return;
    this.ensure(this.count + n);
    this.kinds.set(src.kinds.subarray(start, end), this.count);
    this.coords.set(src.coords.subarray(start * 6, end * 6), this.count * 6);
    this.count += n;
  }
}

export function lottieComputeFit(
  cw: number,
  ch: number,
  dw: number,
  dh: number,
  fit: number,
  out6: Float32Array,
): void {
  if (
    !Number.isFinite(cw) ||
    !Number.isFinite(ch) ||
    !Number.isFinite(dw) ||
    !Number.isFinite(dh) ||
    cw <= 0.0 ||
    ch <= 0.0 ||
    dw <= 0.0 ||
    dh <= 0.0
  ) {
    out6[0] = 1.0;
    out6[1] = 0.0;
    out6[2] = 0.0;
    out6[3] = 1.0;
    out6[4] = 0.0;
    out6[5] = 0.0;
    return;
  }
  const rx = dw / cw;
  const ry = dh / ch;
  if (fit === NvLottieFit.FILL) {
    out6[0] = rx;
    out6[1] = 0.0;
    out6[2] = 0.0;
    out6[3] = ry;
    out6[4] = 0.0;
    out6[5] = 0.0;
    return;
  }
  const s = fit === NvLottieFit.COVER ? Math.max(rx, ry) : Math.min(rx, ry);
  out6[0] = s;
  out6[1] = 0.0;
  out6[2] = 0.0;
  out6[3] = s;
  out6[4] = (dw - cw * s) * 0.5;
  out6[5] = (dh - ch * s) * 0.5;
}

export function lottieBuildMatrix(
  ax: number,
  ay: number,
  px: number,
  py: number,
  sxPct: number,
  syPct: number,
  rotDeg: number,
  out6: Float32Array,
): void {
  const sx = sxPct * 0.01;
  const sy = syPct * 0.01;
  const rad = rotDeg * (Math.PI / 180.0);
  const s = Math.sin(rad);
  const c = Math.cos(rad);
  const ma = c * sx;
  const mb = s * sx;
  const mc = -s * sy;
  const md = c * sy;
  out6[0] = ma;
  out6[1] = mb;
  out6[2] = mc;
  out6[3] = md;
  out6[4] = px - (ma * ax + mc * ay);
  out6[5] = py - (mb * ax + md * ay);
}

export function lottieMulMatrix(
  a: Float32Array,
  aOff: number,
  b: Float32Array,
  bOff: number,
  out: Float32Array,
  outOff: number,
): void {
  const a0 = a[aOff];
  const a1 = a[aOff + 1];
  const a2 = a[aOff + 2];
  const a3 = a[aOff + 3];
  const a4 = a[aOff + 4];
  const a5 = a[aOff + 5];
  const b0 = b[bOff];
  const b1 = b[bOff + 1];
  const b2 = b[bOff + 2];
  const b3 = b[bOff + 3];
  const b4 = b[bOff + 4];
  const b5 = b[bOff + 5];
  out[outOff] = a0 * b0 + a2 * b1;
  out[outOff + 1] = a1 * b0 + a3 * b1;
  out[outOff + 2] = a0 * b2 + a2 * b3;
  out[outOff + 3] = a1 * b2 + a3 * b3;
  out[outOff + 4] = a0 * b4 + a2 * b5 + a4;
  out[outOff + 5] = a1 * b4 + a3 * b5 + a5;
}

export function lottieApproxScale(m: Float32Array, off: number): number {
  const m0 = m[off];
  const m1 = m[off + 1];
  const m2 = m[off + 2];
  const m3 = m[off + 3];
  return 0.5 * (Math.hypot(m0, m1) + Math.hypot(m2, m3));
}

export function lottieSolveEasing(
  u: number,
  ox: number,
  oy: number,
  ix: number,
  iy: number,
): number {
  if (u <= 0.0) return 0.0;
  if (u >= 1.0) return 1.0;
  if (Math.abs(ox - oy) < 1e-5 && Math.abs(ix - iy) < 1e-5) return u;
  const x1 = lottieClamp(ox, 0.0, 1.0);
  const x2 = lottieClamp(ix, 0.0, 1.0);
  const ax = 3.0 * x1 - 3.0 * x2 + 1.0;
  const bx = 3.0 * x2 - 6.0 * x1;
  const cx = 3.0 * x1;
  let t = u;
  let lo = 0.0;
  let hi = 1.0;
  for (let it = 0; it < 8; it++) {
    const x = ((ax * t + bx) * t + cx) * t - u;
    if (Math.abs(x) < 1e-5) break;
    if (x < 0.0) {
      lo = t;
    } else {
      hi = t;
    }
    const dx = (3.0 * ax * t + 2.0 * bx) * t + cx;
    if (Math.abs(dx) > 1e-5) {
      const next = t - x / dx;
      if (next > lo && next < hi) {
        t = next;
        continue;
      }
    }
    t = 0.5 * (lo + hi);
  }
  const ay = 3.0 * oy - 3.0 * iy + 1.0;
  const by = 3.0 * iy - 6.0 * oy;
  const cy = 3.0 * oy;
  return ((ay * t + by) * t + cy) * t;
}

function moveT(out: LottiePathBuf, xf: Float32Array, off: number, x: number, y: number): void {
  out.moveTo(
    xf[off] * x + xf[off + 2] * y + xf[off + 4],
    xf[off + 1] * x + xf[off + 3] * y + xf[off + 5],
  );
}

function lineT(out: LottiePathBuf, xf: Float32Array, off: number, x: number, y: number): void {
  out.lineTo(
    xf[off] * x + xf[off + 2] * y + xf[off + 4],
    xf[off + 1] * x + xf[off + 3] * y + xf[off + 5],
  );
}

function cubicT(
  out: LottiePathBuf,
  xf: Float32Array,
  off: number,
  x1: number,
  y1: number,
  x2: number,
  y2: number,
  x3: number,
  y3: number,
): void {
  const m0 = xf[off];
  const m1 = xf[off + 1];
  const m2 = xf[off + 2];
  const m3 = xf[off + 3];
  const m4 = xf[off + 4];
  const m5 = xf[off + 5];
  out.cubicTo(
    m0 * x1 + m2 * y1 + m4,
    m1 * x1 + m3 * y1 + m5,
    m0 * x2 + m2 * y2 + m4,
    m1 * x2 + m3 * y2 + m5,
    m0 * x3 + m2 * y3 + m4,
    m1 * x3 + m3 * y3 + m5,
  );
}

export function lottieEmitRect(
  cx: number,
  cy: number,
  w: number,
  h: number,
  radius: number,
  ccw: boolean,
  xf: Float32Array,
  xfOff: number,
  out: LottiePathBuf,
): void {
  const hw = Math.abs(w) * 0.5;
  const hh = Math.abs(h) * 0.5;
  if (hw <= 1e-5 || hh <= 1e-5) return;
  const r = Math.min(Math.max(radius, 0.0), Math.min(hw, hh));
  const l = cx - hw;
  const ri = cx + hw;
  const t = cy - hh;
  const b = cy + hh;
  if (r <= 1e-4) {
    if (ccw) {
      moveT(out, xf, xfOff, ri, t);
      lineT(out, xf, xfOff, l, t);
      lineT(out, xf, xfOff, l, b);
      lineT(out, xf, xfOff, ri, b);
    } else {
      moveT(out, xf, xfOff, ri, t);
      lineT(out, xf, xfOff, ri, b);
      lineT(out, xf, xfOff, l, b);
      lineT(out, xf, xfOff, l, t);
    }
    out.close();
    return;
  }
  const k = r * (1.0 - KAPPA);
  if (ccw) {
    moveT(out, xf, xfOff, ri - r, t);
    lineT(out, xf, xfOff, l + r, t);
    cubicT(out, xf, xfOff, l + k, t, l, t + k, l, t + r);
    lineT(out, xf, xfOff, l, b - r);
    cubicT(out, xf, xfOff, l, b - k, l + k, b, l + r, b);
    lineT(out, xf, xfOff, ri - r, b);
    cubicT(out, xf, xfOff, ri - k, b, ri, b - k, ri, b - r);
    lineT(out, xf, xfOff, ri, t + r);
    cubicT(out, xf, xfOff, ri, t + k, ri - k, t, ri - r, t);
  } else {
    moveT(out, xf, xfOff, ri, t + r);
    lineT(out, xf, xfOff, ri, b - r);
    cubicT(out, xf, xfOff, ri, b - k, ri - k, b, ri - r, b);
    lineT(out, xf, xfOff, l + r, b);
    cubicT(out, xf, xfOff, l + k, b, l, b - k, l, b - r);
    lineT(out, xf, xfOff, l, t + r);
    cubicT(out, xf, xfOff, l, t + k, l + k, t, l + r, t);
    lineT(out, xf, xfOff, ri - r, t);
    cubicT(out, xf, xfOff, ri - k, t, ri, t + k, ri, t + r);
  }
  out.close();
}

export function lottieEmitEllipse(
  cx: number,
  cy: number,
  w: number,
  h: number,
  ccw: boolean,
  xf: Float32Array,
  xfOff: number,
  out: LottiePathBuf,
): void {
  const rx = Math.abs(w) * 0.5;
  const ry = Math.abs(h) * 0.5;
  if (rx <= 1e-5 || ry <= 1e-5) return;
  const kx = rx * KAPPA;
  const ky = ry * KAPPA;
  moveT(out, xf, xfOff, cx, cy - ry);
  if (ccw) {
    cubicT(out, xf, xfOff, cx - kx, cy - ry, cx - rx, cy - ky, cx - rx, cy);
    cubicT(out, xf, xfOff, cx - rx, cy + ky, cx - kx, cy + ry, cx, cy + ry);
    cubicT(out, xf, xfOff, cx + kx, cy + ry, cx + rx, cy + ky, cx + rx, cy);
    cubicT(out, xf, xfOff, cx + rx, cy - ky, cx + kx, cy - ry, cx, cy - ry);
  } else {
    cubicT(out, xf, xfOff, cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy);
    cubicT(out, xf, xfOff, cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry);
    cubicT(out, xf, xfOff, cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy);
    cubicT(out, xf, xfOff, cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry);
  }
  out.close();
}

export function lottieEmitPolystar(
  isStar: boolean,
  cx: number,
  cy: number,
  points: number,
  rotDeg: number,
  ir: number,
  orad: number,
  isPct: number,
  osPct: number,
  xf: Float32Array,
  xfOff: number,
  out: LottiePathBuf,
): void {
  const n = Math.max(3, Math.min(128, Math.floor(points)));
  const total = isStar ? n * 2 : n;
  const step = (Math.PI * 2.0) / total;
  const base = (rotDeg - 90.0) * (Math.PI / 180.0);
  const inner = Math.max(ir, 0.0);
  const outer = Math.max(orad, 0.0);
  if (outer <= 1e-5 && inner <= 1e-5) return;
  const hasR = Math.abs(isPct) > 1e-3 || Math.abs(osPct) > 1e-3;
  let pa = base;
  let px = cx + Math.cos(pa) * outer;
  let py = cy + Math.sin(pa) * outer;
  let prd = osPct * 0.01 * outer * 0.47829;
  moveT(out, xf, xfOff, px, py);
  for (let i = 1; i <= total; i++) {
    const idx = i % total;
    const na = base + idx * step;
    const isOut = !isStar || (idx & 1) === 0;
    const rad = isOut ? outer : inner;
    const nrd = (isOut ? osPct : isPct) * 0.01 * rad * 0.47829;
    const nx = cx + Math.cos(na) * rad;
    const ny = cy + Math.sin(na) * rad;
    if (hasR && (Math.abs(prd) > 1e-4 || Math.abs(nrd) > 1e-4)) {
      cubicT(
        out,
        xf,
        xfOff,
        px - Math.sin(pa) * prd,
        py + Math.cos(pa) * prd,
        nx + Math.sin(na) * nrd,
        ny - Math.cos(na) * nrd,
        nx,
        ny,
      );
    } else {
      lineT(out, xf, xfOff, nx, ny);
    }
    px = nx;
    py = ny;
    pa = na;
    prd = nrd;
  }
  out.close();
}

