import { NvLottieFormatPolicy } from '../web/ts/nv_lottie_format_policy.generated.ts';
import { LottieTrackCtx } from './eval_tracks.ts';
import {
  LottiePathBuf,
  lottieApproxScale,
  lottieBuildMatrix,
  lottieClamp,
  lottieEmitEllipse,
  lottieEmitPolystar,
  lottieEmitRect,
  lottieMulMatrix,
} from './geometry.ts';
import {
  LottieHeader,
  LottieSlotOverridesView,
  bitsToF32,
  type LottieColorRgba,
} from './header.ts';
import { LottieTrimScratch } from './trim.ts';

export const LottieDrawOp = {
  solidFill: 0,
  solidStroke: 1,
  gradFill: 2,
  gradStroke: 3,
  matteBegin: 4,
  matteMask: 5,
  matteEnd: 6,
} as const;
export type LottieDrawOp = (typeof LottieDrawOp)[keyof typeof LottieDrawOp];

export interface LottieEvalOptions {
  readonly slots?: LottieSlotOverridesView | null;
  readonly primaryColor?: LottieColorRgba | null;
  readonly mirrorX?: boolean;
}

/**
 * Zero-alloc per-frame evaluator over validated flat `NVLT` v2 `Uint32Array` words.
 */
export class LottieEvaluator {
  cmdCount = 0;
  cmdKind: Uint8Array = new Uint8Array(64);
  cmdStart: Int32Array = new Int32Array(64);
  cmdEnd: Int32Array = new Int32Array(64);
  cmdIsStroke: Uint8Array = new Uint8Array(64);
  cmdArgb: Uint32Array = new Uint32Array(64);
  cmdEvenOdd: Uint8Array = new Uint8Array(64);
  cmdStrokeWidth: Float32Array = new Float32Array(64);
  cmdCap: Uint8Array = new Uint8Array(64);
  cmdJoin: Uint8Array = new Uint8Array(64);
  cmdMiter: Float32Array = new Float32Array(64);
  cmdGradKind: Uint8Array = new Uint8Array(64);
  cmdGradGeom: Float32Array = new Float32Array(64 * 6);
  cmdStopStart: Int32Array = new Int32Array(64);
  cmdStopEnd: Int32Array = new Int32Array(64);
  cmdDashStart: Int32Array = new Int32Array(64);
  cmdDashEnd: Int32Array = new Int32Array(64);
  cmdDashOffset: Float32Array = new Float32Array(64);

  readonly pathCmds: LottiePathBuf = new LottiePathBuf();
  private readonly tracks: LottieTrackCtx = new LottieTrackCtx();
  private readonly geoCmds: LottiePathBuf = new LottiePathBuf();
  private readonly trimmedCmds: LottiePathBuf = new LottiePathBuf();
  private readonly trimScratch: LottieTrimScratch = new LottieTrimScratch();
  private childIndices: Int32Array = new Int32Array(64);
  private childLen = 0;
  private readonly parentChain: Int32Array = new Int32Array(
    NvLottieFormatPolicy.lottieMaxParentDepth + 1,
  );
  private readonly compXfStack: Float32Array = new Float32Array(
    (NvLottieFormatPolicy.lottieMaxPrecompDepth + 4) * 6,
  );
  private readonly groupXfStack: Float32Array = new Float32Array(
    (NvLottieFormatPolicy.lottieMaxGroupDepth + 4) * 6,
  );
  private readonly tmpMat: Float32Array = new Float32Array(6);

  get gradStopCount(): number {
    return this.tracks.gradStopCount;
  }
  get gradStopOffset(): Float32Array {
    return this.tracks.gradStopOffset;
  }
  get gradStopArgb(): Uint32Array {
    return this.tracks.gradStopArgb;
  }
  get dashFloatCount(): number {
    return this.tracks.dashFloatCount;
  }
  get dashFloats(): Float32Array {
    return this.tracks.dashFloats;
  }

  private ensureCmdCap(): void {
    if (this.cmdCount < this.cmdStart.length) return;
    const n = this.cmdStart.length * 2;
    const growU8 = (a: Uint8Array): Uint8Array => {
      const r = new Uint8Array(n); r.set(a.subarray(0, this.cmdCount)); return r;
    };
    const growI32 = (a: Int32Array): Int32Array => {
      const r = new Int32Array(n); r.set(a.subarray(0, this.cmdCount)); return r;
    };
    const growU32 = (a: Uint32Array): Uint32Array => {
      const r = new Uint32Array(n); r.set(a.subarray(0, this.cmdCount)); return r;
    };
    const growF32 = (a: Float32Array, mul = 1): Float32Array => {
      const r = new Float32Array(n * mul); r.set(a.subarray(0, this.cmdCount * mul)); return r;
    };
    this.cmdKind = growU8(this.cmdKind);
    this.cmdStart = growI32(this.cmdStart);
    this.cmdEnd = growI32(this.cmdEnd);
    this.cmdIsStroke = growU8(this.cmdIsStroke);
    this.cmdArgb = growU32(this.cmdArgb);
    this.cmdEvenOdd = growU8(this.cmdEvenOdd);
    this.cmdStrokeWidth = growF32(this.cmdStrokeWidth);
    this.cmdCap = growU8(this.cmdCap);
    this.cmdJoin = growU8(this.cmdJoin);
    this.cmdMiter = growF32(this.cmdMiter);
    this.cmdGradKind = growU8(this.cmdGradKind);
    this.cmdGradGeom = growF32(this.cmdGradGeom, 6);
    this.cmdStopStart = growI32(this.cmdStopStart);
    this.cmdStopEnd = growI32(this.cmdStopEnd);
    this.cmdDashStart = growI32(this.cmdDashStart);
    this.cmdDashEnd = growI32(this.cmdDashEnd);
    this.cmdDashOffset = growF32(this.cmdDashOffset);
  }

  private pushCmd(
    op: LottieDrawOp, cs: number, ce: number, argb: number, eoOrInv: boolean,
    sw: number, cap: number, join: number, ml: number,
    gradKind: number, stopStart: number, stopEnd: number,
    dashStart: number, dashEnd: number, dashOffset: number,
  ): void {
    this.ensureCmdCap();
    const i = this.cmdCount++;
    this.cmdKind[i] = op;
    this.cmdStart[i] = cs;
    this.cmdEnd[i] = ce;
    this.cmdIsStroke[i] = op === LottieDrawOp.solidStroke || op === LottieDrawOp.gradStroke ? 1 : 0;
    this.cmdArgb[i] = argb >>> 0;
    this.cmdEvenOdd[i] = eoOrInv ? 1 : 0;
    this.cmdStrokeWidth[i] = sw;
    this.cmdCap[i] = cap;
    this.cmdJoin[i] = join;
    this.cmdMiter[i] = ml;
    this.cmdGradKind[i] = gradKind;
    if (op === LottieDrawOp.gradFill || op === LottieDrawOp.gradStroke) {
      const go = i * 6;
      const gp = this.tracks.tmpGradPts;
      for (let c = 0; c < 6; c++) this.cmdGradGeom[go + c] = gp[c];
    }
    this.cmdStopStart[i] = stopStart;
    this.cmdStopEnd[i] = stopEnd;
    this.cmdDashStart[i] = dashStart;
    this.cmdDashEnd[i] = dashEnd;
    this.cmdDashOffset[i] = dashOffset;
  }

  private pushChild(idx: number): void {
    if (this.childLen >= this.childIndices.length) {
      const next = new Int32Array(this.childIndices.length * 2);
      next.set(this.childIndices.subarray(0, this.childLen));
      this.childIndices = next;
    }
    this.childIndices[this.childLen++] = idx;
  }

  evaluateFrame(
    words: Uint32Array,
    h: LottieHeader,
    frame: number,
    opts?: LottieEvalOptions,
  ): void {
    this.cmdCount = 0;
    this.pathCmds.clear();
    this.geoCmds.clear();
    this.childLen = 0;
    this.tracks.beginFrame(opts?.slots ?? null, opts?.primaryColor ?? null);

    const safeF = Number.isFinite(frame) ? frame : 0.0;
    if (opts?.mirrorX) {
      this.compXfStack[0] = -1.0; this.compXfStack[1] = 0.0;
      this.compXfStack[2] = 0.0; this.compXfStack[3] = 1.0;
      this.compXfStack[4] = h.width; this.compXfStack[5] = 0.0;
    } else {
      this.compXfStack[0] = 1.0; this.compXfStack[1] = 0.0;
      this.compXfStack[2] = 0.0; this.compXfStack[3] = 1.0;
      this.compXfStack[4] = 0.0; this.compXfStack[5] = 0.0;
    }
    this.evalComp(words, h, 0, safeF, 0, 1.0, 0, 0);
    this.tracks.endFrame();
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
    const tr = this.tracks;
    for (let c = 0; c < 6; c++) this.compXfStack[outXfOff + c] = this.compXfStack[parentXfOff + c];
    for (let i = len - 1; i >= 0; i--) {
      const lb = h.offLayers + this.parentChain[i] * NvLottieFormatPolicy.lottieLayerWords;
      tr.evalTrack(w, h, w[lb + 5], frame, 0.0, 0.0, 0.0);
      const ax = tr.out[0], ay = tr.out[1];
      tr.evalTrack(w, h, w[lb + 6], frame, 0.0, 0.0, 0.0);
      const px = tr.out[0], py = tr.out[1];
      tr.evalTrack(w, h, w[lb + 7], frame, 100.0, 100.0, 0.0);
      const sx = tr.out[0], sy = tr.out[1];
      const rot = tr.eval1d(w, h, w[lb + 8], frame, 0.0);
      lottieBuildMatrix(ax, ay, px, py, sx, sy, rot, this.tmpMat);
      lottieMulMatrix(this.compXfStack, outXfOff, this.tmpMat, 0, this.compXfStack, outXfOff);
    }
    const lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
    const ownOp = lottieClamp(tr.eval1d(w, h, w[lb + 9], frame, 100.0) * 0.01, 0.0, 1.0);
    return parentOp * ownOp;
  }

  private evalComp(
    w: Uint32Array, h: LottieHeader, compIdx: number, frame: number,
    parentXfOff: number, parentOp: number, depth: number, matteDepth: number,
  ): void {
    if (depth > NvLottieFormatPolicy.lottieMaxPrecompDepth || compIdx < 0 || compIdx >= h.compCount) {
      return;
    }
    const cb = h.offComps + compIdx * NvLottieFormatPolicy.lottieCompWords;
    const firstL = w[cb], cntL = w[cb + 1];
    const skipMask =
      NvLottieFormatPolicy.lottieLayerFlagHidden | NvLottieFormatPolicy.lottieLayerFlagMatteSource;
    for (let rev = cntL - 1; rev >= 0; rev--) {
      const li = firstL + rev;
      if (li < 0 || li >= h.layerCount) continue;
      const lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
      if ((w[lb + 15] & skipMask) !== 0) continue;
      this.evalLayerWithMatte(w, h, li, frame, parentXfOff, parentOp, depth, matteDepth);
    }
  }

  private evalLayerWithMatte(
    w: Uint32Array, h: LottieHeader, li: number, frame: number,
    parentXfOff: number, parentOp: number, depth: number, matteDepth: number,
  ): void {
    const lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
    const matteMode = w[lb + 16];
    const matteIdx = w[lb + 17];
    const validMatteMode =
      matteMode === NvLottieFormatPolicy.lottieMatteAlpha ||
      matteMode === NvLottieFormatPolicy.lottieMatteAlphaInverted ||
      matteMode === NvLottieFormatPolicy.lottieMatteLuma ||
      matteMode === NvLottieFormatPolicy.lottieMatteLumaInverted;
    const hasMatte =
      matteMode !== NvLottieFormatPolicy.lottieMatteNone &&
      validMatteMode &&
      matteIdx !== NvLottieFormatPolicy.lottieNoneIndex &&
      matteIdx < h.layerCount &&
      matteDepth < NvLottieFormatPolicy.lottieMaxMatteDepth;

    if (!hasMatte) {
      this.evalLayerBody(w, h, li, frame, parentXfOff, parentOp, depth, matteDepth);
      return;
    }

    const beginIdx = this.cmdCount;
    this.pushCmd(LottieDrawOp.matteBegin, 0, 0, 0, false, 0, 1, 1, 4, 0, 0, 0, 0, 0, 0);
    const contentStart = this.cmdCount;

    this.evalLayerBody(w, h, li, frame, parentXfOff, parentOp, depth, matteDepth);
    if (this.cmdCount === contentStart) {
      this.cmdCount = beginIdx;
      return;
    }

    const inverted =
      matteMode === NvLottieFormatPolicy.lottieMatteAlphaInverted ||
      matteMode === NvLottieFormatPolicy.lottieMatteLumaInverted;
    this.pushCmd(LottieDrawOp.matteMask, 0, 0, 0, inverted, 0, 1, 1, 4, 0, 0, 0, 0, 0, 0);

    const mlb = h.offLayers + matteIdx * NvLottieFormatPolicy.lottieLayerWords;
    if ((w[mlb + 15] & NvLottieFormatPolicy.lottieLayerFlagHidden) === 0) {
      this.evalLayerWithMatte(w, h, matteIdx, frame, parentXfOff, 1.0, depth, matteDepth + 1);
    }

    this.pushCmd(LottieDrawOp.matteEnd, 0, 0, 0, false, 0, 1, 1, 4, 0, 0, 0, 0, 0, 0);
  }

  private evalLayerBody(
    w: Uint32Array, h: LottieHeader, li: number, frame: number,
    parentXfOff: number, parentOp: number, depth: number, matteDepth: number,
  ): void {
    const lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
    const ip = bitsToF32(w[lb + 2]), op = bitsToF32(w[lb + 3]);
    if (frame < ip || frame >= op) {
      if (!(frame === op && Math.abs(op - ip) > 1e-4 && frame === h.outFrame)) return;
    }
    const layerXfOff = (depth + 1) * 6;
    const layerOp = this.resolveLayerXf(w, h, li, frame, parentXfOff, parentOp, layerXfOff);
    if (layerOp <= 1e-4) return;
    const kind = w[lb];
    if (kind === NvLottieFormatPolicy.lottieLayerNull) {
      return;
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
            this.pushCmd(
              LottieDrawOp.solidFill, cs, this.pathCmds.count,
              ((a << 24) | (r << 16) | (g << 8) | b) >>> 0, false, 0, 1, 1, 4, 0, 0, 0, 0, 0, 0,
            );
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
      if (sr !== 0.0) {
        this.evalComp(w, h, childComp, (frame - st) / sr, layerXfOff, layerOp, depth + 1, matteDepth);
      }
    }
  }

  private evalShapeScope(
    w: Uint32Array, h: LottieHeader, startSi: number, endSi: number, frame: number,
    xfOff: number, opacity: number, hasTrim: boolean,
    trimS: number, trimE: number, trimO: number, trimInd: boolean, depth: number,
  ): void {
    if (
      depth > NvLottieFormatPolicy.lottieMaxGroupDepth ||
      startSi < 0 ||
      startSi >= endSi ||
      endSi > h.shapeCount
    ) {
      return;
    }
    const tr = this.tracks;
    const listBase = this.childLen;
    let si = startSi;
    while (si < endSi) {
      const sb = h.offShapes + si * NvLottieFormatPolicy.lottieShapeWords;
      const kind = w[sb], hidden = (w[sb + 11] & 1) !== 0;
      if (kind === NvLottieFormatPolicy.lottieShapeGroupStart) {
        const childCount = w[sb + 8];
        if (childCount < 0 || childCount >= endSi - si - 1) break;
        const groupEndIdx = si + 1 + childCount;
        const eb = h.offShapes + groupEndIdx * NvLottieFormatPolicy.lottieShapeWords;
        if (w[eb] !== NvLottieFormatPolicy.lottieShapeGroupEnd) break;
        this.pushChild(si);
        si = groupEndIdx + 1;
      } else if (kind === NvLottieFormatPolicy.lottieShapeGroupEnd) {
        si++;
      } else {
        this.pushChild(si);
        if (kind === NvLottieFormatPolicy.lottieShapeTrim && !hidden) {
          hasTrim = true;
          trimS = tr.eval1d(w, h, w[sb + 1], frame, 0.0);
          trimE = tr.eval1d(w, h, w[sb + 2], frame, 100.0);
          trimO = tr.eval1d(w, h, w[sb + 3], frame, 0.0);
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
        tr.emitPathKfs(w, h, w[sb + 8], w[sb + 9], frame, this.groupXfStack, xfOff, this.geoCmds);
      } else if (kind === NvLottieFormatPolicy.lottieShapeRect) {
        tr.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        const px = tr.out[0], py = tr.out[1];
        tr.evalTrack(w, h, w[sb + 2], frame, 0.0, 0.0, 0.0);
        const reversed = w[sb + 10] === 3;
        lottieEmitRect(
          px, py, tr.out[0], tr.out[1],
          tr.eval1d(w, h, w[sb + 3], frame, 0.0), reversed,
          this.groupXfStack, xfOff, this.geoCmds,
        );
      } else if (kind === NvLottieFormatPolicy.lottieShapeEllipse) {
        tr.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        const px = tr.out[0], py = tr.out[1];
        tr.evalTrack(w, h, w[sb + 2], frame, 0.0, 0.0, 0.0);
        const reversed = w[sb + 10] === 3;
        lottieEmitEllipse(px, py, tr.out[0], tr.out[1], reversed, this.groupXfStack, xfOff, this.geoCmds);
      } else if (kind === NvLottieFormatPolicy.lottieShapePolystar) {
        tr.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        const px = tr.out[0], py = tr.out[1];
        lottieEmitPolystar(
          w[sb + 10] !== 2, px, py,
          tr.eval1d(w, h, w[sb + 2], frame, 5.0), tr.eval1d(w, h, w[sb + 3], frame, 0.0),
          tr.eval1d(w, h, w[sb + 4], frame, 25.0), tr.eval1d(w, h, w[sb + 5], frame, 50.0),
          tr.eval1d(w, h, w[sb + 6], frame, 0.0), tr.eval1d(w, h, w[sb + 7], frame, 0.0),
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
        tr.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        const ax = tr.out[0], ay = tr.out[1];
        tr.evalTrack(w, h, w[sb + 2], frame, 0.0, 0.0, 0.0);
        const px = tr.out[0], py = tr.out[1];
        tr.evalTrack(w, h, w[sb + 3], frame, 100.0, 100.0, 0.0);
        const sx = tr.out[0], sy = tr.out[1];
        const rot = tr.eval1d(w, h, w[sb + 4], frame, 0.0);
        const gop = lottieClamp(tr.eval1d(w, h, w[sb + 5], frame, 100.0) * 0.01, 0.0, 1.0);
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
        const hasA = tr.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0, 1.0);
        const r = Math.round(lottieClamp(tr.out[0], 0.0, 1.0) * 255.0);
        const g = Math.round(lottieClamp(tr.out[1], 0.0, 1.0) * 255.0);
        const b = Math.round(lottieClamp(tr.out[2], 0.0, 1.0) * 255.0);
        const ca = hasA ? lottieClamp(tr.out[3], 0.0, 1.0) : 1.0;
        const fo = lottieClamp(tr.eval1d(w, h, w[sb + 2], frame, 100.0) * 0.01, 0.0, 1.0);
        const a = lottieClamp(Math.round(opacity * fo * ca * 255.0), 0, 255);
        if (a > 0) {
          const evenOdd = w[sb + 10] === 2;
          this.emitPaint(
            geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd,
            LottieDrawOp.solidFill, ((a << 24) | (r << 16) | (g << 8) | b) >>> 0,
            evenOdd, 0.0, 1, 1, 4.0, 0, 0, 0, 0, 0, 0.0,
          );
        }
      } else if (kind === NvLottieFormatPolicy.lottieShapeStroke && geoEnd > geoStart) {
        const hasA = tr.evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0, 1.0);
        const r = Math.round(lottieClamp(tr.out[0], 0.0, 1.0) * 255.0);
        const g = Math.round(lottieClamp(tr.out[1], 0.0, 1.0) * 255.0);
        const b = Math.round(lottieClamp(tr.out[2], 0.0, 1.0) * 255.0);
        const ca = hasA ? lottieClamp(tr.out[3], 0.0, 1.0) : 1.0;
        const so = lottieClamp(tr.eval1d(w, h, w[sb + 2], frame, 100.0) * 0.01, 0.0, 1.0);
        const scale = lottieApproxScale(this.groupXfStack, xfOff);
        const sw = Math.max(tr.eval1d(w, h, w[sb + 3], frame, 1.0), 0.0) * scale;
        const a = lottieClamp(Math.round(opacity * so * ca * 255.0), 0, 255);
        if (a > 0 && sw > 1e-4) {
          tr.evalDashes(w, h, w[sb + 8], w[sb + 9], w[sb + 4], frame, scale);
          const aux2 = w[sb + 10];
          this.emitPaint(
            geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd,
            LottieDrawOp.solidStroke, ((a << 24) | (r << 16) | (g << 8) | b) >>> 0,
            false, sw, aux2 & 0xf, (aux2 >>> 4) & 0xf, Math.max((aux2 >>> 8) * 0.1, 1.0),
            0, 0, 0, tr.dashStart, tr.dashEnd, tr.dashOffset,
          );
        }
      } else if (kind === NvLottieFormatPolicy.lottieShapeGradientFill && geoEnd > geoStart) {
        const go = lottieClamp(tr.eval1d(w, h, w[sb + 3], frame, 100.0) * 0.01, 0.0, 1.0);
        const effOp = opacity * go;
        if (effOp > 1e-4) {
          const gradType = w[sb + 9];
          const gKind =
            gradType === NvLottieFormatPolicy.lottieGradientRadial
              ? NvLottieFormatPolicy.lottieGradientRadial
              : NvLottieFormatPolicy.lottieGradientLinear;
          tr.evalGradientGeometry(w, h, gKind, w[sb + 1], w[sb + 2], w[sb + 4], w[sb + 5], frame, this.groupXfStack, xfOff);
          tr.evalGradientStops(w, h, w[sb + 8], frame, effOp);
          const evenOdd = w[sb + 10] === 2;
          this.emitPaint(
            geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd,
            LottieDrawOp.gradFill, 0, evenOdd, 0.0, 1, 1, 4.0,
            gKind, tr.stopStart, tr.stopEnd, 0, 0, 0.0,
          );
        }
      } else if (kind === NvLottieFormatPolicy.lottieShapeGradientStroke && geoEnd > geoStart) {
        const go = lottieClamp(tr.eval1d(w, h, w[sb + 3], frame, 100.0) * 0.01, 0.0, 1.0);
        const scale = lottieApproxScale(this.groupXfStack, xfOff);
        const sw = Math.max(tr.eval1d(w, h, w[sb + 4], frame, 1.0), 0.0) * scale;
        const effOp = opacity * go;
        if (effOp > 1e-4 && sw > 1e-4) {
          const flags = w[sb + 11];
          const gKind =
            (flags & 2) !== 0
              ? NvLottieFormatPolicy.lottieGradientRadial
              : NvLottieFormatPolicy.lottieGradientLinear;
          tr.evalGradientGeometry(w, h, gKind, w[sb + 1], w[sb + 2], w[sb + 6], w[sb + 7], frame, this.groupXfStack, xfOff);
          tr.evalGradientStops(w, h, w[sb + 8], frame, effOp);
          tr.evalDashes(w, h, w[sb + 9], (flags >>> 8) & 0xff, w[sb + 5], frame, scale);
          const aux2 = w[sb + 10];
          this.emitPaint(
            geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd,
            LottieDrawOp.gradStroke, 0, false, sw,
            aux2 & 0xf, (aux2 >>> 4) & 0xf, Math.max((aux2 >>> 8) * 0.1, 1.0),
            gKind, tr.stopStart, tr.stopEnd, tr.dashStart, tr.dashEnd, tr.dashOffset,
          );
        }
      }
    }
    this.childLen = listBase;
    this.geoCmds.truncate(geoStart);
  }

  private emitPaint(
    gs: number, ge: number, hasTrim: boolean, ts: number, te: number, to: number, ind: boolean,
    op: LottieDrawOp, argb: number, eo: boolean, sw: number, cap: number, join: number, ml: number,
    gradKind: number, stopStart: number, stopEnd: number,
    dashStart: number, dashEnd: number, dashOffset: number,
  ): void {
    const cs = this.pathCmds.count;
    if (hasTrim) {
      this.trimScratch.apply(this.geoCmds, gs, ge, ts, te, to, ind, this.trimmedCmds);
      this.pathCmds.appendSlice(this.trimmedCmds, 0, this.trimmedCmds.count);
    } else {
      this.pathCmds.appendSlice(this.geoCmds, gs, ge);
    }
    if (this.pathCmds.count > cs) {
      this.pushCmd(
        op, cs, this.pathCmds.count, argb, eo, sw, cap, join, ml,
        gradKind, stopStart, stopEnd, dashStart, dashEnd, dashOffset,
      );
    }
  }
}
