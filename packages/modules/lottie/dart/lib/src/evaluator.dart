import 'dart:math' as math;
import 'dart:typed_data';

import 'geometry.dart';
import 'nv_lottie_format_policy.generated.dart';
import 'props.dart';

/// Typed-data per-frame evaluator over validated flat `nv.res.lottie` word slabs.
final class LottieEvaluator {
  int cmdCount = 0;
  Int32List cmdStart = Int32List(64);
  Int32List cmdEnd = Int32List(64);
  Uint8List cmdIsStroke = Uint8List(64);
  Uint32List cmdArgb = Uint32List(64);
  Uint8List cmdEvenOdd = Uint8List(64);
  Float32List cmdStrokeWidth = Float32List(64);
  Uint8List cmdCap = Uint8List(64);
  Uint8List cmdJoin = Uint8List(64);
  Float32List cmdMiter = Float32List(64);

  final LottiePathBuf pathCmds = LottiePathBuf();
  final LottiePathBuf _geoCmds = LottiePathBuf();
  final LottiePathBuf _trimmedCmds = LottiePathBuf();
  final LottieTrimScratch _trimScratch = LottieTrimScratch();
  Int32List _childIndices = Int32List(64);
  int _childLen = 0;
  final Int32List _parentChain = Int32List(NvLottieFormatPolicy.lottieMaxParentDepth + 1);
  final Float32List _tmpTrack = Float32List(4);
  final Float32List _tmpMat = Float32List(6);
  final Float32List _tmpV0 = Float32List(6);
  final Float32List _tmpV1 = Float32List(6);
  final Float32List _tmpVf = Float32List(6);
  final Float32List _ident = Float32List.fromList([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

  void _pushCmd(int cs, int ce, bool isStroke, int argb, bool eo, double sw, int cap, int join, double ml) {
    if (cmdCount >= cmdStart.length) {
      final capN = cmdStart.length * 2;
      cmdStart = Int32List(capN)..setRange(0, cmdCount, cmdStart);
      cmdEnd = Int32List(capN)..setRange(0, cmdCount, cmdEnd);
      cmdIsStroke = Uint8List(capN)..setRange(0, cmdCount, cmdIsStroke);
      cmdArgb = Uint32List(capN)..setRange(0, cmdCount, cmdArgb);
      cmdEvenOdd = Uint8List(capN)..setRange(0, cmdCount, cmdEvenOdd);
      cmdStrokeWidth = Float32List(capN)..setRange(0, cmdCount, cmdStrokeWidth);
      cmdCap = Uint8List(capN)..setRange(0, cmdCount, cmdCap);
      cmdJoin = Uint8List(capN)..setRange(0, cmdCount, cmdJoin);
      cmdMiter = Float32List(capN)..setRange(0, cmdCount, cmdMiter);
    }
    final i = cmdCount++;
    cmdStart[i] = cs;
    cmdEnd[i] = ce;
    cmdIsStroke[i] = isStroke ? 1 : 0;
    cmdArgb[i] = argb;
    cmdEvenOdd[i] = eo ? 1 : 0;
    cmdStrokeWidth[i] = sw;
    cmdCap[i] = cap;
    cmdJoin[i] = join;
    cmdMiter[i] = ml;
  }

  void _pushChild(int idx) {
    if (_childLen >= _childIndices.length) {
      _childIndices = Int32List(_childIndices.length * 2)..setRange(0, _childLen, _childIndices);
    }
    _childIndices[_childLen++] = idx;
  }

  void evaluateFrame(Uint32List words, LottieHeader h, double frame) {
    cmdCount = 0;
    pathCmds.clear();
    _geoCmds.clear();
    _childLen = 0;
    final safeF = frame.isFinite ? frame : 0.0;
    _evalComp(words, h, 0, safeF, _ident, 1.0, 0);
  }

  void _evalTrack(Uint32List w, LottieHeader h, int tid, double frame, double d0, double d1, double d2) {
    _tmpTrack[0] = d0; _tmpTrack[1] = d1; _tmpTrack[2] = d2; _tmpTrack[3] = 0.0;
    if (tid == NvLottieFormatPolicy.lottieNoneIndex || tid < 0 || tid >= h.trackCount) return;
    final tb = h.offTracks + tid * NvLottieFormatPolicy.lottieTrackWords;
    final dims = math.min(w[tb], 4);
    final first = w[tb + 1];
    final kfc = w[tb + 2];
    if (kfc == 0) {
      for (var i = 0; i < dims; i++) { _tmpTrack[i] = LottieHeader.bitsToF32(w[h.offFloats + first + i]); }
      return;
    }
    final fkb = h.offKeyframes + first * NvLottieFormatPolicy.lottieKeyframeWords;
    if (frame <= LottieHeader.bitsToF32(w[fkb]) || kfc == 1) {
      final vo = w[fkb + 1];
      for (var i = 0; i < dims; i++) { _tmpTrack[i] = LottieHeader.bitsToF32(w[h.offFloats + vo + i]); }
      return;
    }
    final lkb = h.offKeyframes + (first + kfc - 1) * NvLottieFormatPolicy.lottieKeyframeWords;
    if (frame >= LottieHeader.bitsToF32(w[lkb])) {
      final vo = w[lkb + 1];
      for (var i = 0; i < dims; i++) { _tmpTrack[i] = LottieHeader.bitsToF32(w[h.offFloats + vo + i]); }
      return;
    }
    var lo = 0, hi = kfc - 1;
    while (lo + 1 < hi) {
      final mid = (lo + hi) >>> 1;
      if (LottieHeader.bitsToF32(w[h.offKeyframes + (first + mid) * NvLottieFormatPolicy.lottieKeyframeWords]) <= frame) { lo = mid; }
      else { hi = mid; }
    }
    final k0 = h.offKeyframes + (first + lo) * NvLottieFormatPolicy.lottieKeyframeWords;
    final k1 = h.offKeyframes + (first + lo + 1) * NvLottieFormatPolicy.lottieKeyframeWords;
    final ta = LottieHeader.bitsToF32(w[k0]), tbT = LottieHeader.bitsToF32(w[k1]);
    final vo0 = w[k0 + 1], vo1 = w[k1 + 1];
    if ((w[k0 + 6] & 1) != 0 || (tbT - ta).abs() <= 1e-6) {
      for (var i = 0; i < dims; i++) { _tmpTrack[i] = LottieHeader.bitsToF32(w[h.offFloats + vo0 + i]); }
      return;
    }
    final u = ((frame - ta) / (tbT - ta)).clamp(0.0, 1.0);
    final e = lottieSolveEasing(u,
      LottieHeader.bitsToF32(w[k0 + 2]), LottieHeader.bitsToF32(w[k0 + 3]),
      LottieHeader.bitsToF32(w[k0 + 4]), LottieHeader.bitsToF32(w[k0 + 5]));
    for (var i = 0; i < dims; i++) {
      final a = LottieHeader.bitsToF32(w[h.offFloats + vo0 + i]);
      final b = LottieHeader.bitsToF32(w[h.offFloats + vo1 + i]);
      _tmpTrack[i] = a + (b - a) * e;
    }
  }

  double _eval1d(Uint32List w, LottieHeader h, int tid, double frame, double def) {
    _evalTrack(w, h, tid, frame, def, 0.0, 0.0);
    return _tmpTrack[0];
  }

  double _resolveLayerXf(Uint32List w, LottieHeader h, int li, double frame, Float32List parentXf, double parentOp, Float32List outXf) {
    var len = 0, cur = li;
    while (cur >= 0 && cur < h.layerCount && len <= NvLottieFormatPolicy.lottieMaxParentDepth) {
      _parentChain[len++] = cur;
      final p = w[h.offLayers + cur * NvLottieFormatPolicy.lottieLayerWords + 1];
      if (p == NvLottieFormatPolicy.lottieNoneIndex) break;
      cur = p;
    }
    outXf.setRange(0, 6, parentXf);
    for (var i = len - 1; i >= 0; i--) {
      final lb = h.offLayers + _parentChain[i] * NvLottieFormatPolicy.lottieLayerWords;
      _evalTrack(w, h, w[lb + 5], frame, 0.0, 0.0, 0.0);
      final ax = _tmpTrack[0], ay = _tmpTrack[1];
      _evalTrack(w, h, w[lb + 6], frame, 0.0, 0.0, 0.0);
      final px = _tmpTrack[0], py = _tmpTrack[1];
      _evalTrack(w, h, w[lb + 7], frame, 100.0, 100.0, 0.0);
      final sx = _tmpTrack[0], sy = _tmpTrack[1];
      final rot = _eval1d(w, h, w[lb + 8], frame, 0.0);
      lottieBuildMatrix(ax, ay, px, py, sx, sy, rot, _tmpMat);
      lottieMulMatrix(outXf, _tmpMat, outXf);
    }
    final lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
    final ownOp = (_eval1d(w, h, w[lb + 9], frame, 100.0) * 0.01).clamp(0.0, 1.0);
    return parentOp * ownOp;
  }

  void _evalComp(Uint32List w, LottieHeader h, int compIdx, double frame, Float32List parentXf, double parentOp, int depth) {
    if (depth > NvLottieFormatPolicy.lottieMaxPrecompDepth || compIdx < 0 || compIdx >= h.compCount) return;
    final cb = h.offComps + compIdx * NvLottieFormatPolicy.lottieCompWords;
    final firstL = w[cb], cntL = w[cb + 1];
    final layerXf = Float32List(6);
    for (var rev = cntL - 1; rev >= 0; rev--) {
      final li = firstL + rev;
      if (li < 0 || li >= h.layerCount) continue;
      final lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
      if ((w[lb + 15] & 1) != 0) continue;
      final ip = LottieHeader.bitsToF32(w[lb + 2]), op = LottieHeader.bitsToF32(w[lb + 3]);
      if (frame < ip || frame >= op) {
        if (!(frame == op && (op - ip).abs() > 1e-4 && frame == h.outFrame)) continue;
      }
      final layerOp = _resolveLayerXf(w, h, li, frame, parentXf, parentOp, layerXf);
      if (layerOp <= 1e-4) continue;
      final kind = w[lb];
      if (kind == NvLottieFormatPolicy.lottieLayerNull) {
        continue;
      } else if (kind == NvLottieFormatPolicy.lottieLayerSolid) {
        final sw = LottieHeader.bitsToF32(w[lb + 12]), sh = LottieHeader.bitsToF32(w[lb + 13]);
        if (sw > 0.0 && sh > 0.0) {
          final raw = w[lb + 11];
          final r = raw & 0xFF, g = (raw >>> 8) & 0xFF, b = (raw >>> 16) & 0xFF;
          final a = (((raw >>> 24) & 0xFF) * layerOp).round().clamp(0, 255);
          if (a > 0) {
            final cs = pathCmds.count;
            lottieEmitRect(sw * 0.5, sh * 0.5, sw, sh, 0.0, false, layerXf, pathCmds);
            if (pathCmds.count > cs) {
              _pushCmd(cs, pathCmds.count, false, (a << 24) | (r << 16) | (g << 8) | b, false, 0.0, 1, 1, 4.0);
            }
          }
        }
      } else if (kind == NvLottieFormatPolicy.lottieLayerShape) {
        final firstS = w[lb + 10], cntS = w[lb + 11];
        final geoBase = _geoCmds.count;
        _evalShapeScope(w, h, firstS, firstS + cntS, frame, layerXf, layerOp, false, 0.0, 100.0, 0.0, false, 0);
        _geoCmds.truncate(geoBase);
      } else if (kind == NvLottieFormatPolicy.lottieLayerPrecomp) {
        final childComp = w[lb + 10];
        final st = LottieHeader.bitsToF32(w[lb + 4]);
        final sr = LottieHeader.bitsToF32(w[lb + 14]);
        if (sr != 0.0) _evalComp(w, h, childComp, (frame - st) / sr, layerXf, layerOp, depth + 1);
      }
    }
  }

  void _evalShapeScope(Uint32List w, LottieHeader h, int startSi, int endSi, double frame, Float32List xf, double opacity,
      bool hasTrim, double trimS, double trimE, double trimO, bool trimInd, int depth) {
    if (depth > NvLottieFormatPolicy.lottieMaxGroupDepth || startSi >= endSi || endSi > h.shapeCount) return;
    final listBase = _childLen;
    var si = startSi;
    while (si < endSi) {
      final sb = h.offShapes + si * NvLottieFormatPolicy.lottieShapeWords;
      final kind = w[sb];
      final hidden = (w[sb + 11] & 1) != 0;
      _pushChild(si);
      if (kind == NvLottieFormatPolicy.lottieShapeGroupStart) {
        si += 1 + w[sb + 8] + 1;
      } else if (kind == NvLottieFormatPolicy.lottieShapeGroupEnd) {
        si++;
      } else {
        if (kind == NvLottieFormatPolicy.lottieShapeTrim && !hidden) {
          hasTrim = true;
          trimS = _eval1d(w, h, w[sb + 1], frame, 0.0);
          trimE = _eval1d(w, h, w[sb + 2], frame, 100.0);
          trimO = _eval1d(w, h, w[sb + 3], frame, 0.0);
          trimInd = w[sb + 10] == 2;
        }
        si++;
      }
    }
    final listEnd = _childLen;
    final geoStart = _geoCmds.count;

    for (var pos = listBase; pos < listEnd; pos++) {
      final idx = _childIndices[pos];
      final sb = h.offShapes + idx * NvLottieFormatPolicy.lottieShapeWords;
      if ((w[sb + 11] & 1) != 0) continue;
      final kind = w[sb];
      if (kind == NvLottieFormatPolicy.lottieShapePath) {
        _emitPathKfs(w, h, w[sb + 8], w[sb + 9], frame, xf);
      } else if (kind == NvLottieFormatPolicy.lottieShapeRect) {
        _evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        final px = _tmpTrack[0], py = _tmpTrack[1];
        _evalTrack(w, h, w[sb + 2], frame, 0.0, 0.0, 0.0);
        final sx = _tmpTrack[0], sy = _tmpTrack[1];
        lottieEmitRect(px, py, sx, sy, _eval1d(w, h, w[sb + 3], frame, 0.0), w[sb + 10] == 3, xf, _geoCmds);
      } else if (kind == NvLottieFormatPolicy.lottieShapeEllipse) {
        _evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        final px = _tmpTrack[0], py = _tmpTrack[1];
        _evalTrack(w, h, w[sb + 2], frame, 0.0, 0.0, 0.0);
        final ccw = w[sb + 10] == 3;
        lottieEmitEllipse(px, py, _tmpTrack[0], _tmpTrack[1], ccw, xf, _geoCmds);
      } else if (kind == NvLottieFormatPolicy.lottieShapePolystar) {
        _evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        final px = _tmpTrack[0], py = _tmpTrack[1];
        lottieEmitPolystar(w[sb + 10] != 2, px, py,
          _eval1d(w, h, w[sb + 2], frame, 5.0), _eval1d(w, h, w[sb + 3], frame, 0.0),
          _eval1d(w, h, w[sb + 4], frame, 25.0), _eval1d(w, h, w[sb + 5], frame, 50.0),
          _eval1d(w, h, w[sb + 6], frame, 0.0), _eval1d(w, h, w[sb + 7], frame, 0.0), xf, _geoCmds);
      }
    }
    final geoEnd = _geoCmds.count;

    for (var pos = listEnd - 1; pos >= listBase; pos--) {
      final idx = _childIndices[pos];
      final sb = h.offShapes + idx * NvLottieFormatPolicy.lottieShapeWords;
      if ((w[sb + 11] & 1) != 0) continue;
      final kind = w[sb];
      if (kind == NvLottieFormatPolicy.lottieShapeGroupStart) {
        _evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        final ax = _tmpTrack[0], ay = _tmpTrack[1];
        _evalTrack(w, h, w[sb + 2], frame, 0.0, 0.0, 0.0);
        final px = _tmpTrack[0], py = _tmpTrack[1];
        _evalTrack(w, h, w[sb + 3], frame, 100.0, 100.0, 0.0);
        final sx = _tmpTrack[0], sy = _tmpTrack[1];
        final rot = _eval1d(w, h, w[sb + 4], frame, 0.0);
        final gop = (_eval1d(w, h, w[sb + 5], frame, 100.0) * 0.01).clamp(0.0, 1.0);
        final childOp = opacity * gop;
        if (childOp > 1e-4) {
          final childXf = Float32List(6);
          lottieBuildMatrix(ax, ay, px, py, sx, sy, rot, _tmpMat);
          lottieMulMatrix(xf, _tmpMat, childXf);
          _evalShapeScope(w, h, idx + 1, idx + 1 + w[sb + 8], frame, childXf, childOp, hasTrim, trimS, trimE, trimO, trimInd, depth + 1);
        }
      } else if (kind == NvLottieFormatPolicy.lottieShapeFill && geoEnd > geoStart) {
        _evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        final r = (_tmpTrack[0].clamp(0.0, 1.0) * 255.0).round();
        final g = (_tmpTrack[1].clamp(0.0, 1.0) * 255.0).round();
        final b = (_tmpTrack[2].clamp(0.0, 1.0) * 255.0).round();
        final fo = (_eval1d(w, h, w[sb + 2], frame, 100.0) * 0.01).clamp(0.0, 1.0);
        final a = (opacity * fo * 255.0).round().clamp(0, 255);
        if (a > 0) {
          _emitPaint(geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd, false,
            (a << 24) | (r << 16) | (g << 8) | b, w[sb + 10] == 2, 0.0, 1, 1, 4.0);
        }
      } else if (kind == NvLottieFormatPolicy.lottieShapeStroke && geoEnd > geoStart) {
        _evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        final r = (_tmpTrack[0].clamp(0.0, 1.0) * 255.0).round();
        final g = (_tmpTrack[1].clamp(0.0, 1.0) * 255.0).round();
        final b = (_tmpTrack[2].clamp(0.0, 1.0) * 255.0).round();
        final so = (_eval1d(w, h, w[sb + 2], frame, 100.0) * 0.01).clamp(0.0, 1.0);
        final sw = math.max(_eval1d(w, h, w[sb + 3], frame, 1.0), 0.0) * lottieApproxScale(xf);
        final a = (opacity * so * 255.0).round().clamp(0, 255);
        if (a > 0 && sw > 1e-4) {
          final aux2 = w[sb + 10];
          _emitPaint(geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd, true,
            (a << 24) | (r << 16) | (g << 8) | b, false, sw, aux2 & 0xF, (aux2 >>> 4) & 0xF, math.max((aux2 >>> 8) * 0.1, 1.0));
        }
      }
    }
    _childLen = listBase;
    _geoCmds.truncate(geoStart);
  }

  void _emitPaint(int gs, int ge, bool hasTrim, double ts, double te, double to, bool ind,
      bool isStroke, int argb, bool eo, double sw, int cap, int join, double ml) {
    final cs = pathCmds.count;
    if (hasTrim) {
      _trimScratch.apply(_geoCmds, gs, ge, ts, te, to, ind, _trimmedCmds);
      pathCmds.appendSlice(_trimmedCmds, 0, _trimmedCmds.count);
    } else {
      pathCmds.appendSlice(_geoCmds, gs, ge);
    }
    if (pathCmds.count > cs) {
      _pushCmd(cs, pathCmds.count, isStroke, argb, eo, sw, cap, join, ml);
    }
  }

  void _readV(Uint32List w, LottieHeader h, int fo, int i, Float32List out6) {
    final b = h.offFloats + fo + i * 6;
    for (var c = 0; c < 6; c++) { out6[c] = LottieHeader.bitsToF32(w[b + c]); }
  }

  void _emitBezierSeg(Float32List a, Float32List b, Float32List xf) {
    final straight = a[4].abs() < 1e-5 && a[5].abs() < 1e-5 && b[2].abs() < 1e-5 && b[3].abs() < 1e-5;
    if (straight) {
      _geoCmds.lineTo(xf[0] * b[0] + xf[2] * b[1] + xf[4], xf[1] * b[0] + xf[3] * b[1] + xf[5]);
    } else {
      final x1 = a[0] + a[4], y1 = a[1] + a[5], x2 = b[0] + b[2], y2 = b[1] + b[3];
      _geoCmds.cubicTo(
        xf[0] * x1 + xf[2] * y1 + xf[4], xf[1] * x1 + xf[3] * y1 + xf[5],
        xf[0] * x2 + xf[2] * y2 + xf[4], xf[1] * x2 + xf[3] * y2 + xf[5],
        xf[0] * b[0] + xf[2] * b[1] + xf[4], xf[1] * b[0] + xf[3] * b[1] + xf[5],
      );
    }
  }

  void _emitSinglePk(Uint32List w, LottieHeader h, int pkIdx, Float32List xf) {
    final pb = h.offPathKfs + pkIdx * NvLottieFormatPolicy.lottiePathKfWords;
    final n = w[pb + 1];
    if (n <= 0) return;
    final fo = w[pb + 2];
    final closed = (w[pb + 7] & 2) != 0;
    _readV(w, h, fo, 0, _tmpVf);
    _geoCmds.moveTo(xf[0] * _tmpVf[0] + xf[2] * _tmpVf[1] + xf[4], xf[1] * _tmpVf[0] + xf[3] * _tmpVf[1] + xf[5]);
    final segs = closed ? n : (n - 1);
    for (var i = 0; i < segs; i++) {
      _readV(w, h, fo, i, _tmpV0);
      _readV(w, h, fo, (i + 1) % n, _tmpV1);
      _emitBezierSeg(_tmpV0, _tmpV1, xf);
    }
    if (closed) _geoCmds.close();
  }

  void _emitPathKfs(Uint32List w, LottieHeader h, int firstPk, int cntPk, double frame, Float32List xf) {
    if (cntPk <= 0 || firstPk + cntPk > h.pathKfCount) return;
    if (cntPk == 1) { _emitSinglePk(w, h, firstPk, xf); return; }
    if (frame <= LottieHeader.bitsToF32(w[h.offPathKfs + firstPk * NvLottieFormatPolicy.lottiePathKfWords])) {
      _emitSinglePk(w, h, firstPk, xf); return;
    }
    final lastIdx = firstPk + cntPk - 1;
    if (frame >= LottieHeader.bitsToF32(w[h.offPathKfs + lastIdx * NvLottieFormatPolicy.lottiePathKfWords])) {
      _emitSinglePk(w, h, lastIdx, xf); return;
    }
    var lo = 0, hi = cntPk - 1;
    while (lo + 1 < hi) {
      final mid = (lo + hi) >>> 1;
      if (LottieHeader.bitsToF32(w[h.offPathKfs + (firstPk + mid) * NvLottieFormatPolicy.lottiePathKfWords]) <= frame) { lo = mid; }
      else { hi = mid; }
    }
    final idx0 = firstPk + lo, idx1 = idx0 + 1;
    final p0b = h.offPathKfs + idx0 * NvLottieFormatPolicy.lottiePathKfWords;
    final p1b = h.offPathKfs + idx1 * NvLottieFormatPolicy.lottiePathKfWords;
    final n0 = w[p0b + 1], n1 = w[p1b + 1];
    final ta = LottieHeader.bitsToF32(w[p0b]), tb = LottieHeader.bitsToF32(w[p1b]);
    if ((w[p0b + 7] & 1) != 0 || n0 <= 0 || n0 != n1 || (tb - ta).abs() <= 1e-6) {
      _emitSinglePk(w, h, idx0, xf); return;
    }
    final u = ((frame - ta) / (tb - ta)).clamp(0.0, 1.0);
    final e = lottieSolveEasing(u,
      LottieHeader.bitsToF32(w[p0b + 3]), LottieHeader.bitsToF32(w[p0b + 4]),
      LottieHeader.bitsToF32(w[p0b + 5]), LottieHeader.bitsToF32(w[p0b + 6]));
    final fo0 = w[p0b + 2], fo1 = w[p1b + 2];
    final closed = (w[p0b + 7] & 2) != 0;
    void lerpV(int i, Float32List out6) {
      final b0 = h.offFloats + fo0 + i * 6;
      final b1 = h.offFloats + fo1 + i * 6;
      for (var c = 0; c < 6; c++) {
        final a = LottieHeader.bitsToF32(w[b0 + c]);
        final b = LottieHeader.bitsToF32(w[b1 + c]);
        out6[c] = a + (b - a) * e;
      }
    }
    lerpV(0, _tmpVf);
    _geoCmds.moveTo(xf[0] * _tmpVf[0] + xf[2] * _tmpVf[1] + xf[4], xf[1] * _tmpVf[0] + xf[3] * _tmpVf[1] + xf[5]);
    final segs = closed ? n0 : (n0 - 1);
    for (var i = 0; i < segs; i++) {
      lerpV(i, _tmpV0);
      lerpV((i + 1) % n0, _tmpV1);
      _emitBezierSeg(_tmpV0, _tmpV1, xf);
    }
    if (closed) _geoCmds.close();
  }
}
