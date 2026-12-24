import { NvLottieFormatPolicy } from '../web/ts/nv_lottie_format_policy.generated.ts';
import {
  LottiePathBuf,
  lottieApproxScale,
  lottieBuildMatrix,
  lottieClamp,
  lottieEmitEllipse,
  lottieEmitPolystar,
  lottieEmitRect,
  lottieMulMatrix,
  lottieSolveEasing,
} from './geometry.ts';
import { LottieHeader, bitsToF32 } from './header.ts';
import { LottieTrimScratch } from './trim.ts';

/**
 * Zero-alloc per-frame evaluator over validated flat `nv.res.lottie` `Uint32Array` words.
 */
export class LottieEvaluator {
  cmdCount = 0;
  cmdStart: Int32Array = new Int32Array(64);
  cmdEnd: Int32Array = new Int32Array(64);
  cmdIsStroke: Uint8Array = new Uint8Array(64);
  cmdArgb: Uint32Array = new Uint32Array(64);
  cmdEvenOdd: Uint8Array = new Uint8Array(64);
  cmdStrokeWidth: Float32Array = new Float32Array(64);
  cmdCap: Uint8Array = new Uint8Array(64);
  cmdJoin: Uint8Array = new Uint8Array(64);
  cmdMiter: Float32Array = new Float32Array(64);

  readonly pathCmds: LottiePathBuf = new LottiePathBuf();
  private readonly geoCmds: LottiePathBuf = new LottiePathBuf();
  private readonly trimmedCmds: LottiePathBuf = new LottiePathBuf();
  private readonly trimScratch: LottieTrimScratch = new LottieTrimScratch();
  private childIndices: Int32Array = new Int32Array(64);
  private childLen = 0;
  private readonly parentChain: Int32Array = new Int32Array(
    NvLottieFormatPolicy.lottieMaxParentDepth + 1,
  );
  private readonly compXfStack: Float32Array = new Float32Array(
    (NvLottieFormatPolicy.lottieMaxPrecompDepth + 3) * 6,
  );
  private readonly groupXfStack: Float32Array = new Float32Array(
    (NvLottieFormatPolicy.lottieMaxGroupDepth + 3) * 6,
  );
  private readonly tmpTrack: Float32Array = new Float32Array(4);
  private readonly tmpMat: Float32Array = new Float32Array(6);
  private readonly tmpV0: Float32Array = new Float32Array(6);
  private readonly tmpV1: Float32Array = new Float32Array(6);
  private readonly tmpVf: Float32Array = new Float32Array(6);

  private pushCmd(
    cs: number, ce: number, isStroke: boolean, argb: number,
    eo: boolean, sw: number, cap: number, join: number, ml: number,
  ): void {
    if (this.cmdCount >= this.cmdStart.length) {
      const capN = this.cmdStart.length * 2;
      const nStart = new Int32Array(capN); nStart.set(this.cmdStart.subarray(0, this.cmdCount));
      const nEnd = new Int32Array(capN); nEnd.set(this.cmdEnd.subarray(0, this.cmdCount));
      const nStroke = new Uint8Array(capN); nStroke.set(this.cmdIsStroke.subarray(0, this.cmdCount));
      const nArgb = new Uint32Array(capN); nArgb.set(this.cmdArgb.subarray(0, this.cmdCount));
      const nEo = new Uint8Array(capN); nEo.set(this.cmdEvenOdd.subarray(0, this.cmdCount));
      const nSw = new Float32Array(capN); nSw.set(this.cmdStrokeWidth.subarray(0, this.cmdCount));
      const nCap = new Uint8Array(capN); nCap.set(this.cmdCap.subarray(0, this.cmdCount));
      const nJoin = new Uint8Array(capN); nJoin.set(this.cmdJoin.subarray(0, this.cmdCount));
      const nMiter = new Float32Array(capN); nMiter.set(this.cmdMiter.subarray(0, this.cmdCount));
      this.cmdStart = nStart; this.cmdEnd = nEnd; this.cmdIsStroke = nStroke;
      this.cmdArgb = nArgb; this.cmdEvenOdd = nEo; this.cmdStrokeWidth = nSw;
      this.cmdCap = nCap; this.cmdJoin = nJoin; this.cmdMiter = nMiter;
    }
    const i = this.cmdCount++;
    this.cmdStart[i] = cs; this.cmdEnd[i] = ce;
    this.cmdIsStroke[i] = isStroke ? 1 : 0; this.cmdArgb[i] = argb >>> 0;
    this.cmdEvenOdd[i] = eo ? 1 : 0; this.cmdStrokeWidth[i] = sw;
    this.cmdCap[i] = cap; this.cmdJoin[i] = join; this.cmdMiter[i] = ml;
  }

  private pushChild(idx: number): void {
    if (this.childLen >= this.childIndices.length) {
      const next = new Int32Array(this.childIndices.length * 2);
      next.set(this.childIndices.subarray(0, this.childLen));
      this.childIndices = next;
    }
    this.childIndices[this.childLen++] = idx;
  }

  evaluateFrame(words: Uint32Array, h: LottieHeader, frame: number): void {
    this.cmdCount = 0;
    this.pathCmds.clear();
    this.geoCmds.clear();
    this.childLen = 0;
    const safeF = Number.isFinite(frame) ? frame : 0.0;
    this.compXfStack[0] = 1.0; this.compXfStack[1] = 0.0;
    this.compXfStack[2] = 0.0; this.compXfStack[3] = 1.0;
    this.compXfStack[4] = 0.0; this.compXfStack[5] = 0.0;
    this.evalComp(words, h, 0, safeF, 0, 1.0, 0);
  }

  private evalTrack(
    w: Uint32Array, h: LottieHeader, tid: number, frame: number,
    d0: number, d1: number, d2: number,
  ): void {
    this.tmpTrack[0] = d0; this.tmpTrack[1] = d1; this.tmpTrack[2] = d2; this.tmpTrack[3] = 0.0;
    if (tid === NvLottieFormatPolicy.lottieNoneIndex || tid < 0 || tid >= h.trackCount) return;
    const tb = h.offTracks + tid * NvLottieFormatPolicy.lottieTrackWords;
    const dims = Math.min(w[tb], 4), first = w[tb + 1], kfc = w[tb + 2];
    if (kfc === 0) {
      for (let i = 0; i < dims; i++) this.tmpTrack[i] = bitsToF32(w[h.offFloats + first + i]);
      return;
    }
    const fkb = h.offKeyframes + first * NvLottieFormatPolicy.lottieKeyframeWords;
    if (frame <= bitsToF32(w[fkb]) || kfc === 1) {
      const vo = w[fkb + 1];
      for (let i = 0; i < dims; i++) this.tmpTrack[i] = bitsToF32(w[h.offFloats + vo + i]);
      return;
    }
    const lkb = h.offKeyframes + (first + kfc - 1) * NvLottieFormatPolicy.lottieKeyframeWords;
    if (frame >= bitsToF32(w[lkb])) {
      const vo = w[lkb + 1];
      for (let i = 0; i < dims; i++) this.tmpTrack[i] = bitsToF32(w[h.offFloats + vo + i]);
      return;
    }
    let lo = 0, hi = kfc - 1;
    while (lo + 1 < hi) {
      const mid = (lo + hi) >>> 1;
      const tMid = bitsToF32(w[h.offKeyframes + (first + mid) * NvLottieFormatPolicy.lottieKeyframeWords]);
      if (tMid <= frame) lo = mid; else hi = mid;
    }
    const k0 = h.offKeyframes + (first + lo) * NvLottieFormatPolicy.lottieKeyframeWords;
    const k1 = h.offKeyframes + (first + lo + 1) * NvLottieFormatPolicy.lottieKeyframeWords;
    const ta = bitsToF32(w[k0]), tbT = bitsToF32(w[k1]);
    const vo0 = w[k0 + 1], vo1 = w[k1 + 1];
    if ((w[k0 + 6] & 1) !== 0 || Math.abs(tbT - ta) <= 1e-6) {
      for (let i = 0; i < dims; i++) this.tmpTrack[i] = bitsToF32(w[h.offFloats + vo0 + i]);
      return;
    }
    const u = lottieClamp((frame - ta) / (tbT - ta), 0.0, 1.0);
    const e = lottieSolveEasing(
      u, bitsToF32(w[k0 + 2]), bitsToF32(w[k0 + 3]), bitsToF32(w[k0 + 4]), bitsToF32(w[k0 + 5]),
    );
    for (let i = 0; i < dims; i++) {
      const a = bitsToF32(w[h.offFloats + vo0 + i]);
      const b = bitsToF32(w[h.offFloats + vo1 + i]);
      this.tmpTrack[i] = a + (b - a) * e;
    }
  }

  private eval1d(w: Uint32Array, h: LottieHeader, tid: number, frame: number, def: number): number {
    this.evalTrack(w, h, tid, frame, def, 0.0, 0.0);
    return this.tmpTrack[0];
  }

  private resolveLayerXf(
    w: Uint32Array, h: LottieHeader, li: number, frame: number,
    parentXfOff: number, parentOp: number, outXfOff: number,
  ): number {
    let len = 0, cur = li;
    while (cur >= 0 && cur < h.layerCount && len <= NvLottieFormatPolicy.lottieMaxParentDepth) {
      this.parentChain[len++] = cur;
      const p = w[h.offLayers + cur * NvLottieFormatPolicy.lottieLayerWords + 1];
      if (p === NvLottieFormatPolicy.lottieNoneIndex) break;
      cur = p;
    }
    for (let c = 0; c < 6; c++) this.compXfStack[outXfOff + c] = this.compXfStack[parentXfOff + c];
    for (let i = len - 1; i >= 0; i--) {
      const lb = h.offLayers + this.parentChain[i] * NvLottieFormatPolicy.lottieLayerWords;
      this.evalTrack(w, h, w[lb + 5], frame, 0.0, 0.0, 0.0);
      const ax = this.tmpTrack[0], ay = this.tmpTrack[1];
      this.evalTrack(w, h, w[lb + 6], frame, 0.0, 0.0, 0.0);
      const px = this.tmpTrack[0], py = this.tmpTrack[1];
      this.evalTrack(w, h, w[lb + 7], frame, 100.0, 100.0, 0.0);
      const sx = this.tmpTrack[0], sy = this.tmpTrack[1];
      const rot = this.eval1d(w, h, w[lb + 8], frame, 0.0);
      lottieBuildMatrix(ax, ay, px, py, sx, sy, rot, this.tmpMat);
      lottieMulMatrix(this.compXfStack, outXfOff, this.tmpMat, 0, this.compXfStack, outXfOff);
    }
    const lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
    const ownOp = lottieClamp(this.eval1d(w, h, w[lb + 9], frame, 100.0) * 0.01, 0.0, 1.0);
    return parentOp * ownOp;
  }

  private evalComp(
    w: Uint32Array, h: LottieHeader, compIdx: number, frame: number,
    parentXfOff: number, parentOp: number, depth: number,
  ): void {
    if (depth > NvLottieFormatPolicy.lottieMaxPrecompDepth || compIdx < 0 || compIdx >= h.compCount) {
      return;
    }
    const cb = h.offComps + compIdx * NvLottieFormatPolicy.lottieCompWords;
    const firstL = w[cb], cntL = w[cb + 1];
    const layerXfOff = (depth + 1) * 6;
    for (let rev = cntL - 1; rev >= 0; rev--) {
      const li = firstL + rev;
      if (li < 0 || li >= h.layerCount) continue;
      const lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
      if ((w[lb + 15] & 1) !== 0) continue;
      const ip = bitsToF32(w[lb + 2]), op = bitsToF32(w[lb + 3]);
      if (frame < ip || frame >= op) {
        if (!(frame === op && Math.abs(op - ip) > 1e-4 && frame === h.outFrame)) continue;
      }
      const layerOp = this.resolveLayerXf(w, h, li, frame, parentXfOff, parentOp, layerXfOff);
      if (layerOp <= 1e-4) continue;
      const kind = w[lb];
      if (kind === NvLottieFormatPolicy.lottieLayerNull) {
        continue;
      } else if (kind === NvLottieFormatPolicy.lottieLayerSolid) {
        const sw = bitsToF32(w[lb + 12]), sh = bitsToF32(w[lb + 13]);
        if (sw > 0.0 && sh > 0.0) {
          const raw = w[lb + 11];
          const r = raw & 0xff, g = (raw >>> 8) & 0xff, b = (raw >>> 16) & 0xff;
          const a = lottieClamp(Math.round(((raw >>> 24) & 0xff) * layerOp), 0, 255);
          if (a > 0) {
            const cs = this.pathCmds.count;
            lottieEmitRect(sw * 0.5, sh * 0.5, sw, sh, 0.0, false, this.compXfStack, layerXfOff, this.pathCmds);
            if (this.pathCmds.count > cs) {
              this.pushCmd(cs, this.pathCmds.count, false, ((a << 24) | (r << 16) | (g << 8) | b) >>> 0, false, 0.0, 1, 1, 4.0);
            }
          }
        }
      } else if (kind === NvLottieFormatPolicy.lottieLayerShape) {
        const firstS = w[lb + 10], cntS = w[lb + 11];
        const geoBase = this.geoCmds.count;
        for (let c = 0; c < 6; c++) this.groupXfStack[c] = this.compXfStack[layerXfOff + c];
        this.evalShapeScope(w, h, firstS, firstS + cntS, frame, 0, layerOp, false, 0.0, 100.0, 0.0, false, 0);
        this.geoCmds.truncate(geoBase);
      } else if (kind === NvLottieFormatPolicy.lottieLayerPrecomp) {
        const childComp = w[lb + 10], st = bitsToF32(w[lb + 4]), sr = bitsToF32(w[lb + 14]);
        if (sr !== 0.0) this.evalComp(w, h, childComp, (frame - st) / sr, layerXfOff, layerOp, depth + 1);
      }
    }
  }

  private evalShapeScope(
    w: Uint32Array, h: LottieHeader, startSi: number, endSi: number, frame: number,
    xfOff: number, opacity: number, hasTrim: boolean,
    trimS: number, trimE: number, trimO: number, trimInd: boolean, depth: number,
  ): void {
    if (depth > NvLottieFormatPolicy.lottieMaxGroupDepth || startSi >= endSi || endSi > h.shapeCount) {
      return;
    }
    const listBase = this.childLen;
    let si = startSi;
    while (si < endSi) {
      const sb = h.offShapes + si * NvLottieFormatPolicy.lottieShapeWords;
      const kind = w[sb], hidden = (w[sb + 11] & 1) !== 0;
      this.pushChild(si);
      if (kind === NvLottieFormatPolicy.lottieShapeGroupStart) {
        si += 1 + w[sb + 8] + 1;
      } else if (kind === NvLottieFormatPolicy.lottieShapeGroupEnd) {
        si++;
      } else {
        if (kind === NvLottieFormatPolicy.lottieShapeTrim && !hidden) {
          hasTrim = true;
          trimS = this.eval1d(w, h, w[sb + 1], frame, 0.0);
          trimE = this.eval1d(w, h, w[sb + 2], frame, 100.0);
          trimO = this.eval1d(w, h, w[sb + 3], frame, 0.0);
          trimInd = w[sb + 10] === 2;
        }
        si++;
      }
    }
    const listEnd = this.childLen, geoStart = this.geoCmds.count;

    for (let pos = listBase; pos < listEnd; pos++) {
      const idx = this.childIndices[pos];
      const sb = h.offShapes + idx * NvLottieFormatPolicy.lottieShapeWords;
      if ((w[sb + 11] & 1) !== 0) continue;
      const kind = w[sb];
      if (kind === NvLottieFormatPolicy.lottieShapePath) {
        this.emitPathKfs(w, h, w[sb + 8], w[sb + 9], frame, xfOff);
      } else if (kind === NvLottieFormatPolicy.lottieShapeRect) {
        this.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        const px = this.tmpTrack[0], py = this.tmpTrack[1];
        this.evalTrack(w, h, w[sb + 2], frame, 0.0, 0.0, 0.0);
        lottieEmitRect(
          px, py, this.tmpTrack[0], this.tmpTrack[1],
          this.eval1d(w, h, w[sb + 3], frame, 0.0), w[sb + 10] === 3,
          this.groupXfStack, xfOff, this.geoCmds,
        );
      } else if (kind === NvLottieFormatPolicy.lottieShapeEllipse) {
        this.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        const px = this.tmpTrack[0], py = this.tmpTrack[1];
        this.evalTrack(w, h, w[sb + 2], frame, 0.0, 0.0, 0.0);
        lottieEmitEllipse(
          px, py, this.tmpTrack[0], this.tmpTrack[1], w[sb + 10] === 3,
          this.groupXfStack, xfOff, this.geoCmds,
        );
      } else if (kind === NvLottieFormatPolicy.lottieShapePolystar) {
        this.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        const px = this.tmpTrack[0], py = this.tmpTrack[1];
        lottieEmitPolystar(
          w[sb + 10] !== 2, px, py,
          this.eval1d(w, h, w[sb + 2], frame, 5.0), this.eval1d(w, h, w[sb + 3], frame, 0.0),
          this.eval1d(w, h, w[sb + 4], frame, 25.0), this.eval1d(w, h, w[sb + 5], frame, 50.0),
          this.eval1d(w, h, w[sb + 6], frame, 0.0), this.eval1d(w, h, w[sb + 7], frame, 0.0),
          this.groupXfStack, xfOff, this.geoCmds,
        );
      }
    }
    const geoEnd = this.geoCmds.count;

    for (let pos = listEnd - 1; pos >= listBase; pos--) {
      const idx = this.childIndices[pos];
      const sb = h.offShapes + idx * NvLottieFormatPolicy.lottieShapeWords;
      if ((w[sb + 11] & 1) !== 0) continue;
      const kind = w[sb];
      if (kind === NvLottieFormatPolicy.lottieShapeGroupStart) {
        this.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        const ax = this.tmpTrack[0], ay = this.tmpTrack[1];
        this.evalTrack(w, h, w[sb + 2], frame, 0.0, 0.0, 0.0);
        const px = this.tmpTrack[0], py = this.tmpTrack[1];
        this.evalTrack(w, h, w[sb + 3], frame, 100.0, 100.0, 0.0);
        const sx = this.tmpTrack[0], sy = this.tmpTrack[1];
        const rot = this.eval1d(w, h, w[sb + 4], frame, 0.0);
        const gop = lottieClamp(this.eval1d(w, h, w[sb + 5], frame, 100.0) * 0.01, 0.0, 1.0);
        const childOp = opacity * gop;
        if (childOp > 1e-4) {
          const childXfOff = (depth + 1) * 6;
          lottieBuildMatrix(ax, ay, px, py, sx, sy, rot, this.tmpMat);
          lottieMulMatrix(this.groupXfStack, xfOff, this.tmpMat, 0, this.groupXfStack, childXfOff);
          this.evalShapeScope(
            w, h, idx + 1, idx + 1 + w[sb + 8], frame, childXfOff, childOp,
            hasTrim, trimS, trimE, trimO, trimInd, depth + 1,
          );
        }
      } else if (kind === NvLottieFormatPolicy.lottieShapeFill && geoEnd > geoStart) {
        this.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        const r = Math.round(lottieClamp(this.tmpTrack[0], 0.0, 1.0) * 255.0);
        const g = Math.round(lottieClamp(this.tmpTrack[1], 0.0, 1.0) * 255.0);
        const b = Math.round(lottieClamp(this.tmpTrack[2], 0.0, 1.0) * 255.0);
        const fo = lottieClamp(this.eval1d(w, h, w[sb + 2], frame, 100.0) * 0.01, 0.0, 1.0);
        const a = lottieClamp(Math.round(opacity * fo * 255.0), 0, 255);
        if (a > 0) {
          this.emitPaint(
            geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd, false,
            ((a << 24) | (r << 16) | (g << 8) | b) >>> 0, w[sb + 10] === 2, 0.0, 1, 1, 4.0,
          );
        }
      } else if (kind === NvLottieFormatPolicy.lottieShapeStroke && geoEnd > geoStart) {
        this.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        const r = Math.round(lottieClamp(this.tmpTrack[0], 0.0, 1.0) * 255.0);
        const g = Math.round(lottieClamp(this.tmpTrack[1], 0.0, 1.0) * 255.0);
        const b = Math.round(lottieClamp(this.tmpTrack[2], 0.0, 1.0) * 255.0);
        const so = lottieClamp(this.eval1d(w, h, w[sb + 2], frame, 100.0) * 0.01, 0.0, 1.0);
        const sw = Math.max(this.eval1d(w, h, w[sb + 3], frame, 1.0), 0.0) *
          lottieApproxScale(this.groupXfStack, xfOff);
        const a = lottieClamp(Math.round(opacity * so * 255.0), 0, 255);
        if (a > 0 && sw > 1e-4) {
          const aux2 = w[sb + 10];
          this.emitPaint(
            geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd, true,
            ((a << 24) | (r << 16) | (g << 8) | b) >>> 0, false, sw,
            aux2 & 0xf, (aux2 >>> 4) & 0xf, Math.max((aux2 >>> 8) * 0.1, 1.0),
          );
        }
      }
    }
    this.childLen = listBase;
    this.geoCmds.truncate(geoStart);
  }

  private emitPaint(
    gs: number, ge: number, hasTrim: boolean, ts: number, te: number, to: number, ind: boolean,
    isStroke: boolean, argb: number, eo: boolean, sw: number, cap: number, join: number, ml: number,
  ): void {
    const cs = this.pathCmds.count;
    if (hasTrim) {
      this.trimScratch.apply(this.geoCmds, gs, ge, ts, te, to, ind, this.trimmedCmds);
      this.pathCmds.appendSlice(this.trimmedCmds, 0, this.trimmedCmds.count);
    } else {
      this.pathCmds.appendSlice(this.geoCmds, gs, ge);
    }
    if (this.pathCmds.count > cs) {
      this.pushCmd(cs, this.pathCmds.count, isStroke, argb, eo, sw, cap, join, ml);
    }
  }

  private readV(w: Uint32Array, h: LottieHeader, fo: number, i: number, out6: Float32Array): void {
    const b = h.offFloats + fo + i * 6;
    for (let c = 0; c < 6; c++) out6[c] = bitsToF32(w[b + c]);
  }

  private emitBezierSeg(a: Float32Array, b: Float32Array, xfOff: number): void {
    const xf = this.groupXfStack;
    const straight =
      Math.abs(a[4]) < 1e-5 && Math.abs(a[5]) < 1e-5 &&
      Math.abs(b[2]) < 1e-5 && Math.abs(b[3]) < 1e-5;
    if (straight) {
      this.geoCmds.lineTo(
        xf[xfOff] * b[0] + xf[xfOff + 2] * b[1] + xf[xfOff + 4],
        xf[xfOff + 1] * b[0] + xf[xfOff + 3] * b[1] + xf[xfOff + 5],
      );
    } else {
      const x1 = a[0] + a[4], y1 = a[1] + a[5], x2 = b[0] + b[2], y2 = b[1] + b[3];
      this.geoCmds.cubicTo(
        xf[xfOff] * x1 + xf[xfOff + 2] * y1 + xf[xfOff + 4],
        xf[xfOff + 1] * x1 + xf[xfOff + 3] * y1 + xf[xfOff + 5],
        xf[xfOff] * x2 + xf[xfOff + 2] * y2 + xf[xfOff + 4],
        xf[xfOff + 1] * x2 + xf[xfOff + 3] * y2 + xf[xfOff + 5],
        xf[xfOff] * b[0] + xf[xfOff + 2] * b[1] + xf[xfOff + 4],
        xf[xfOff + 1] * b[0] + xf[xfOff + 3] * b[1] + xf[xfOff + 5],
      );
    }
  }

  private emitSinglePk(w: Uint32Array, h: LottieHeader, pkIdx: number, xfOff: number): void {
    const pb = h.offPathKfs + pkIdx * NvLottieFormatPolicy.lottiePathKfWords;
    const n = w[pb + 1];
    if (n <= 0) return;
    const fo = w[pb + 2], closed = (w[pb + 7] & 2) !== 0, xf = this.groupXfStack;
    this.readV(w, h, fo, 0, this.tmpVf);
    this.geoCmds.moveTo(
      xf[xfOff] * this.tmpVf[0] + xf[xfOff + 2] * this.tmpVf[1] + xf[xfOff + 4],
      xf[xfOff + 1] * this.tmpVf[0] + xf[xfOff + 3] * this.tmpVf[1] + xf[xfOff + 5],
    );
    const segs = closed ? n : n - 1;
    for (let i = 0; i < segs; i++) {
      this.readV(w, h, fo, i, this.tmpV0);
      this.readV(w, h, fo, (i + 1) % n, this.tmpV1);
      this.emitBezierSeg(this.tmpV0, this.tmpV1, xfOff);
    }
    if (closed) this.geoCmds.close();
  }

  private emitPathKfs(
    w: Uint32Array, h: LottieHeader, firstPk: number, cntPk: number, frame: number, xfOff: number,
  ): void {
    if (cntPk <= 0 || firstPk + cntPk > h.pathKfCount) return;
    if (cntPk === 1) { this.emitSinglePk(w, h, firstPk, xfOff); return; }
    if (frame <= bitsToF32(w[h.offPathKfs + firstPk * NvLottieFormatPolicy.lottiePathKfWords])) {
      this.emitSinglePk(w, h, firstPk, xfOff); return;
    }
    const lastIdx = firstPk + cntPk - 1;
    if (frame >= bitsToF32(w[h.offPathKfs + lastIdx * NvLottieFormatPolicy.lottiePathKfWords])) {
      this.emitSinglePk(w, h, lastIdx, xfOff); return;
    }
    let lo = 0, hi = cntPk - 1;
    while (lo + 1 < hi) {
      const mid = (lo + hi) >>> 1;
      const tMid = bitsToF32(w[h.offPathKfs + (firstPk + mid) * NvLottieFormatPolicy.lottiePathKfWords]);
      if (tMid <= frame) lo = mid; else hi = mid;
    }
    const idx0 = firstPk + lo, idx1 = idx0 + 1;
    const p0b = h.offPathKfs + idx0 * NvLottieFormatPolicy.lottiePathKfWords;
    const p1b = h.offPathKfs + idx1 * NvLottieFormatPolicy.lottiePathKfWords;
    const n0 = w[p0b + 1], n1 = w[p1b + 1], ta = bitsToF32(w[p0b]), tb = bitsToF32(w[p1b]);
    if ((w[p0b + 7] & 1) !== 0 || n0 <= 0 || n0 !== n1 || Math.abs(tb - ta) <= 1e-6) {
      this.emitSinglePk(w, h, idx0, xfOff); return;
    }
    const u = lottieClamp((frame - ta) / (tb - ta), 0.0, 1.0);
    const e = lottieSolveEasing(
      u, bitsToF32(w[p0b + 3]), bitsToF32(w[p0b + 4]), bitsToF32(w[p0b + 5]), bitsToF32(w[p0b + 6]),
    );
    const fo0 = w[p0b + 2], fo1 = w[p1b + 2], closed = (w[p0b + 7] & 2) !== 0;
    const lerpV = (i: number, out6: Float32Array): void => {
      const b0 = h.offFloats + fo0 + i * 6, b1 = h.offFloats + fo1 + i * 6;
      for (let c = 0; c < 6; c++) {
        const a = bitsToF32(w[b0 + c]);
        out6[c] = a + (bitsToF32(w[b1 + c]) - a) * e;
      }
    };
    const xf = this.groupXfStack;
    lerpV(0, this.tmpVf);
    this.geoCmds.moveTo(
      xf[xfOff] * this.tmpVf[0] + xf[xfOff + 2] * this.tmpVf[1] + xf[xfOff + 4],
      xf[xfOff + 1] * this.tmpVf[0] + xf[xfOff + 3] * this.tmpVf[1] + xf[xfOff + 5],
    );
    const segs = closed ? n0 : n0 - 1;
    for (let i = 0; i < segs; i++) {
      lerpV(i, this.tmpV0);
      lerpV((i + 1) % n0, this.tmpV1);
      this.emitBezierSeg(this.tmpV0, this.tmpV1, xfOff);
    }
    if (closed) this.geoCmds.close();
  }
}
