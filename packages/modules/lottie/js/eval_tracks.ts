import { NvLottieFormatPolicy } from '../web/ts/nv_lottie_format_policy.generated.ts';
import { LottiePathBuf, lottieClamp, lottieSolveEasing } from './geometry.ts';
import {
  LOTTIE_KEY_COLOR_PRIMARY_HI,
  LOTTIE_KEY_COLOR_PRIMARY_LO,
  LottieHeader,
  LottieSlotOverridesView,
  bitsToF32,
  type LottieColorRgba,
} from './header.ts';

/**
 * Reusable zero-alloc track, slot, gradient, dash, and morphing-path evaluation scratch state.
 */
export class LottieTrackCtx {
  readonly out: Float32Array = new Float32Array(4);
  readonly tmpGradPts: Float32Array = new Float32Array(6);

  gradStopCount = 0;
  gradStopOffset: Float32Array = new Float32Array(64);
  gradStopArgb: Uint32Array = new Uint32Array(64);
  stopStart = 0;
  stopEnd = 0;

  dashFloatCount = 0;
  dashFloats: Float32Array = new Float32Array(32);
  dashStart = 0;
  dashEnd = 0;
  dashOffset = 0.0;

  private slots: LottieSlotOverridesView | null = null;
  private hasPrimary = false;
  private primaryR = 0.0;
  private primaryG = 0.0;
  private primaryB = 0.0;
  private primaryA = 1.0;
  private readonly tmpSlot: Float32Array = new Float32Array(4);
  private readonly tmpV0: Float32Array = new Float32Array(6);
  private readonly tmpV1: Float32Array = new Float32Array(6);
  private readonly tmpVf: Float32Array = new Float32Array(6);

  beginFrame(slots: LottieSlotOverridesView | null, primaryColor: LottieColorRgba | null): void {
    this.gradStopCount = 0;
    this.dashFloatCount = 0;
    this.slots = slots;
    if (primaryColor !== null) {
      this.hasPrimary = true;
      this.primaryR = primaryColor.r / 255.0;
      this.primaryG = primaryColor.g / 255.0;
      this.primaryB = primaryColor.b / 255.0;
      this.primaryA = primaryColor.a / 255.0;
    } else {
      this.hasPrimary = false;
    }
  }

  endFrame(): void {
    this.slots = null;
  }

  private pushGradStop(
    offset: number, r: number, g: number, b: number, a: number, opMul: number,
  ): void {
    if (this.gradStopCount >= this.gradStopOffset.length) {
      const cap = this.gradStopOffset.length * 2;
      const no = new Float32Array(cap);
      no.set(this.gradStopOffset.subarray(0, this.gradStopCount));
      const nc = new Uint32Array(cap);
      nc.set(this.gradStopArgb.subarray(0, this.gradStopCount));
      this.gradStopOffset = no;
      this.gradStopArgb = nc;
    }
    const i = this.gradStopCount++;
    this.gradStopOffset[i] = lottieClamp(offset, 0.0, 1.0);
    const cr = Math.round(lottieClamp(r, 0.0, 1.0) * 255.0);
    const cg = Math.round(lottieClamp(g, 0.0, 1.0) * 255.0);
    const cb = Math.round(lottieClamp(b, 0.0, 1.0) * 255.0);
    const ca = lottieClamp(Math.round(lottieClamp(a, 0.0, 1.0) * opMul * 255.0), 0, 255);
    this.gradStopArgb[i] = ((ca << 24) | (cr << 16) | (cg << 8) | cb) >>> 0;
  }

  private pushDashFloat(v: number): void {
    if (this.dashFloatCount >= this.dashFloats.length) {
      const next = new Float32Array(this.dashFloats.length * 2);
      next.set(this.dashFloats.subarray(0, this.dashFloatCount));
      this.dashFloats = next;
    }
    this.dashFloats[this.dashFloatCount++] = v;
  }

  private evalRawTrack(w: Uint32Array, h: LottieHeader, tid: number, frame: number): boolean {
    const tb = h.offTracks + tid * NvLottieFormatPolicy.lottieTrackWords;
    const dims = Math.min(w[tb], 4), first = w[tb + 1], kfc = w[tb + 2];
    if (kfc === 0) {
      for (let i = 0; i < dims; i++) this.out[i] = bitsToF32(w[h.offFloats + first + i]);
      return dims >= 4;
    }
    const kfWords = NvLottieFormatPolicy.lottieKeyframeWords;
    const fkb = h.offKeyframes + first * kfWords;
    if (frame <= bitsToF32(w[fkb]) || kfc === 1) {
      const vo = w[fkb + 1];
      for (let i = 0; i < dims; i++) this.out[i] = bitsToF32(w[h.offFloats + vo + i]);
      return dims >= 4;
    }
    const lkb = h.offKeyframes + (first + kfc - 1) * kfWords;
    if (frame >= bitsToF32(w[lkb])) {
      const vo = w[lkb + 1];
      for (let i = 0; i < dims; i++) this.out[i] = bitsToF32(w[h.offFloats + vo + i]);
      return dims >= 4;
    }
    let lo = 0, hi = kfc - 1;
    while (lo + 1 < hi) {
      const mid = (lo + hi) >>> 1;
      if (bitsToF32(w[h.offKeyframes + (first + mid) * kfWords]) <= frame) lo = mid; else hi = mid;
    }
    const k0 = h.offKeyframes + (first + lo) * kfWords;
    const k1 = h.offKeyframes + (first + lo + 1) * kfWords;
    const ta = bitsToF32(w[k0]), tbT = bitsToF32(w[k1]);
    const vo0 = w[k0 + 1], vo1 = w[k1 + 1];
    if ((w[k0 + 6] & 1) !== 0 || Math.abs(tbT - ta) <= 1e-6) {
      for (let i = 0; i < dims; i++) this.out[i] = bitsToF32(w[h.offFloats + vo0 + i]);
      return dims >= 4;
    }
    const u = lottieClamp((frame - ta) / (tbT - ta), 0.0, 1.0);
    const e = lottieSolveEasing(
      u, bitsToF32(w[k0 + 2]), bitsToF32(w[k0 + 3]), bitsToF32(w[k0 + 4]), bitsToF32(w[k0 + 5]),
    );
    for (let i = 0; i < dims; i++) {
      const a = bitsToF32(w[h.offFloats + vo0 + i]);
      const b = bitsToF32(w[h.offFloats + vo1 + i]);
      this.out[i] = a + (b - a) * e;
    }
    return dims >= 4;
  }

  evalTrack(
    w: Uint32Array, h: LottieHeader, tid: number, frame: number,
    d0: number, d1: number, d2: number, d3 = 0.0,
  ): boolean {
    this.out[0] = d0; this.out[1] = d1; this.out[2] = d2; this.out[3] = d3;
    const none = NvLottieFormatPolicy.lottieNoneIndex;
    if (tid === none || tid < 0 || tid >= h.trackCount) return false;
    const tb = h.offTracks + tid * NvLottieFormatPolicy.lottieTrackWords;
    const slotIdx = w[tb + 3];
    if (slotIdx !== none && slotIdx < h.slotCount) {
      const sb = h.offSlots + slotIdx * NvLottieFormatPolicy.lottieSlotWords;
      const keyLo = w[sb] >>> 0;
      const keyHi = w[sb + 1] >>> 0;
      const slotKind = w[sb + 2] >>> 0;
      if (this.slots !== null) {
        const ovKind = this.slots.lookupInto(keyLo, keyHi, this.tmpSlot);
        if (ovKind >= 0) {
          const ovIsAlpha =
            ovKind === NvLottieFormatPolicy.lottieSlotColor ||
            ovKind === NvLottieFormatPolicy.lottieSlotVec4;
          const slotIsAlpha =
            slotKind === NvLottieFormatPolicy.lottieSlotColor ||
            slotKind === NvLottieFormatPolicy.lottieSlotVec4;
          if (ovKind === slotKind || (ovIsAlpha && slotIsAlpha)) {
            this.out[0] = this.tmpSlot[0];
            this.out[1] = this.tmpSlot[1];
            this.out[2] = this.tmpSlot[2];
            this.out[3] = this.tmpSlot[3];
            return ovIsAlpha;
          }
        }
      }
      if (
        this.hasPrimary &&
        slotKind === NvLottieFormatPolicy.lottieSlotColor &&
        keyLo === LOTTIE_KEY_COLOR_PRIMARY_LO &&
        keyHi === LOTTIE_KEY_COLOR_PRIMARY_HI
      ) {
        this.out[0] = this.primaryR;
        this.out[1] = this.primaryG;
        this.out[2] = this.primaryB;
        this.out[3] = this.primaryA;
        return true;
      }
      const defTid = w[sb + 3];
      if (defTid !== none && defTid < h.trackCount && defTid !== tid) {
        return this.evalRawTrack(w, h, defTid, frame);
      }
    }
    return this.evalRawTrack(w, h, tid, frame);
  }

  eval1d(w: Uint32Array, h: LottieHeader, tid: number, frame: number, def: number): number {
    this.evalTrack(w, h, tid, frame, def, 0.0, 0.0);
    return this.out[0];
  }

  evalGradientGeometry(
    w: Uint32Array, h: LottieHeader, kind: number,
    startTid: number, endTid: number, hlLenTid: number, hlAngTid: number,
    frame: number, xf: Float32Array, xfOff: number,
  ): void {
    this.evalTrack(w, h, startTid, frame, 0.0, 0.0, 0.0);
    const sx = this.out[0], sy = this.out[1];
    this.evalTrack(w, h, endTid, frame, 100.0, 0.0, 0.0);
    const ex = this.out[0], ey = this.out[1];
    let fx = sx, fy = sy;
    if (
      kind === NvLottieFormatPolicy.lottieGradientRadial &&
      hlLenTid !== NvLottieFormatPolicy.lottieNoneIndex
    ) {
      const dx = ex - sx, dy = ey - sy;
      const radius = Math.hypot(dx, dy);
      const hlPct = lottieClamp(this.eval1d(w, h, hlLenTid, frame, 0.0), -99.0, 99.0) * 0.01;
      if (radius > 1e-5 && Math.abs(hlPct) > 1e-5) {
        const haRad = this.eval1d(w, h, hlAngTid, frame, 0.0) * (Math.PI / 180.0);
        const ang = Math.atan2(dy, dx) + haRad;
        fx = sx + Math.cos(ang) * radius * hlPct;
        fy = sy + Math.sin(ang) * radius * hlPct;
      }
    }
    const m0 = xf[xfOff], m1 = xf[xfOff + 1], m2 = xf[xfOff + 2];
    const m3 = xf[xfOff + 3], m4 = xf[xfOff + 4], m5 = xf[xfOff + 5];
    const tsx = m0 * sx + m2 * sy + m4;
    const tsy = m1 * sx + m3 * sy + m5;
    const tex = m0 * ex + m2 * ey + m4;
    const tey = m1 * ex + m3 * ey + m5;
    let tfx = m0 * fx + m2 * fy + m4;
    let tfy = m1 * fx + m3 * fy + m5;
    if (kind === NvLottieFormatPolicy.lottieGradientRadial) {
      const rad = Math.hypot(tex - tsx, tey - tsy);
      const fdx = tfx - tsx;
      const fdy = tfy - tsy;
      const fDist = Math.hypot(fdx, fdy);
      const maxF = rad * 0.99;
      if (fDist > maxF) {
        if (fDist > 1e-6 && maxF > 0.0) {
          const s = maxF / fDist;
          tfx = tsx + fdx * s;
          tfy = tsy + fdy * s;
        } else {
          tfx = tsx;
          tfy = tsy;
        }
      }
    }
    this.tmpGradPts[0] = tsx;
    this.tmpGradPts[1] = tsy;
    this.tmpGradPts[2] = tex;
    this.tmpGradPts[3] = tey;
    this.tmpGradPts[4] = tfx;
    this.tmpGradPts[5] = tfy;
  }

  private emitGradStopsAt(
    w: Uint32Array, h: LottieHeader, foff: number, stopCount: number, opMul: number,
  ): void {
    for (let i = 0; i < stopCount; i++) {
      const b = h.offFloats + foff + i * 5;
      this.pushGradStop(
        bitsToF32(w[b]), bitsToF32(w[b + 1]), bitsToF32(w[b + 2]),
        bitsToF32(w[b + 3]), bitsToF32(w[b + 4]), opMul,
      );
    }
  }

  evalGradientStops(
    w: Uint32Array, h: LottieHeader, gradIdx: number, frame: number, opMul: number,
  ): void {
    const start = this.gradStopCount;
    this.stopStart = start;
    this.stopEnd = start;
    if (gradIdx < 0 || gradIdx >= h.gradientCount) return;
    const gb = h.offGradients + gradIdx * NvLottieFormatPolicy.lottieGradientWords;
    const stopCount = Math.min(w[gb], NvLottieFormatPolicy.lottieMaxGradientStops);
    const first = w[gb + 1], kfc = w[gb + 2];
    if (kfc === 0) {
      this.emitGradStopsAt(w, h, first, stopCount, opMul);
      this.stopEnd = this.gradStopCount;
      return;
    }
    const kfWords = NvLottieFormatPolicy.lottieKeyframeWords;
    const fkb = h.offKeyframes + first * kfWords;
    if (frame <= bitsToF32(w[fkb]) || kfc === 1) {
      this.emitGradStopsAt(w, h, w[fkb + 1], stopCount, opMul);
      this.stopEnd = this.gradStopCount;
      return;
    }
    const lkb = h.offKeyframes + (first + kfc - 1) * kfWords;
    if (frame >= bitsToF32(w[lkb])) {
      this.emitGradStopsAt(w, h, w[lkb + 1], stopCount, opMul);
      this.stopEnd = this.gradStopCount;
      return;
    }
    let lo = 0, hi = kfc - 1;
    while (lo + 1 < hi) {
      const mid = (lo + hi) >>> 1;
      if (bitsToF32(w[h.offKeyframes + (first + mid) * kfWords]) <= frame) lo = mid; else hi = mid;
    }
    const k0 = h.offKeyframes + (first + lo) * kfWords;
    const k1 = h.offKeyframes + (first + lo + 1) * kfWords;
    const ta = bitsToF32(w[k0]), tbT = bitsToF32(w[k1]);
    const vo0 = w[k0 + 1], vo1 = w[k1 + 1];
    if ((w[k0 + 6] & 1) !== 0 || Math.abs(tbT - ta) <= 1e-6) {
      this.emitGradStopsAt(w, h, vo0, stopCount, opMul);
      this.stopEnd = this.gradStopCount;
      return;
    }
    const u = lottieClamp((frame - ta) / (tbT - ta), 0.0, 1.0);
    const e = lottieSolveEasing(
      u, bitsToF32(w[k0 + 2]), bitsToF32(w[k0 + 3]), bitsToF32(w[k0 + 4]), bitsToF32(w[k0 + 5]),
    );
    for (let i = 0; i < stopCount; i++) {
      const b0 = h.offFloats + vo0 + i * 5;
      const b1 = h.offFloats + vo1 + i * 5;
      const a0 = bitsToF32(w[b0]), a1 = bitsToF32(w[b0 + 1]), a2 = bitsToF32(w[b0 + 2]);
      const a3 = bitsToF32(w[b0 + 3]), a4 = bitsToF32(w[b0 + 4]);
      this.pushGradStop(
        a0 + (bitsToF32(w[b1]) - a0) * e,
        a1 + (bitsToF32(w[b1 + 1]) - a1) * e,
        a2 + (bitsToF32(w[b1 + 2]) - a2) * e,
        a3 + (bitsToF32(w[b1 + 3]) - a3) * e,
        a4 + (bitsToF32(w[b1 + 4]) - a4) * e,
        opMul,
      );
    }
    this.stopEnd = this.gradStopCount;
  }

  evalDashes(
    w: Uint32Array, h: LottieHeader, firstDash: number, dashCount: number,
    dashOffTid: number, frame: number, scale: number,
  ): void {
    const clampedCount = Math.min(dashCount, NvLottieFormatPolicy.lottieMaxDashItems);
    if (clampedCount <= 0 || firstDash + clampedCount > h.dashCount) {
      this.dashStart = 0; this.dashEnd = 0; this.dashOffset = 0.0;
      return;
    }
    const start = this.dashFloatCount;
    let sum = 0.0;
    const dw = NvLottieFormatPolicy.lottieDashWords;
    for (let i = 0; i < clampedCount; i++) {
      const db = h.offDashes + (firstDash + i) * dw;
      const dKind = w[db];
      if (
        dKind !== NvLottieFormatPolicy.lottieDashLength &&
        dKind !== NvLottieFormatPolicy.lottieDashGap
      ) {
        continue;
      }
      const tid = w[db + 1];
      const val = Math.max(this.eval1d(w, h, tid, frame, 0.0) * scale, 0.0);
      sum += val;
      this.pushDashFloat(val);
    }
    if (sum <= 1e-4) {
      this.dashFloatCount = start;
      this.dashStart = 0; this.dashEnd = 0; this.dashOffset = 0.0;
      return;
    }
    const rawLen = this.dashFloatCount - start;
    if ((rawLen & 1) !== 0) {
      for (let i = 0; i < rawLen; i++) this.pushDashFloat(this.dashFloats[start + i]);
    }
    this.dashStart = start;
    this.dashEnd = this.dashFloatCount;
    this.dashOffset = this.eval1d(w, h, dashOffTid, frame, 0.0) * scale;
  }

  private readV(w: Uint32Array, h: LottieHeader, fo: number, i: number, out6: Float32Array): void {
    const b = h.offFloats + fo + i * 6;
    for (let c = 0; c < 6; c++) out6[c] = bitsToF32(w[b + c]);
  }

  private emitBezierSeg(
    a: Float32Array, b: Float32Array, xf: Float32Array, xfOff: number, outBuf: LottiePathBuf,
  ): void {
    const straight =
      Math.abs(a[4]) < 1e-5 && Math.abs(a[5]) < 1e-5 &&
      Math.abs(b[2]) < 1e-5 && Math.abs(b[3]) < 1e-5;
    if (straight) {
      outBuf.lineTo(
        xf[xfOff] * b[0] + xf[xfOff + 2] * b[1] + xf[xfOff + 4],
        xf[xfOff + 1] * b[0] + xf[xfOff + 3] * b[1] + xf[xfOff + 5],
      );
    } else {
      const x1 = a[0] + a[4], y1 = a[1] + a[5], x2 = b[0] + b[2], y2 = b[1] + b[3];
      outBuf.cubicTo(
        xf[xfOff] * x1 + xf[xfOff + 2] * y1 + xf[xfOff + 4],
        xf[xfOff + 1] * x1 + xf[xfOff + 3] * y1 + xf[xfOff + 5],
        xf[xfOff] * x2 + xf[xfOff + 2] * y2 + xf[xfOff + 4],
        xf[xfOff + 1] * x2 + xf[xfOff + 3] * y2 + xf[xfOff + 5],
        xf[xfOff] * b[0] + xf[xfOff + 2] * b[1] + xf[xfOff + 4],
        xf[xfOff + 1] * b[0] + xf[xfOff + 3] * b[1] + xf[xfOff + 5],
      );
    }
  }

  private emitSinglePk(
    w: Uint32Array, h: LottieHeader, pkIdx: number,
    xf: Float32Array, xfOff: number, outBuf: LottiePathBuf,
  ): void {
    const pb = h.offPathKfs + pkIdx * NvLottieFormatPolicy.lottiePathKfWords;
    const n = w[pb + 1];
    if (n <= 0) return;
    const fo = w[pb + 2], closed = (w[pb + 7] & 2) !== 0;
    this.readV(w, h, fo, 0, this.tmpVf);
    outBuf.moveTo(
      xf[xfOff] * this.tmpVf[0] + xf[xfOff + 2] * this.tmpVf[1] + xf[xfOff + 4],
      xf[xfOff + 1] * this.tmpVf[0] + xf[xfOff + 3] * this.tmpVf[1] + xf[xfOff + 5],
    );
    const segs = closed ? n : n - 1;
    for (let i = 0; i < segs; i++) {
      this.readV(w, h, fo, i, this.tmpV0);
      this.readV(w, h, fo, (i + 1) % n, this.tmpV1);
      this.emitBezierSeg(this.tmpV0, this.tmpV1, xf, xfOff, outBuf);
    }
    if (closed) outBuf.close();
  }

  private lerpV(
    w: Uint32Array, h: LottieHeader, fo0: number, fo1: number, i: number, e: number, out6: Float32Array,
  ): void {
    const b0 = h.offFloats + fo0 + i * 6, b1 = h.offFloats + fo1 + i * 6;
    for (let c = 0; c < 6; c++) {
      const a = bitsToF32(w[b0 + c]);
      out6[c] = a + (bitsToF32(w[b1 + c]) - a) * e;
    }
  }

  emitPathKfs(
    w: Uint32Array, h: LottieHeader, firstPk: number, cntPk: number,
    frame: number, xf: Float32Array, xfOff: number, outBuf: LottiePathBuf,
  ): void {
    if (cntPk <= 0 || firstPk + cntPk > h.pathKfCount) return;
    const pkWords = NvLottieFormatPolicy.lottiePathKfWords;
    if (cntPk === 1 || frame <= bitsToF32(w[h.offPathKfs + firstPk * pkWords])) {
      this.emitSinglePk(w, h, firstPk, xf, xfOff, outBuf);
      return;
    }
    const lastIdx = firstPk + cntPk - 1;
    if (frame >= bitsToF32(w[h.offPathKfs + lastIdx * pkWords])) {
      this.emitSinglePk(w, h, lastIdx, xf, xfOff, outBuf);
      return;
    }
    let lo = 0, hi = cntPk - 1;
    while (lo + 1 < hi) {
      const mid = (lo + hi) >>> 1;
      if (bitsToF32(w[h.offPathKfs + (firstPk + mid) * pkWords]) <= frame) lo = mid; else hi = mid;
    }
    const idx0 = firstPk + lo, idx1 = idx0 + 1;
    const p0b = h.offPathKfs + idx0 * pkWords, p1b = h.offPathKfs + idx1 * pkWords;
    const n0 = w[p0b + 1], n1 = w[p1b + 1], ta = bitsToF32(w[p0b]), tb = bitsToF32(w[p1b]);
    if ((w[p0b + 7] & 1) !== 0 || n0 <= 0 || n0 !== n1 || Math.abs(tb - ta) <= 1e-6) {
      this.emitSinglePk(w, h, idx0, xf, xfOff, outBuf);
      return;
    }
    const u = lottieClamp((frame - ta) / (tb - ta), 0.0, 1.0);
    const e = lottieSolveEasing(
      u, bitsToF32(w[p0b + 3]), bitsToF32(w[p0b + 4]), bitsToF32(w[p0b + 5]), bitsToF32(w[p0b + 6]),
    );
    const fo0 = w[p0b + 2], fo1 = w[p1b + 2], closed = (w[p0b + 7] & 2) !== 0;
    this.lerpV(w, h, fo0, fo1, 0, e, this.tmpVf);
    outBuf.moveTo(
      xf[xfOff] * this.tmpVf[0] + xf[xfOff + 2] * this.tmpVf[1] + xf[xfOff + 4],
      xf[xfOff + 1] * this.tmpVf[0] + xf[xfOff + 3] * this.tmpVf[1] + xf[xfOff + 5],
    );
    const segs = closed ? n0 : n0 - 1;
    for (let i = 0; i < segs; i++) {
      this.lerpV(w, h, fo0, fo1, i, e, this.tmpV0);
      this.lerpV(w, h, fo0, fo1, (i + 1) % n0, e, this.tmpV1);
      this.emitBezierSeg(this.tmpV0, this.tmpV1, xf, xfOff, outBuf);
    }
    if (closed) outBuf.close();
  }
}
