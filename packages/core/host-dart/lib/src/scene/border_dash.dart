part of 'box_borders.dart';

const List<double> _gl5Nodes = <double>[0.04691008, 0.23076534, 0.5, 0.76923466, 0.95308992];
const List<double> _gl5Weights = <double>[0.11846344, 0.23931434, 0.28444444, 0.23931434, 0.11846344];

/// Custom visual dash geometry carried optionally in the trailing 3 words of `nv.res.box_borders`.
final class NvDashPattern {
  const NvDashPattern({
    required this.on,
    required this.off,
    this.cap = nvStrokeCapButt,
    this.align = nvDashAlignRaw,
  });

  final double on;
  final double off;
  final int cap;
  final int align;

  @override
  bool operator ==(Object other) =>
      other is NvDashPattern && on == other.on && off == other.off && cap == other.cap && align == other.align;

  @override
  int get hashCode => Object.hash(on, off, cap, align);
}

/// Path-level dash intervals and endcap resolved for a stroke thickness and contour perimeter.
final class NvResolvedDash {
  const NvResolvedDash({required this.on, required this.off, required this.cap});

  final double on;
  final double off;
  final int cap;

  @override
  bool operator ==(Object other) =>
      other is NvResolvedDash && on == other.on && off == other.off && cap == other.cap;

  @override
  int get hashCode => Object.hash(on, off, cap);
}

NvResolvedDash? _resolveDashPattern(
  int borderStyle,
  double strokeWidth,
  double perimeterPx,
  NvDashPattern? pattern,
) {
  if (!strokeWidth.isFinite || strokeWidth <= 0.0) return null;
  if (borderStyle != NvBorderStyle.dashed && borderStyle != NvBorderStyle.dotted) return null;
  double clean(double v) => v.isFinite && v > 0.0 ? v : 0.0;
  double vOn, vOff;
  final int cap, align;
  if (pattern != null) {
    vOn = clean(pattern.on);
    vOff = clean(pattern.off);
    cap = (pattern.cap >= 0 && pattern.cap <= nvStrokeCapMax) ? pattern.cap : nvStrokeCapButt;
    align = (pattern.align >= 0 && pattern.align <= nvDashAlignMax) ? pattern.align : nvDashAlignRaw;
  } else if (borderStyle == NvBorderStyle.dashed) {
    vOn = math.max(strokeWidth * 3.0, 3.0);
    vOff = math.max(strokeWidth * 2.0, 2.0);
    cap = nvStrokeCapButt;
    align = nvDashAlignRaw;
  } else {
    final step = math.max(strokeWidth * 2.0, 2.0);
    vOn = strokeWidth;
    vOff = math.max(step - strokeWidth, strokeWidth);
    cap = nvStrokeCapRound;
    align = nvDashAlignRaw;
  }
  if (vOff <= 0.0) return null;
  final rawPeriod = vOn + vOff;
  if (!rawPeriod.isFinite || rawPeriod <= 0.0) return null;

  if (align == nvDashAlignEven && perimeterPx.isFinite && perimeterPx > 0.0) {
    final count = math.max(1.0, (perimeterPx / rawPeriod).roundToDouble());
    if (count.isFinite && count > 0.0) {
      final targetPeriod = perimeterPx / count;
      if (targetPeriod.isFinite && targetPeriod > 0.0) {
        final scale = targetPeriod / rawPeriod;
        vOn *= scale;
        vOff *= scale;
      }
    }
  }
  final period = vOn + vOff;
  if (!period.isFinite || period <= 0.0) return null;
  final double on, off;
  if (cap == nvStrokeCapButt) {
    on = vOn;
    off = vOff;
  } else {
    on = math.max(vOn - strokeWidth, 0.0);
    off = math.max(period - on, 0.0);
  }
  if (!on.isFinite || !off.isFinite || off <= 0.0) return null;
  return NvResolvedDash(on: on, off: off, cap: cap);
}

double _rrectPerimeter(
  double w,
  double h,
  double r, {
  bool continuous = false,
  NvBoxShapeResolver? resolver,
}) {
  if (!w.isFinite || !h.isFinite || w <= 0.0 || h <= 0.0) return 0.0;
  final maxP = math.min(0.5 * w, 0.5 * h);
  final cr = (r.isFinite && r > 0.0) ? math.min(r, maxP) : 0.0;
  if (cr <= 0.0) return 2.0 * (w + h);
  final circ = 2.0 * (w + h) - (8.0 - 2.0 * math.pi) * cr;
  if (!continuous) return circ;
  var sx = 0.0, sy = 0.0, cx = 0.0, cy = 0.0, total = 0.0;
  var open = false;
  nvEmitContinuousRRect(
    0.0, 0.0, w, h, cr,
    resolver: resolver,
    moveTo: (x, y) { sx = cx = x; sy = cy = y; open = true; },
    lineTo: (x, y) {
      final dx = x - cx, dy = y - cy;
      total += math.sqrt(dx * dx + dy * dy);
      cx = x; cy = y;
    },
    cubicTo: (c1x, c1y, c2x, c2y, x, y) {
      total += _cubicArcLength(cx, cy, c1x, c1y, c2x, c2y, x, y);
      cx = x; cy = y;
    },
    close: () {
      if (open) {
        final dx = sx - cx, dy = sy - cy;
        total += math.sqrt(dx * dx + dy * dy);
        cx = sx; cy = sy; open = false;
      }
    },
  );
  return total > 0.0 ? total : circ;
}

double _cubicArcLength(
  double p0x, double p0y, double p1x, double p1y, double p2x, double p2y, double p3x, double p3y,
) {
  final ax = p1x - p0x, ay = p1y - p0y;
  final bx = p2x - p1x, by = p2y - p1y;
  final cx = p3x - p2x, cy = p3y - p2y;
  var sum = 0.0;
  for (var i = 0; i < 5; i++) {
    final t = _gl5Nodes[i], mt = 1.0 - t;
    final dx = 3.0 * mt * mt * ax + 6.0 * mt * t * bx + 3.0 * t * t * cx;
    final dy = 3.0 * mt * mt * ay + 6.0 * mt * t * by + 3.0 * t * t * cy;
    sum += _gl5Weights[i] * math.sqrt(dx * dx + dy * dy);
  }
  return sum;
}
