import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show Key64;

import 'geometry.dart';
import 'nv_lottie_format_policy.generated.dart';
import 'props.dart';

part 'evaluator_tracks.dart';

/// Evaluated draw operations stored by index in [LottieEvaluator.cmdKind].
enum LottieDrawOp {
  solidFill,
  solidStroke,
  gradFill,
  gradStroke,
  matteBegin,
  matteMask,
  matteEnd,
}

/// Typed-data per-frame evaluator over validated flat `NVLT` v2 `nv.res.lottie` word slabs.
final class LottieEvaluator {
  static final Key64 _keyColorPrimary = Key64.of('color.primary');
  static const int _initialCmdCapacity = 64;

  int cmdCount = 0;
  Int32List cmdStart = Int32List(_initialCmdCapacity);
  Int32List cmdEnd = Int32List(_initialCmdCapacity);
  Uint8List cmdKind = Uint8List(_initialCmdCapacity);
  Uint32List cmdArgb = Uint32List(_initialCmdCapacity);
  Uint8List cmdEvenOdd = Uint8List(_initialCmdCapacity);
  Float32List cmdStrokeWidth = Float32List(_initialCmdCapacity);
  Uint8List cmdCap = Uint8List(_initialCmdCapacity);
  Uint8List cmdJoin = Uint8List(_initialCmdCapacity);
  Float32List cmdMiter = Float32List(_initialCmdCapacity);
  Int32List cmdDashStart = Int32List(_initialCmdCapacity);
  Int32List cmdDashEnd = Int32List(_initialCmdCapacity);
  Float32List cmdDashOffset = Float32List(_initialCmdCapacity);
  Uint8List cmdGradKind = Uint8List(_initialCmdCapacity);
  Float32List cmdGradPts = Float32List(_initialCmdCapacity * 6);
  Int32List cmdStopStart = Int32List(_initialCmdCapacity);
  Int32List cmdStopEnd = Int32List(_initialCmdCapacity);
  Uint8List cmdMatteInverted = Uint8List(_initialCmdCapacity);

  /// Returns the typed [LottieDrawOp] for command [index].
  LottieDrawOp cmdOp(int index) => LottieDrawOp.values[cmdKind[index]];

  int gradStopCount = 0;
  Float32List gradStopOffset = Float32List(64);
  Uint32List gradStopArgb = Uint32List(64);

  int dashCount = 0;
  Float32List dashFloats = Float32List(64);

  final LottiePathBuf pathCmds = LottiePathBuf();
  final LottiePathBuf _geoCmds = LottiePathBuf();
  final LottiePathBuf _trimmedCmds = LottiePathBuf();
  final LottieTrimScratch _trimScratch = LottieTrimScratch();
  Int32List _childIndices = Int32List(64);
  int _childLen = 0;
  final Int32List _parentChain = Int32List(NvLottieFormatPolicy.lottieMaxParentDepth + 1);
  final Float32List _tmpTrack = Float32List(4);
  final Float32List _tmpSlot = Float32List(4);
  final Float32List _tmpMat = Float32List(6);
  final Float32List _tmpV0 = Float32List(6);
  final Float32List _tmpV1 = Float32List(6);
  final Float32List _tmpVf = Float32List(6);
  final Float32List _tmpGradPts = Float32List(6);
  final Float32List _rootXf = Float32List(6);
  final List<Float32List> _layerXfPool = List<Float32List>.generate(
    NvLottieFormatPolicy.lottieMaxPrecompDepth + NvLottieFormatPolicy.lottieMaxMatteDepth + 4,
    (_) => Float32List(6),
    growable: false,
  );
  final List<Float32List> _groupXfPool = List<Float32List>.generate(
    NvLottieFormatPolicy.lottieMaxGroupDepth + 2,
    (_) => Float32List(6),
    growable: false,
  );

  LottieSlotOverridesView? _activeSlots;
  int? _activePrimaryColor;
  int _tmpDashStart = 0;
  int _tmpDashEnd = 0;
  double _tmpDashOffset = 0.0;
  int _tmpStopStart = 0;
  int _tmpStopEnd = 0;

  int _allocCmd() {
    if (cmdCount >= cmdStart.length) {
      final n = cmdStart.length * 2;
      cmdStart = Int32List(n)..setRange(0, cmdCount, cmdStart);
      cmdEnd = Int32List(n)..setRange(0, cmdCount, cmdEnd);
      cmdKind = Uint8List(n)..setRange(0, cmdCount, cmdKind);
      cmdArgb = Uint32List(n)..setRange(0, cmdCount, cmdArgb);
      cmdEvenOdd = Uint8List(n)..setRange(0, cmdCount, cmdEvenOdd);
      cmdStrokeWidth = Float32List(n)..setRange(0, cmdCount, cmdStrokeWidth);
      cmdCap = Uint8List(n)..setRange(0, cmdCount, cmdCap);
      cmdJoin = Uint8List(n)..setRange(0, cmdCount, cmdJoin);
      cmdMiter = Float32List(n)..setRange(0, cmdCount, cmdMiter);
      cmdDashStart = Int32List(n)..setRange(0, cmdCount, cmdDashStart);
      cmdDashEnd = Int32List(n)..setRange(0, cmdCount, cmdDashEnd);
      cmdDashOffset = Float32List(n)..setRange(0, cmdCount, cmdDashOffset);
      cmdGradKind = Uint8List(n)..setRange(0, cmdCount, cmdGradKind);
      cmdGradPts = Float32List(n * 6)..setRange(0, cmdCount * 6, cmdGradPts);
      cmdStopStart = Int32List(n)..setRange(0, cmdCount, cmdStopStart);
      cmdStopEnd = Int32List(n)..setRange(0, cmdCount, cmdStopEnd);
      cmdMatteInverted = Uint8List(n)..setRange(0, cmdCount, cmdMatteInverted);
    }
    return cmdCount++;
  }

  void _pushSolidCmd(int cs, int ce, LottieDrawOp op, int argb, bool eo, double sw, int cap, int join, double ml, int ds, int de, double doff) {
    final i = _allocCmd();
    cmdStart[i] = cs; cmdEnd[i] = ce; cmdKind[i] = op.index; cmdArgb[i] = argb;
    cmdEvenOdd[i] = eo ? 1 : 0; cmdStrokeWidth[i] = sw; cmdCap[i] = cap; cmdJoin[i] = join; cmdMiter[i] = ml;
    cmdDashStart[i] = ds; cmdDashEnd[i] = de; cmdDashOffset[i] = doff;
  }

  void _pushGradientCmd(int cs, int ce, LottieDrawOp op, int gradKind, int s0, int s1, bool eo, double sw, int cap, int join, double ml, int ds, int de, double doff) {
    final i = _allocCmd();
    cmdStart[i] = cs; cmdEnd[i] = ce; cmdKind[i] = op.index;
    cmdEvenOdd[i] = eo ? 1 : 0; cmdStrokeWidth[i] = sw; cmdCap[i] = cap; cmdJoin[i] = join; cmdMiter[i] = ml;
    cmdDashStart[i] = ds; cmdDashEnd[i] = de; cmdDashOffset[i] = doff;
    cmdGradKind[i] = gradKind; cmdStopStart[i] = s0; cmdStopEnd[i] = s1;
    final o = i * 6;
    for (var c = 0; c < 6; c++) { cmdGradPts[o + c] = _tmpGradPts[c]; }
  }

  void _pushMatteCmd(LottieDrawOp op, {bool inverted = false}) {
    final i = _allocCmd();
    cmdStart[i] = 0; cmdEnd[i] = 0; cmdKind[i] = op.index; cmdMatteInverted[i] = inverted ? 1 : 0;
  }

  void _pushGradStop(double offset, double r, double g, double b, double a, double opMul) {
    if (gradStopCount >= gradStopOffset.length) {
      final n = gradStopOffset.length * 2;
      gradStopOffset = Float32List(n)..setRange(0, gradStopCount, gradStopOffset);
      gradStopArgb = Uint32List(n)..setRange(0, gradStopCount, gradStopArgb);
    }
    final i = gradStopCount++;
    gradStopOffset[i] = offset.clamp(0.0, 1.0);
    final rb = (r.clamp(0.0, 1.0) * 255.0).round();
    final gb = (g.clamp(0.0, 1.0) * 255.0).round();
    final bb = (b.clamp(0.0, 1.0) * 255.0).round();
    final ab = (a.clamp(0.0, 1.0) * opMul * 255.0).round().clamp(0, 255);
    gradStopArgb[i] = (ab << 24) | (rb << 16) | (gb << 8) | bb;
  }

  void _pushDash(double v) {
    if (dashCount >= dashFloats.length) {
      dashFloats = Float32List(dashFloats.length * 2)..setRange(0, dashCount, dashFloats);
    }
    dashFloats[dashCount++] = v;
  }

  void _pushChild(int idx) {
    if (_childLen >= _childIndices.length) {
      _childIndices = Int32List(_childIndices.length * 2)..setRange(0, _childLen, _childIndices);
    }
    _childIndices[_childLen++] = idx;
  }

  /// Evaluates [words]/[h] at [frame] with optional Lottie 2.0 [slots] overrides, fallback
  /// packed RGBA8888 [primaryColor] (`"color.primary"`), and RTL horizontal [mirrorX].
  void evaluateFrame(
    Uint32List words,
    LottieHeader h,
    double frame, {
    LottieSlotOverridesView? slots,
    int? primaryColor,
    bool mirrorX = false,
  }) {
    cmdCount = 0;
    gradStopCount = 0;
    dashCount = 0;
    pathCmds.clear();
    _geoCmds.clear();
    _childLen = 0;
    _activeSlots = slots;
    _activePrimaryColor = primaryColor;
    _rootXf[0] = mirrorX ? -1.0 : 1.0;
    _rootXf[1] = 0.0;
    _rootXf[2] = 0.0;
    _rootXf[3] = 1.0;
    _rootXf[4] = mirrorX ? h.width : 0.0;
    _rootXf[5] = 0.0;
    try {
      final safeF = frame.isFinite ? frame : 0.0;
      _evalComp(words, h, 0, safeF, _rootXf, 1.0, 0, 0);
    } finally {
      _activeSlots = null;
      _activePrimaryColor = null;
    }
  }

  void _evalComp(Uint32List w, LottieHeader h, int compIdx, double frame, Float32List parentXf, double parentOp, int precompDepth, int matteDepth) {
    if (precompDepth > NvLottieFormatPolicy.lottieMaxPrecompDepth || compIdx < 0 || compIdx >= h.compCount) return;
    final cb = h.offComps + compIdx * NvLottieFormatPolicy.lottieCompWords;
    final firstL = w[cb], cntL = w[cb + 1];
    final skipMask = NvLottieFormatPolicy.lottieLayerFlagHidden | NvLottieFormatPolicy.lottieLayerFlagMatteSource;
    for (var rev = cntL - 1; rev >= 0; rev--) {
      final li = firstL + rev;
      if (li < 0 || li >= h.layerCount) continue;
      final lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
      if ((w[lb + 15] & skipMask) != 0) continue;
      _evalLayerWithMatte(w, h, li, frame, parentXf, parentOp, precompDepth, matteDepth);
    }
  }

  void _evalLayerWithMatte(Uint32List w, LottieHeader h, int li, double frame, Float32List parentXf, double parentOp, int precompDepth, int matteDepth) {
    final lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
    final matteMode = w[lb + 16];
    final matteIdx = w[lb + 17];
    final validMatteMode = matteMode == NvLottieFormatPolicy.lottieMatteAlpha ||
        matteMode == NvLottieFormatPolicy.lottieMatteAlphaInverted ||
        matteMode == NvLottieFormatPolicy.lottieMatteLuma ||
        matteMode == NvLottieFormatPolicy.lottieMatteLumaInverted;
    final hasMatte = matteMode != NvLottieFormatPolicy.lottieMatteNone &&
        validMatteMode &&
        matteIdx != NvLottieFormatPolicy.lottieNoneIndex &&
        matteIdx < h.layerCount &&
        matteDepth < NvLottieFormatPolicy.lottieMaxMatteDepth;
    if (!hasMatte) {
      _evalLayerBody(w, h, li, frame, parentXf, parentOp, precompDepth, matteDepth);
      return;
    }
    final beginIdx = cmdCount;
    _pushMatteCmd(LottieDrawOp.matteBegin);
    final contentStart = cmdCount;
    _evalLayerBody(w, h, li, frame, parentXf, parentOp, precompDepth, matteDepth);
    if (cmdCount == contentStart) {
      cmdCount = beginIdx;
      return;
    }
    final inverted = matteMode == NvLottieFormatPolicy.lottieMatteAlphaInverted ||
        matteMode == NvLottieFormatPolicy.lottieMatteLumaInverted;
    _pushMatteCmd(LottieDrawOp.matteMask, inverted: inverted);
    final mlb = h.offLayers + matteIdx * NvLottieFormatPolicy.lottieLayerWords;
    if ((w[mlb + 15] & NvLottieFormatPolicy.lottieLayerFlagHidden) == 0) {
      _evalLayerWithMatte(w, h, matteIdx, frame, parentXf, 1.0, precompDepth, matteDepth + 1);
    }
    _pushMatteCmd(LottieDrawOp.matteEnd);
  }

  void _evalLayerBody(Uint32List w, LottieHeader h, int li, double frame, Float32List parentXf, double parentOp, int precompDepth, int matteDepth) {
    final lb = h.offLayers + li * NvLottieFormatPolicy.lottieLayerWords;
    final ip = LottieHeader.bitsToF32(w[lb + 2]), op = LottieHeader.bitsToF32(w[lb + 3]);
    if (frame < ip || frame >= op) {
      if (!(frame == op && (op - ip).abs() > 1e-4 && frame == h.outFrame)) return;
    }
    final layerXf = _layerXfPool[precompDepth + matteDepth];
    final layerOp = _resolveLayerXf(w, h, li, frame, parentXf, parentOp, layerXf);
    if (layerOp <= 1e-4) return;
    final kind = w[lb];
    if (kind == NvLottieFormatPolicy.lottieLayerNull) {
      return;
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
            _pushSolidCmd(cs, pathCmds.count, LottieDrawOp.solidFill, (a << 24) | (r << 16) | (g << 8) | b, false, 0.0, 1, 1, 4.0, 0, 0, 0.0);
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
      if (sr != 0.0) {
        _evalComp(w, h, childComp, (frame - st) / sr, layerXf, layerOp, precompDepth + 1, matteDepth);
      }
    }
  }

  void _evalShapeScope(Uint32List w, LottieHeader h, int startSi, int endSi, double frame, Float32List xf, double opacity, bool hasTrim, double trimS, double trimE, double trimO, bool trimInd, int depth) {
    if (depth > NvLottieFormatPolicy.lottieMaxGroupDepth || startSi < 0 || startSi >= endSi || endSi > h.shapeCount) return;
    final listBase = _childLen;
    var si = startSi;
    while (si < endSi) {
      final sb = h.offShapes + si * NvLottieFormatPolicy.lottieShapeWords;
      final kind = w[sb];
      final hidden = (w[sb + 11] & 1) != 0;
      if (kind == NvLottieFormatPolicy.lottieShapeGroupStart) {
        final childCount = w[sb + 8];
        if (childCount < 0 || childCount >= endSi - si - 1) break;
        final groupEndIdx = si + 1 + childCount;
        final eb = h.offShapes + groupEndIdx * NvLottieFormatPolicy.lottieShapeWords;
        if (w[eb] != NvLottieFormatPolicy.lottieShapeGroupEnd) break;
        _pushChild(si);
        si = groupEndIdx + 1;
      } else if (kind == NvLottieFormatPolicy.lottieShapeGroupEnd) {
        si++;
      } else {
        _pushChild(si);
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
        final reversed = w[sb + 10] == 3;
        lottieEmitRect(px, py, _tmpTrack[0], _tmpTrack[1], _eval1d(w, h, w[sb + 3], frame, 0.0), reversed, xf, _geoCmds);
      } else if (kind == NvLottieFormatPolicy.lottieShapeEllipse) {
        _evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0);
        final px = _tmpTrack[0], py = _tmpTrack[1];
        _evalTrack(w, h, w[sb + 2], frame, 0.0, 0.0, 0.0);
        final reversed = w[sb + 10] == 3;
        lottieEmitEllipse(px, py, _tmpTrack[0], _tmpTrack[1], reversed, xf, _geoCmds);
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
          final childXf = _groupXfPool[depth];
          lottieBuildMatrix(ax, ay, px, py, sx, sy, rot, _tmpMat);
          lottieMulMatrix(xf, _tmpMat, childXf);
          _evalShapeScope(w, h, idx + 1, idx + 1 + w[sb + 8], frame, childXf, childOp, hasTrim, trimS, trimE, trimO, trimInd, depth + 1);
        }
      } else if (kind == NvLottieFormatPolicy.lottieShapeFill && geoEnd > geoStart) {
        final hasAlpha = _evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0, 1.0);
        final r = (_tmpTrack[0].clamp(0.0, 1.0) * 255.0).round();
        final g = (_tmpTrack[1].clamp(0.0, 1.0) * 255.0).round();
        final b = (_tmpTrack[2].clamp(0.0, 1.0) * 255.0).round();
        final ca = hasAlpha ? _tmpTrack[3].clamp(0.0, 1.0) : 1.0;
        final fo = (_eval1d(w, h, w[sb + 2], frame, 100.0) * 0.01).clamp(0.0, 1.0);
        final a = (opacity * fo * ca * 255.0).round().clamp(0, 255);
        if (a > 0) {
          final cs = _appendPaintPath(geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd);
          if (pathCmds.count > cs) {
            final evenOdd = w[sb + 10] == 2;
            _pushSolidCmd(cs, pathCmds.count, LottieDrawOp.solidFill, (a << 24) | (r << 16) | (g << 8) | b, evenOdd, 0.0, 1, 1, 4.0, 0, 0, 0.0);
          }
        }
      } else if (kind == NvLottieFormatPolicy.lottieShapeStroke && geoEnd > geoStart) {
        final hasAlpha = _evalTrack(w, h, w[sb + 1], frame, 0.0, 0.0, 0.0, 1.0);
        final r = (_tmpTrack[0].clamp(0.0, 1.0) * 255.0).round();
        final g = (_tmpTrack[1].clamp(0.0, 1.0) * 255.0).round();
        final b = (_tmpTrack[2].clamp(0.0, 1.0) * 255.0).round();
        final ca = hasAlpha ? _tmpTrack[3].clamp(0.0, 1.0) : 1.0;
        final so = (_eval1d(w, h, w[sb + 2], frame, 100.0) * 0.01).clamp(0.0, 1.0);
        final scale = lottieApproxScale(xf);
        final sw = math.max(_eval1d(w, h, w[sb + 3], frame, 1.0), 0.0) * scale;
        final a = (opacity * so * ca * 255.0).round().clamp(0, 255);
        if (a > 0 && sw > 1e-4) {
          _evalDashes(w, h, w[sb + 8], w[sb + 9], w[sb + 4], frame, scale);
          final aux2 = w[sb + 10];
          final cs = _appendPaintPath(geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd);
          if (pathCmds.count > cs) {
            _pushSolidCmd(cs, pathCmds.count, LottieDrawOp.solidStroke, (a << 24) | (r << 16) | (g << 8) | b, false, sw, aux2 & 0xF, (aux2 >>> 4) & 0xF, math.max((aux2 >>> 8) * 0.1, 1.0), _tmpDashStart, _tmpDashEnd, _tmpDashOffset);
          }
        }
      } else if (kind == NvLottieFormatPolicy.lottieShapeGradientFill && geoEnd > geoStart) {
        final go = (_eval1d(w, h, w[sb + 3], frame, 100.0) * 0.01).clamp(0.0, 1.0);
        final effOp = opacity * go;
        if (effOp > 1e-4) {
          final gradType = w[sb + 9];
          final isRadial = gradType == NvLottieFormatPolicy.lottieGradientRadial;
          final gk = isRadial ? NvLottieFormatPolicy.lottieGradientRadial : NvLottieFormatPolicy.lottieGradientLinear;
          _evalGradientGeom(w, h, isRadial, w[sb + 1], w[sb + 2], w[sb + 4], w[sb + 5], frame, xf);
          _evalGradientStops(w, h, w[sb + 8], frame, effOp);
          final cs = _appendPaintPath(geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd);
          if (pathCmds.count > cs) {
            final evenOdd = w[sb + 10] == 2;
            _pushGradientCmd(cs, pathCmds.count, LottieDrawOp.gradFill, gk, _tmpStopStart, _tmpStopEnd, evenOdd, 0.0, 1, 1, 4.0, 0, 0, 0.0);
          }
        }
      } else if (kind == NvLottieFormatPolicy.lottieShapeGradientStroke && geoEnd > geoStart) {
        final go = (_eval1d(w, h, w[sb + 3], frame, 100.0) * 0.01).clamp(0.0, 1.0);
        final scale = lottieApproxScale(xf);
        final sw = math.max(_eval1d(w, h, w[sb + 4], frame, 1.0), 0.0) * scale;
        final effOp = opacity * go;
        if (effOp > 1e-4 && sw > 1e-4) {
          final flags = w[sb + 11];
          final isRadial = (flags & 2) != 0;
          final gk = isRadial ? NvLottieFormatPolicy.lottieGradientRadial : NvLottieFormatPolicy.lottieGradientLinear;
          _evalGradientGeom(w, h, isRadial, w[sb + 1], w[sb + 2], w[sb + 6], w[sb + 7], frame, xf);
          _evalGradientStops(w, h, w[sb + 8], frame, effOp);
          _evalDashes(w, h, w[sb + 9], (flags >>> 8) & 0xFF, w[sb + 5], frame, scale);
          final aux2 = w[sb + 10];
          final cs = _appendPaintPath(geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd);
          if (pathCmds.count > cs) {
            _pushGradientCmd(cs, pathCmds.count, LottieDrawOp.gradStroke, gk, _tmpStopStart, _tmpStopEnd, false, sw, aux2 & 0xF, (aux2 >>> 4) & 0xF, math.max((aux2 >>> 8) * 0.1, 1.0), _tmpDashStart, _tmpDashEnd, _tmpDashOffset);
          }
        }
      }
    }
    _childLen = listBase;
    _geoCmds.truncate(geoStart);
  }

  int _appendPaintPath(int gs, int ge, bool hasTrim, double ts, double te, double to, bool ind) {
    final cs = pathCmds.count;
    if (hasTrim) {
      _trimScratch.apply(_geoCmds, gs, ge, ts, te, to, ind, _trimmedCmds);
      pathCmds.appendSlice(_trimmedCmds, 0, _trimmedCmds.count);
    } else {
      pathCmds.appendSlice(_geoCmds, gs, ge);
    }
    return cs;
  }
}
