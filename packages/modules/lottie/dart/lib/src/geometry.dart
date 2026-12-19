import 'dart:math' as math;
import 'dart:typed_data';

import 'nv_lottie_tables.generated.dart';
import 'props.dart';

const int lottieCmdMove = 0;
const int lottieCmdLine = 1;
const int lottieCmdCubic = 2;
const int lottieCmdClose = 3;
const double _kappa = 0.5522848;

/// Growable typed-data path command buffer (zero per-command object allocations).
final class LottiePathBuf {
  Uint8List kinds = Uint8List(256);
  Float32List coords = Float32List(256 * 6);
  int count = 0;

  void clear() => count = 0;
  void truncate(int n) => count = n;

  void _ensure(int need) {
    if (need <= kinds.length) return;
    var cap = kinds.length;
    while (cap < need) {
      cap *= 2;
    }
    final nk = Uint8List(cap)..setRange(0, count, kinds);
    final nc = Float32List(cap * 6)..setRange(0, count * 6, coords);
    kinds = nk;
    coords = nc;
  }

  void moveTo(double x, double y) {
    _ensure(count + 1);
    final i = count++;
    kinds[i] = lottieCmdMove;
    final o = i * 6;
    coords[o] = x;
    coords[o + 1] = y;
  }

  void lineTo(double x, double y) {
    _ensure(count + 1);
    final i = count++;
    kinds[i] = lottieCmdLine;
    final o = i * 6;
    coords[o] = x;
    coords[o + 1] = y;
  }

  void cubicTo(double x1, double y1, double x2, double y2, double x3, double y3) {
    _ensure(count + 1);
    final i = count++;
    kinds[i] = lottieCmdCubic;
    final o = i * 6;
    coords[o] = x1;
    coords[o + 1] = y1;
    coords[o + 2] = x2;
    coords[o + 3] = y2;
    coords[o + 4] = x3;
    coords[o + 5] = y3;
  }

  void close() {
    _ensure(count + 1);
    kinds[count++] = lottieCmdClose;
  }

  void appendSlice(LottiePathBuf src, int start, int end) {
    final n = end - start;
    if (n <= 0) return;
    _ensure(count + n);
    kinds.setRange(count, count + n, src.kinds, start);
    coords.setRange(count * 6, (count + n) * 6, src.coords, start * 6);
    count += n;
  }
}

void lottieComputeFit(double cw, double ch, double dw, double dh, int fit, Float32List out6) {
  if (!cw.isFinite || !ch.isFinite || !dw.isFinite || !dh.isFinite || cw <= 0.0 || ch <= 0.0 || dw <= 0.0 || dh <= 0.0) {
    out6[0] = 1.0; out6[1] = 0.0; out6[2] = 0.0; out6[3] = 1.0; out6[4] = 0.0; out6[5] = 0.0;
    return;
  }
  final rx = dw / cw;
  final ry = dh / ch;
  if (fit == NvLottieFit.fill) {
    out6[0] = rx; out6[1] = 0.0; out6[2] = 0.0; out6[3] = ry; out6[4] = 0.0; out6[5] = 0.0;
    return;
  }
  final s = fit == NvLottieFit.cover ? math.max(rx, ry) : math.min(rx, ry);
  out6[0] = s; out6[1] = 0.0; out6[2] = 0.0; out6[3] = s;
  out6[4] = (dw - cw * s) * 0.5;
  out6[5] = (dh - ch * s) * 0.5;
}

void lottieBuildMatrix(double ax, double ay, double px, double py, double sxPct, double syPct, double rotDeg, Float32List out6) {
  final sx = sxPct * 0.01;
  final sy = syPct * 0.01;
  final rad = rotDeg * (math.pi / 180.0);
  final s = math.sin(rad);
  final c = math.cos(rad);
  final ma = c * sx;
  final mb = s * sx;
  final mc = -s * sy;
  final md = c * sy;
  out6[0] = ma; out6[1] = mb; out6[2] = mc; out6[3] = md;
  out6[4] = px - (ma * ax + mc * ay);
  out6[5] = py - (mb * ax + md * ay);
}

void lottieMulMatrix(Float32List a, Float32List b, Float32List out6) {
  final r0 = a[0] * b[0] + a[2] * b[1];
  final r1 = a[1] * b[0] + a[3] * b[1];
  final r2 = a[0] * b[2] + a[2] * b[3];
  final r3 = a[1] * b[2] + a[3] * b[3];
  final r4 = a[0] * b[4] + a[2] * b[5] + a[4];
  final r5 = a[1] * b[4] + a[3] * b[5] + a[5];
  out6[0] = r0; out6[1] = r1; out6[2] = r2; out6[3] = r3; out6[4] = r4; out6[5] = r5;
}

double lottieApproxScale(Float32List m) =>
    0.5 * (math.sqrt(m[0] * m[0] + m[1] * m[1]) + math.sqrt(m[2] * m[2] + m[3] * m[3]));

double lottieSolveEasing(double u, double ox, double oy, double ix, double iy) {
  if (u <= 0.0) return 0.0;
  if (u >= 1.0) return 1.0;
  if ((ox - oy).abs() < 1e-5 && (ix - iy).abs() < 1e-5) return u;
  final x1 = ox.clamp(0.0, 1.0);
  final x2 = ix.clamp(0.0, 1.0);
  final ax = 3.0 * x1 - 3.0 * x2 + 1.0;
  final bx = 3.0 * x2 - 6.0 * x1;
  final cx = 3.0 * x1;
  var t = u;
  var lo = 0.0;
  var hi = 1.0;
  for (var it = 0; it < 8; it++) {
    final x = ((ax * t + bx) * t + cx) * t - u;
    if (x.abs() < 1e-5) break;
    if (x < 0.0) { lo = t; } else { hi = t; }
    final dx = (3.0 * ax * t + 2.0 * bx) * t + cx;
    if (dx.abs() > 1e-5) {
      final next = t - x / dx;
      if (next > lo && next < hi) { t = next; continue; }
    }
    t = 0.5 * (lo + hi);
  }
  final ay = 3.0 * oy - 3.0 * iy + 1.0;
  final by = 3.0 * iy - 6.0 * oy;
  final cy = 3.0 * oy;
  return ((ay * t + by) * t + cy) * t;
}

void _moveT(LottiePathBuf out, Float32List xf, double x, double y) =>
    out.moveTo(xf[0] * x + xf[2] * y + xf[4], xf[1] * x + xf[3] * y + xf[5]);

void _lineT(LottiePathBuf out, Float32List xf, double x, double y) =>
    out.lineTo(xf[0] * x + xf[2] * y + xf[4], xf[1] * x + xf[3] * y + xf[5]);

void _cubicT(LottiePathBuf out, Float32List xf, double x1, double y1, double x2, double y2, double x3, double y3) =>
    out.cubicTo(
      xf[0] * x1 + xf[2] * y1 + xf[4], xf[1] * x1 + xf[3] * y1 + xf[5],
      xf[0] * x2 + xf[2] * y2 + xf[4], xf[1] * x2 + xf[3] * y2 + xf[5],
      xf[0] * x3 + xf[2] * y3 + xf[4], xf[1] * x3 + xf[3] * y3 + xf[5],
    );

void lottieEmitRect(double cx, double cy, double w, double h, double radius, bool ccw, Float32List xf, LottiePathBuf out) {
  final hw = w.abs() * 0.5;
  final hh = h.abs() * 0.5;
  if (hw <= 1e-5 || hh <= 1e-5) return;
  final r = math.min(math.max(radius, 0.0), math.min(hw, hh));
  final l = cx - hw, ri = cx + hw, t = cy - hh, b = cy + hh;
  if (r <= 1e-4) {
    if (ccw) { _moveT(out, xf, ri, t); _lineT(out, xf, l, t); _lineT(out, xf, l, b); _lineT(out, xf, ri, b); }
    else { _moveT(out, xf, ri, t); _lineT(out, xf, ri, b); _lineT(out, xf, l, b); _lineT(out, xf, l, t); }
    out.close();
    return;
  }
  final k = r * (1.0 - _kappa);
  if (ccw) {
    _moveT(out, xf, ri - r, t); _lineT(out, xf, l + r, t);
    _cubicT(out, xf, l + k, t, l, t + k, l, t + r); _lineT(out, xf, l, b - r);
    _cubicT(out, xf, l, b - k, l + k, b, l + r, b); _lineT(out, xf, ri - r, b);
    _cubicT(out, xf, ri - k, b, ri, b - k, ri, b - r); _lineT(out, xf, ri, t + r);
    _cubicT(out, xf, ri, t + k, ri - k, t, ri - r, t);
  } else {
    _moveT(out, xf, ri, t + r); _lineT(out, xf, ri, b - r);
    _cubicT(out, xf, ri, b - k, ri - k, b, ri - r, b); _lineT(out, xf, l + r, b);
    _cubicT(out, xf, l + k, b, l, b - k, l, b - r); _lineT(out, xf, l, t + r);
    _cubicT(out, xf, l, t + k, l + k, t, l + r, t); _lineT(out, xf, ri - r, t);
    _cubicT(out, xf, ri - k, t, ri, t + k, ri, t + r);
  }
  out.close();
}

void lottieEmitEllipse(double cx, double cy, double w, double h, bool ccw, Float32List xf, LottiePathBuf out) {
  final rx = w.abs() * 0.5, ry = h.abs() * 0.5;
  if (rx <= 1e-5 || ry <= 1e-5) return;
  final kx = rx * _kappa, ky = ry * _kappa;
  _moveT(out, xf, cx, cy - ry);
  if (ccw) {
    _cubicT(out, xf, cx - kx, cy - ry, cx - rx, cy - ky, cx - rx, cy);
    _cubicT(out, xf, cx - rx, cy + ky, cx - kx, cy + ry, cx, cy + ry);
    _cubicT(out, xf, cx + kx, cy + ry, cx + rx, cy + ky, cx + rx, cy);
    _cubicT(out, xf, cx + rx, cy - ky, cx + kx, cy - ry, cx, cy - ry);
  } else {
    _cubicT(out, xf, cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy);
    _cubicT(out, xf, cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry);
    _cubicT(out, xf, cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy);
    _cubicT(out, xf, cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry);
  }
  out.close();
}

void lottieEmitPolystar(bool isStar, double cx, double cy, double points, double rotDeg, double ir, double orad, double isPct, double osPct, Float32List xf, LottiePathBuf out) {
  final n = points.floor().clamp(3, 128);
  final total = isStar ? n * 2 : n;
  final step = (math.pi * 2.0) / total;
  final base = (rotDeg - 90.0) * (math.pi / 180.0);
  final inner = math.max(ir, 0.0), outer = math.max(orad, 0.0);
  if (outer <= 1e-5 && inner <= 1e-5) return;
  final hasR = isPct.abs() > 1e-3 || osPct.abs() > 1e-3;
  var pa = base;
  var px = cx + math.cos(pa) * outer;
  var py = cy + math.sin(pa) * outer;
  var prd = (osPct * 0.01) * outer * 0.47829;
  _moveT(out, xf, px, py);
  for (var i = 1; i <= total; i++) {
    final idx = i % total;
    final na = base + idx * step;
    final isOut = !isStar || ((idx & 1) == 0);
    final rad = isOut ? outer : inner;
    final nrd = ((isOut ? osPct : isPct) * 0.01) * rad * 0.47829;
    final nx = cx + math.cos(na) * rad;
    final ny = cy + math.sin(na) * rad;
    if (hasR && (prd.abs() > 1e-4 || nrd.abs() > 1e-4)) {
      _cubicT(out, xf, px - math.sin(pa) * prd, py + math.cos(pa) * prd, nx + math.sin(na) * nrd, ny - math.cos(na) * nrd, nx, ny);
    } else {
      _lineT(out, xf, nx, ny);
    }
    px = nx; py = ny; pa = na; prd = nrd;
  }
  out.close();
}

/// Reusable typed-data trim path scratch buffers.
final class LottieTrimScratch {
  Float32List _segs = Float32List(256 * 9);
  Int32List _segSub = Int32List(256);
  int _segCount = 0;
  Int32List _subStart = Int32List(32);
  Int32List _subEnd = Int32List(32);
  Float32List _subLen = Float32List(32);
  int _subCount = 0;
  final Float32List _tmpL = Float32List(8);
  final Float32List _tmpR = Float32List(8);
  final Float32List _tmpM = Float32List(8);
  final Float32List _tmpD = Float32List(8);

  void _pushSeg(double p0x, double p0y, double p1x, double p1y, double p2x, double p2y, double p3x, double p3y, double len, int sub) {
    if (_segCount >= _segSub.length) {
      final cap = _segSub.length * 2;
      _segs = Float32List(cap * 9)..setRange(0, _segCount * 9, _segs);
      _segSub = Int32List(cap)..setRange(0, _segCount, _segSub);
    }
    final o = _segCount * 9;
    _segs[o] = p0x; _segs[o + 1] = p0y; _segs[o + 2] = p1x; _segs[o + 3] = p1y;
    _segs[o + 4] = p2x; _segs[o + 5] = p2y; _segs[o + 6] = p3x; _segs[o + 7] = p3y;
    _segs[o + 8] = len;
    _segSub[_segCount++] = sub;
  }

  void _pushSub(int s, int e, double len) {
    if (_subCount >= _subStart.length) {
      final cap = _subStart.length * 2;
      _subStart = Int32List(cap)..setRange(0, _subCount, _subStart);
      _subEnd = Int32List(cap)..setRange(0, _subCount, _subEnd);
      _subLen = Float32List(cap)..setRange(0, _subCount, _subLen);
    }
    _subStart[_subCount] = s;
    _subEnd[_subCount] = e;
    _subLen[_subCount++] = len;
  }

  static double _cubicLen(double p0x, double p0y, double p1x, double p1y, double p2x, double p2y, double p3x, double p3y) {
    var px = p0x, py = p0y, sum = 0.0;
    for (var i = 1; i <= 8; i++) {
      final t = i * 0.125, mt = 1.0 - t, mt2 = mt * mt, t2 = t * t;
      final a = mt2 * mt, b = 3.0 * mt2 * t, c = 3.0 * mt * t2, d = t2 * t;
      final cx = a * p0x + b * p1x + c * p2x + d * p3x;
      final cy = a * p0y + b * p1y + c * p2y + d * p3y;
      final dx = cx - px, dy = cy - py;
      sum += math.sqrt(dx * dx + dy * dy);
      px = cx; py = cy;
    }
    return sum;
  }

  static void _splitCubic(double p0x, double p0y, double p1x, double p1y, double p2x, double p2y, double p3x, double p3y, double t, Float32List l, Float32List r) {
    final q0x = p0x + (p1x - p0x) * t, q0y = p0y + (p1y - p0y) * t;
    final q1x = p1x + (p2x - p1x) * t, q1y = p1y + (p2y - p1y) * t;
    final q2x = p2x + (p3x - p2x) * t, q2y = p2y + (p3y - p2y) * t;
    final r0x = q0x + (q1x - q0x) * t, r0y = q0y + (q1y - q0y) * t;
    final r1x = q1x + (q2x - q1x) * t, r1y = q1y + (q2y - q1y) * t;
    final sx = r0x + (r1x - r0x) * t, sy = r0y + (r1y - r0y) * t;
    l[0] = p0x; l[1] = p0y; l[2] = q0x; l[3] = q0y; l[4] = r0x; l[5] = r0y; l[6] = sx; l[7] = sy;
    r[0] = sx; r[1] = sy; r[2] = r1x; r[3] = r1y; r[4] = q2x; r[5] = q2y; r[6] = p3x; r[7] = p3y;
  }

  void _emitRange(int s0, int s1, double rStart, double rEnd, LottiePathBuf out) {
    if (rEnd - rStart <= 1e-5) return;
    var acc = 0.0;
    var open = false;
    var lastSub = -1;
    for (var i = s0; i < s1; i++) {
      final o = i * 9;
      final len = _segs[o + 8];
      final ss = acc, se = acc + len;
      acc = se;
      if (len <= 1e-6 || se <= rStart || ss >= rEnd) {
        if (ss >= rEnd) break;
        open = false;
        continue;
      }
      final t0 = ((rStart - ss) / len).clamp(0.0, 1.0);
      final t1 = ((rEnd - ss) / len).clamp(0.0, 1.0);
      _splitCubic(_segs[o], _segs[o + 1], _segs[o + 2], _segs[o + 3], _segs[o + 4], _segs[o + 5], _segs[o + 6], _segs[o + 7], t0, _tmpL, _tmpR);
      final lt1 = (1.0 - t0).abs() > 1e-6 ? ((t1 - t0) / (1.0 - t0)).clamp(0.0, 1.0) : 1.0;
      _splitCubic(_tmpR[0], _tmpR[1], _tmpR[2], _tmpR[3], _tmpR[4], _tmpR[5], _tmpR[6], _tmpR[7], lt1, _tmpM, _tmpD);
      if (!open || lastSub != _segSub[i]) {
        out.moveTo(_tmpM[0], _tmpM[1]);
        open = true;
        lastSub = _segSub[i];
      }
      out.cubicTo(_tmpM[2], _tmpM[3], _tmpM[4], _tmpM[5], _tmpM[6], _tmpM[7]);
    }
  }

  void apply(LottiePathBuf input, int inStart, int inEnd, double startPct, double endPct, double offsetDeg, bool individual, LottiePathBuf out) {
    out.clear();
    final sRaw = startPct.clamp(0.0, 100.0) * 0.01;
    final eRaw = endPct.clamp(0.0, 100.0) * 0.01;
    final lo = math.min(sRaw, eRaw), hi = math.max(sRaw, eRaw);
    if (hi - lo <= 1e-5) return;
    if (hi - lo >= 1.0 - 1e-5) { out.appendSlice(input, inStart, inEnd); return; }

    final off = LottiePlayback.posMod(offsetDeg / 360.0, 1.0);
    final a = LottiePlayback.posMod(lo + off, 1.0);
    final b = LottiePlayback.posMod(hi + off, 1.0);
    _segCount = 0; _subCount = 0;
    var cx = 0.0, cy = 0.0, sx = 0.0, sy = 0.0, curSubLen = 0.0;
    var hasPen = false;
    var curSubIdx = 0, curSubStart = 0;

    for (var i = inStart; i < inEnd; i++) {
      final k = input.kinds[i];
      final o = i * 6;
      if (k == lottieCmdMove) {
        if (_segCount > curSubStart) { _pushSub(curSubStart, _segCount, curSubLen); curSubStart = _segCount; curSubLen = 0.0; curSubIdx++; }
        cx = sx = input.coords[o]; cy = sy = input.coords[o + 1]; hasPen = true;
      } else if (k == lottieCmdLine) {
        final nx = input.coords[o], ny = input.coords[o + 1];
        if (!hasPen) { cx = sx = nx; cy = sy = ny; hasPen = true; continue; }
        final dx = nx - cx, dy = ny - cy, len = math.sqrt(dx * dx + dy * dy);
        if (len > 1e-6) { _pushSeg(cx, cy, cx + dx / 3.0, cy + dy / 3.0, cx + dx * (2.0 / 3.0), cy + dy * (2.0 / 3.0), nx, ny, len, curSubIdx); curSubLen += len; }
        cx = nx; cy = ny;
      } else if (k == lottieCmdCubic) {
        final x1 = input.coords[o], y1 = input.coords[o + 1], x2 = input.coords[o + 2], y2 = input.coords[o + 3], x3 = input.coords[o + 4], y3 = input.coords[o + 5];
        if (!hasPen) { cx = sx = x3; cy = sy = y3; hasPen = true; continue; }
        final len = _cubicLen(cx, cy, x1, y1, x2, y2, x3, y3);
        if (len > 1e-6) { _pushSeg(cx, cy, x1, y1, x2, y2, x3, y3, len, curSubIdx); curSubLen += len; }
        cx = x3; cy = y3;
      } else if (k == lottieCmdClose) {
        if (hasPen) {
          final dx = sx - cx, dy = sy - cy, len = math.sqrt(dx * dx + dy * dy);
          if (len > 1e-6) { _pushSeg(cx, cy, cx + dx / 3.0, cy + dy / 3.0, cx + dx * (2.0 / 3.0), cy + dy * (2.0 / 3.0), sx, sy, len, curSubIdx); curSubLen += len; }
          cx = sx; cy = sy;
        }
        if (_segCount > curSubStart) { _pushSub(curSubStart, _segCount, curSubLen); curSubStart = _segCount; curSubLen = 0.0; curSubIdx++; }
        hasPen = false;
      }
    }
    if (_segCount > curSubStart) _pushSub(curSubStart, _segCount, curSubLen);
    if (_segCount == 0) return;

    if (!individual) {
      for (var i = 0; i < _subCount; i++) {
        final tl = _subLen[i];
        if (tl <= 1e-6) continue;
        if (a < b) { _emitRange(_subStart[i], _subEnd[i], a * tl, b * tl, out); }
        else { _emitRange(_subStart[i], _subEnd[i], a * tl, tl, out); _emitRange(_subStart[i], _subEnd[i], 0.0, b * tl, out); }
      }
    } else {
      var tl = 0.0;
      for (var i = 0; i < _subCount; i++) { tl += _subLen[i]; }
      if (tl <= 1e-6) return;
      if (a < b) { _emitRange(0, _segCount, a * tl, b * tl, out); }
      else { _emitRange(0, _segCount, a * tl, tl, out); _emitRange(0, _segCount, 0.0, b * tl, out); }
    }
  }
}
