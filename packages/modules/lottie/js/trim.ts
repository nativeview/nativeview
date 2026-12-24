import {
  LOTTIE_CMD_CLOSE,
  LOTTIE_CMD_CUBIC,
  LOTTIE_CMD_LINE,
  LOTTIE_CMD_MOVE,
  LottiePathBuf,
  lottieClamp,
  lottiePosMod,
} from './geometry.ts';

/**
 * Reusable typed-array trim path scratch buffers (zero allocations in steady state).
 */
export class LottieTrimScratch {
  private segs: Float32Array = new Float32Array(256 * 9);
  private segSub: Int32Array = new Int32Array(256);
  private segCount = 0;
  private subStart: Int32Array = new Int32Array(32);
  private subEnd: Int32Array = new Int32Array(32);
  private subLen: Float32Array = new Float32Array(32);
  private subCount = 0;
  private readonly tmpL: Float32Array = new Float32Array(8);
  private readonly tmpR: Float32Array = new Float32Array(8);
  private readonly tmpM: Float32Array = new Float32Array(8);
  private readonly tmpD: Float32Array = new Float32Array(8);

  private pushSeg(
    p0x: number, p0y: number, p1x: number, p1y: number,
    p2x: number, p2y: number, p3x: number, p3y: number,
    len: number, sub: number,
  ): void {
    if (this.segCount >= this.segSub.length) {
      const cap = this.segSub.length * 2;
      const ns = new Float32Array(cap * 9);
      ns.set(this.segs.subarray(0, this.segCount * 9));
      const nsub = new Int32Array(cap);
      nsub.set(this.segSub.subarray(0, this.segCount));
      this.segs = ns;
      this.segSub = nsub;
    }
    const o = this.segCount * 9;
    this.segs[o] = p0x; this.segs[o + 1] = p0y;
    this.segs[o + 2] = p1x; this.segs[o + 3] = p1y;
    this.segs[o + 4] = p2x; this.segs[o + 5] = p2y;
    this.segs[o + 6] = p3x; this.segs[o + 7] = p3y;
    this.segs[o + 8] = len;
    this.segSub[this.segCount++] = sub;
  }

  private pushSub(s: number, e: number, len: number): void {
    if (this.subCount >= this.subStart.length) {
      const cap = this.subStart.length * 2;
      const ns = new Int32Array(cap); ns.set(this.subStart.subarray(0, this.subCount));
      const ne = new Int32Array(cap); ne.set(this.subEnd.subarray(0, this.subCount));
      const nl = new Float32Array(cap); nl.set(this.subLen.subarray(0, this.subCount));
      this.subStart = ns; this.subEnd = ne; this.subLen = nl;
    }
    this.subStart[this.subCount] = s;
    this.subEnd[this.subCount] = e;
    this.subLen[this.subCount++] = len;
  }

  private static cubicLen(
    p0x: number, p0y: number, p1x: number, p1y: number,
    p2x: number, p2y: number, p3x: number, p3y: number,
  ): number {
    let px = p0x, py = p0y, sum = 0.0;
    for (let i = 1; i <= 8; i++) {
      const t = i * 0.125, mt = 1.0 - t, mt2 = mt * mt, t2 = t * t;
      const a = mt2 * mt, b = 3.0 * mt2 * t, c = 3.0 * mt * t2, d = t2 * t;
      const cx = a * p0x + b * p1x + c * p2x + d * p3x;
      const cy = a * p0y + b * p1y + c * p2y + d * p3y;
      sum += Math.hypot(cx - px, cy - py);
      px = cx; py = cy;
    }
    return sum;
  }

  private static splitCubic(
    p0x: number, p0y: number, p1x: number, p1y: number,
    p2x: number, p2y: number, p3x: number, p3y: number,
    t: number, l: Float32Array, r: Float32Array,
  ): void {
    const q0x = p0x + (p1x - p0x) * t, q0y = p0y + (p1y - p0y) * t;
    const q1x = p1x + (p2x - p1x) * t, q1y = p1y + (p2y - p1y) * t;
    const q2x = p2x + (p3x - p2x) * t, q2y = p2y + (p3y - p2y) * t;
    const r0x = q0x + (q1x - q0x) * t, r0y = q0y + (q1y - q0y) * t;
    const r1x = q1x + (q2x - q1x) * t, r1y = q1y + (q2y - q1y) * t;
    const sx = r0x + (r1x - r0x) * t, sy = r0y + (r1y - r0y) * t;
    l[0] = p0x; l[1] = p0y; l[2] = q0x; l[3] = q0y; l[4] = r0x; l[5] = r0y; l[6] = sx; l[7] = sy;
    r[0] = sx; r[1] = sy; r[2] = r1x; r[3] = r1y; r[4] = q2x; r[5] = q2y; r[6] = p3x; r[7] = p3y;
  }

  private emitRange(s0: number, s1: number, rStart: number, rEnd: number, out: LottiePathBuf): void {
    if (rEnd - rStart <= 1e-5) return;
    let acc = 0.0, open = false, lastSub = -1;
    for (let i = s0; i < s1; i++) {
      const o = i * 9;
      const len = this.segs[o + 8];
      const ss = acc, se = acc + len;
      acc = se;
      if (len <= 1e-6 || se <= rStart || ss >= rEnd) {
        if (ss >= rEnd) break;
        open = false;
        continue;
      }
      const t0 = lottieClamp((rStart - ss) / len, 0.0, 1.0);
      const t1 = lottieClamp((rEnd - ss) / len, 0.0, 1.0);
      LottieTrimScratch.splitCubic(
        this.segs[o], this.segs[o + 1], this.segs[o + 2], this.segs[o + 3],
        this.segs[o + 4], this.segs[o + 5], this.segs[o + 6], this.segs[o + 7],
        t0, this.tmpL, this.tmpR,
      );
      const lt1 = Math.abs(1.0 - t0) > 1e-6 ? lottieClamp((t1 - t0) / (1.0 - t0), 0.0, 1.0) : 1.0;
      LottieTrimScratch.splitCubic(
        this.tmpR[0], this.tmpR[1], this.tmpR[2], this.tmpR[3],
        this.tmpR[4], this.tmpR[5], this.tmpR[6], this.tmpR[7],
        lt1, this.tmpM, this.tmpD,
      );
      if (!open || lastSub !== this.segSub[i]) {
        out.moveTo(this.tmpM[0], this.tmpM[1]);
        open = true;
        lastSub = this.segSub[i];
      }
      out.cubicTo(
        this.tmpM[2], this.tmpM[3], this.tmpM[4], this.tmpM[5], this.tmpM[6], this.tmpM[7],
      );
    }
  }

  apply(
    input: LottiePathBuf, inStart: number, inEnd: number,
    startPct: number, endPct: number, offsetDeg: number,
    individual: boolean, out: LottiePathBuf,
  ): void {
    out.clear();
    const sRaw = lottieClamp(startPct, 0.0, 100.0) * 0.01;
    const eRaw = lottieClamp(endPct, 0.0, 100.0) * 0.01;
    const lo = Math.min(sRaw, eRaw), hi = Math.max(sRaw, eRaw);
    if (hi - lo <= 1e-5) return;
    if (hi - lo >= 1.0 - 1e-5) { out.appendSlice(input, inStart, inEnd); return; }

    const off = lottiePosMod(offsetDeg / 360.0, 1.0);
    const a = lottiePosMod(lo + off, 1.0);
    const b = lottiePosMod(hi + off, 1.0);
    this.segCount = 0; this.subCount = 0;
    let cx = 0.0, cy = 0.0, sx = 0.0, sy = 0.0, curSubLen = 0.0;
    let hasPen = false, curSubIdx = 0, curSubStart = 0;

    for (let i = inStart; i < inEnd; i++) {
      const k = input.kinds[i], o = i * 6;
      if (k === LOTTIE_CMD_MOVE) {
        if (this.segCount > curSubStart) {
          this.pushSub(curSubStart, this.segCount, curSubLen);
          curSubStart = this.segCount; curSubLen = 0.0; curSubIdx++;
        }
        cx = sx = input.coords[o]; cy = sy = input.coords[o + 1]; hasPen = true;
      } else if (k === LOTTIE_CMD_LINE) {
        const nx = input.coords[o], ny = input.coords[o + 1];
        if (!hasPen) { cx = sx = nx; cy = sy = ny; hasPen = true; continue; }
        const dx = nx - cx, dy = ny - cy, len = Math.hypot(dx, dy);
        if (len > 1e-6) {
          this.pushSeg(
            cx, cy, cx + dx / 3.0, cy + dy / 3.0,
            cx + dx * (2.0 / 3.0), cy + dy * (2.0 / 3.0), nx, ny, len, curSubIdx,
          );
          curSubLen += len;
        }
        cx = nx; cy = ny;
      } else if (k === LOTTIE_CMD_CUBIC) {
        const x1 = input.coords[o], y1 = input.coords[o + 1];
        const x2 = input.coords[o + 2], y2 = input.coords[o + 3];
        const x3 = input.coords[o + 4], y3 = input.coords[o + 5];
        if (!hasPen) { cx = sx = x3; cy = sy = y3; hasPen = true; continue; }
        const len = LottieTrimScratch.cubicLen(cx, cy, x1, y1, x2, y2, x3, y3);
        if (len > 1e-6) {
          this.pushSeg(cx, cy, x1, y1, x2, y2, x3, y3, len, curSubIdx);
          curSubLen += len;
        }
        cx = x3; cy = y3;
      } else if (k === LOTTIE_CMD_CLOSE) {
        if (hasPen) {
          const dx = sx - cx, dy = sy - cy, len = Math.hypot(dx, dy);
          if (len > 1e-6) {
            this.pushSeg(
              cx, cy, cx + dx / 3.0, cy + dy / 3.0,
              cx + dx * (2.0 / 3.0), cy + dy * (2.0 / 3.0), sx, sy, len, curSubIdx,
            );
            curSubLen += len;
          }
          cx = sx; cy = sy;
        }
        if (this.segCount > curSubStart) {
          this.pushSub(curSubStart, this.segCount, curSubLen);
          curSubStart = this.segCount; curSubLen = 0.0; curSubIdx++;
        }
        hasPen = false;
      }
    }
    if (this.segCount > curSubStart) this.pushSub(curSubStart, this.segCount, curSubLen);
    if (this.segCount === 0) return;

    if (!individual) {
      for (let i = 0; i < this.subCount; i++) {
        const tl = this.subLen[i];
        if (tl <= 1e-6) continue;
        if (a < b) {
          this.emitRange(this.subStart[i], this.subEnd[i], a * tl, b * tl, out);
        } else {
          this.emitRange(this.subStart[i], this.subEnd[i], a * tl, tl, out);
          this.emitRange(this.subStart[i], this.subEnd[i], 0.0, b * tl, out);
        }
      }
    } else {
      let tl = 0.0;
      for (let i = 0; i < this.subCount; i++) tl += this.subLen[i];
      if (tl <= 1e-6) return;
      if (a < b) {
        this.emitRange(0, this.segCount, a * tl, b * tl, out);
      } else {
        this.emitRange(0, this.segCount, a * tl, tl, out);
        this.emitRange(0, this.segCount, 0.0, b * tl, out);
      }
    }
  }
}
