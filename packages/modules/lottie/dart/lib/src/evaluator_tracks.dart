part of 'evaluator.dart';

extension _LottieEvalTracks on LottieEvaluator {
  bool _evalTrack(Uint32List w, LottieHeader h, int tid, double frame, double d0, double d1, double d2, [double d3 = 1.0]) {
    _tmpTrack[0] = d0;
    _tmpTrack[1] = d1;
    _tmpTrack[2] = d2;
    _tmpTrack[3] = d3;
    if (tid == NvLottieFormatPolicy.lottieNoneIndex || tid < 0 || tid >= h.trackCount) return false;
    var effTid = tid;
    final tb0 = h.offTracks + tid * NvLottieFormatPolicy.lottieTrackWords;
    final slotIdx = w[tb0 + 3];
    if (slotIdx != NvLottieFormatPolicy.lottieNoneIndex && slotIdx < h.slotCount) {
      final sb = h.offSlots + slotIdx * NvLottieFormatPolicy.lottieSlotWords;
      final keyLo = w[sb];
      final keyHi = w[sb + 1];
      final slotKind = w[sb + 2];
      if (_activeSlots != null) {
        final ovKind = _activeSlots!.lookupInto(keyLo, keyHi, _tmpSlot);
        if (ovKind >= 0) {
          final ovIsAlpha = ovKind == NvLottieFormatPolicy.lottieSlotColor ||
              ovKind == NvLottieFormatPolicy.lottieSlotVec4;
          final slotIsAlpha = slotKind == NvLottieFormatPolicy.lottieSlotColor ||
              slotKind == NvLottieFormatPolicy.lottieSlotVec4;
          if (ovKind == slotKind || (ovIsAlpha && slotIsAlpha)) {
            _tmpTrack[0] = _tmpSlot[0];
            _tmpTrack[1] = _tmpSlot[1];
            _tmpTrack[2] = _tmpSlot[2];
            _tmpTrack[3] = _tmpSlot[3];
            return ovIsAlpha;
          }
        }
      }
      final pc = _activePrimaryColor;
      if (pc != null &&
          slotKind == NvLottieFormatPolicy.lottieSlotColor &&
          keyLo == LottieEvaluator._keyColorPrimary.lo &&
          keyHi == LottieEvaluator._keyColorPrimary.hi) {
        _tmpTrack[0] = (pc & 0xFF) / 255.0;
        _tmpTrack[1] = ((pc >>> 8) & 0xFF) / 255.0;
        _tmpTrack[2] = ((pc >>> 16) & 0xFF) / 255.0;
        _tmpTrack[3] = ((pc >>> 24) & 0xFF) / 255.0;
        return true;
      }
      final defTid = w[sb + 3];
      if (defTid != NvLottieFormatPolicy.lottieNoneIndex && defTid < h.trackCount) {
        effTid = defTid;
      }
    }
    final tb = h.offTracks + effTid * NvLottieFormatPolicy.lottieTrackWords;
    final dims = math.min(w[tb], 4);
    final first = w[tb + 1];
    final kfc = w[tb + 2];
    if (kfc == 0) {
      for (var i = 0; i < dims; i++) {
        _tmpTrack[i] = LottieHeader.bitsToF32(w[h.offFloats + first + i]);
      }
      return dims >= 4;
    }
    final fkb = h.offKeyframes + first * NvLottieFormatPolicy.lottieKeyframeWords;
    if (frame <= LottieHeader.bitsToF32(w[fkb]) || kfc == 1) {
      final vo = w[fkb + 1];
      for (var i = 0; i < dims; i++) {
        _tmpTrack[i] = LottieHeader.bitsToF32(w[h.offFloats + vo + i]);
      }
      return dims >= 4;
    }
    final lkb = h.offKeyframes + (first + kfc - 1) * NvLottieFormatPolicy.lottieKeyframeWords;
    if (frame >= LottieHeader.bitsToF32(w[lkb])) {
      final vo = w[lkb + 1];
      for (var i = 0; i < dims; i++) {
        _tmpTrack[i] = LottieHeader.bitsToF32(w[h.offFloats + vo + i]);
      }
      return dims >= 4;
    }
    var lo = 0, hi = kfc - 1;
    while (lo + 1 < hi) {
      final mid = (lo + hi) >>> 1;
      if (LottieHeader.bitsToF32(w[h.offKeyframes + (first + mid) * NvLottieFormatPolicy.lottieKeyframeWords]) <= frame) {
        lo = mid;
      } else {
        hi = mid;
      }
    }
    final k0 = h.offKeyframes + (first + lo) * NvLottieFormatPolicy.lottieKeyframeWords;
    final k1 = h.offKeyframes + (first + lo + 1) * NvLottieFormatPolicy.lottieKeyframeWords;
    final ta = LottieHeader.bitsToF32(w[k0]), tbT = LottieHeader.bitsToF32(w[k1]);
    final vo0 = w[k0 + 1], vo1 = w[k1 + 1];
    if ((w[k0 + 6] & 1) != 0 || (tbT - ta).abs() <= 1e-6) {
      for (var i = 0; i < dims; i++) {
        _tmpTrack[i] = LottieHeader.bitsToF32(w[h.offFloats + vo0 + i]);
      }
      return dims >= 4;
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
    return dims >= 4;
  }

  double _eval1d(Uint32List w, LottieHeader h, int tid, double frame, double def) {
    _evalTrack(w, h, tid, frame, def, 0.0, 0.0);
    return _tmpTrack[0];
  }

  void _evalGradientGeom(Uint32List w, LottieHeader h, bool isRadial, int startTid, int endTid, int hlLenTid, int hlAngleTid, double frame, Float32List xf) {
    _evalTrack(w, h, startTid, frame, 0.0, 0.0, 0.0);
    final sx = _tmpTrack[0], sy = _tmpTrack[1];
    _evalTrack(w, h, endTid, frame, 100.0, 0.0, 0.0);
    final ex = _tmpTrack[0], ey = _tmpTrack[1];
    var fx = sx, fy = sy;
    if (isRadial && hlLenTid != NvLottieFormatPolicy.lottieNoneIndex) {
      final dx = ex - sx, dy = ey - sy;
      final radius = math.sqrt(dx * dx + dy * dy);
      final hlPct = _eval1d(w, h, hlLenTid, frame, 0.0).clamp(-99.0, 99.0) * 0.01;
      if (radius > 1e-5 && hlPct.abs() > 1e-5) {
        final haRad = _eval1d(w, h, hlAngleTid, frame, 0.0) * (math.pi / 180.0);
        final ang = math.atan2(dy, dx) + haRad;
        fx = sx + math.cos(ang) * radius * hlPct;
        fy = sy + math.sin(ang) * radius * hlPct;
      }
    }
    final tsx = xf[0] * sx + xf[2] * sy + xf[4];
    final tsy = xf[1] * sx + xf[3] * sy + xf[5];
    final tex = xf[0] * ex + xf[2] * ey + xf[4];
    final tey = xf[1] * ex + xf[3] * ey + xf[5];
    var tfx = xf[0] * fx + xf[2] * fy + xf[4];
    var tfy = xf[1] * fx + xf[3] * fy + xf[5];
    if (isRadial) {
      final rad = math.sqrt((tex - tsx) * (tex - tsx) + (tey - tsy) * (tey - tsy));
      final fdx = tfx - tsx;
      final fdy = tfy - tsy;
      final fDist = math.sqrt(fdx * fdx + fdy * fdy);
      final maxF = rad * 0.99;
      if (fDist > maxF) {
        if (fDist > 1e-6 && maxF > 0.0) {
          final s = maxF / fDist;
          tfx = tsx + fdx * s;
          tfy = tsy + fdy * s;
        } else {
          tfx = tsx;
          tfy = tsy;
        }
      }
    }
    _tmpGradPts[0] = tsx;
    _tmpGradPts[1] = tsy;
    _tmpGradPts[2] = tex;
    _tmpGradPts[3] = tey;
    _tmpGradPts[4] = tfx;
    _tmpGradPts[5] = tfy;
  }

  void _evalGradientStops(Uint32List w, LottieHeader h, int gradIdx, double frame, double opMul) {
    _tmpStopStart = gradStopCount;
    if (gradIdx < 0 || gradIdx >= h.gradientCount) {
      _tmpStopEnd = gradStopCount;
      return;
    }
    final gb = h.offGradients + gradIdx * NvLottieFormatPolicy.lottieGradientWords;
    final sc = math.min(w[gb], NvLottieFormatPolicy.lottieMaxGradientStops);
    final first = w[gb + 1], kfc = w[gb + 2];

    void emitAt(int foff) {
      for (var i = 0; i < sc; i++) {
        final b = h.offFloats + foff + i * 5;
        _pushGradStop(
          LottieHeader.bitsToF32(w[b]),
          LottieHeader.bitsToF32(w[b + 1]),
          LottieHeader.bitsToF32(w[b + 2]),
          LottieHeader.bitsToF32(w[b + 3]),
          LottieHeader.bitsToF32(w[b + 4]),
          opMul,
        );
      }
    }

    if (kfc == 0) { emitAt(first); _tmpStopEnd = gradStopCount; return; }
    final fkb = h.offKeyframes + first * NvLottieFormatPolicy.lottieKeyframeWords;
    if (frame <= LottieHeader.bitsToF32(w[fkb]) || kfc == 1) { emitAt(w[fkb + 1]); _tmpStopEnd = gradStopCount; return; }
    final lkb = h.offKeyframes + (first + kfc - 1) * NvLottieFormatPolicy.lottieKeyframeWords;
    if (frame >= LottieHeader.bitsToF32(w[lkb])) { emitAt(w[lkb + 1]); _tmpStopEnd = gradStopCount; return; }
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
    if ((w[k0 + 6] & 1) != 0 || (tbT - ta).abs() <= 1e-6) { emitAt(vo0); _tmpStopEnd = gradStopCount; return; }
    final u = ((frame - ta) / (tbT - ta)).clamp(0.0, 1.0);
    final e = lottieSolveEasing(u,
      LottieHeader.bitsToF32(w[k0 + 2]), LottieHeader.bitsToF32(w[k0 + 3]),
      LottieHeader.bitsToF32(w[k0 + 4]), LottieHeader.bitsToF32(w[k0 + 5]));
    for (var i = 0; i < sc; i++) {
      final b0 = h.offFloats + vo0 + i * 5;
      final b1 = h.offFloats + vo1 + i * 5;
      double lerpC(int c) {
        final a = LottieHeader.bitsToF32(w[b0 + c]);
        final b = LottieHeader.bitsToF32(w[b1 + c]);
        return a + (b - a) * e;
      }
      _pushGradStop(lerpC(0), lerpC(1), lerpC(2), lerpC(3), lerpC(4), opMul);
    }
    _tmpStopEnd = gradStopCount;
  }

  void _evalDashes(Uint32List w, LottieHeader h, int firstDash, int count, int offsetTid, double frame, double scale) {
    final clampedCount = math.min(count, NvLottieFormatPolicy.lottieMaxDashItems);
    if (clampedCount <= 0 || firstDash < 0 || firstDash + clampedCount > h.dashCount) {
      _tmpDashStart = 0; _tmpDashEnd = 0; _tmpDashOffset = 0.0;
      return;
    }
    final start = dashCount;
    var sum = 0.0;
    for (var i = 0; i < clampedCount; i++) {
      final db = h.offDashes + (firstDash + i) * NvLottieFormatPolicy.lottieDashWords;
      final dKind = w[db];
      if (dKind != NvLottieFormatPolicy.lottieDashLength &&
          dKind != NvLottieFormatPolicy.lottieDashGap) {
        continue;
      }
      final v = math.max(_eval1d(w, h, w[db + 1], frame, 0.0) * scale, 0.0);
      sum += v;
      _pushDash(v);
    }
    if (sum <= 1e-4) {
      dashCount = start; _tmpDashStart = 0; _tmpDashEnd = 0; _tmpDashOffset = 0.0;
      return;
    }
    final rawLen = dashCount - start;
    if ((rawLen & 1) != 0) {
      for (var i = 0; i < rawLen; i++) { _pushDash(dashFloats[start + i]); }
    }
    _tmpDashStart = start;
    _tmpDashEnd = dashCount;
    _tmpDashOffset = _eval1d(w, h, offsetTid, frame, 0.0) * scale;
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
