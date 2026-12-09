/// Scroll fading-edge mask and viewport-multiple paging snap geometry helpers shared by Dart/Flutter hosts.
library;

import 'dart:math' as math;

import '../generated/nv_tables.generated.dart' show NvScrollAxes;

/// Single-axis scroll fading-edge extents `(startPx, endPx)`.
(double, double) nvComputeFadingEdgeExtents(double scrollOffset, double contentExtent, double viewportExtent, double length) {
  if (!scrollOffset.isFinite || !contentExtent.isFinite || !viewportExtent.isFinite || !length.isFinite ||
      viewportExtent <= 0.0 || length <= 0.0) {
    return (0.0, 0.0);
  }
  final maxScroll = contentExtent - viewportExtent;
  if (maxScroll <= 0.5) return (0.0, 0.0);
  final clamped = scrollOffset.clamp(0.0, maxScroll).toDouble();
  final cap = math.min(length, viewportExtent * 0.5);
  return (math.min(clamped, cap), math.min(maxScroll - clamped, cap));
}

/// Normalized 4-stop alpha mask `(positions, alphas)`, or `null` when inactive.
typedef NvFadingEdgeStops = ({List<double> positions, List<double> alphas});

NvFadingEdgeStops? nvFadingEdgeMaskStops(double startPx, double endPx, double viewportExtent) {
  if (!viewportExtent.isFinite || viewportExtent <= 0.0) return null;
  final s = startPx.isFinite && startPx > 0.0 ? (startPx / viewportExtent).clamp(0.0, 0.5).toDouble() : 0.0;
  final e = endPx.isFinite && endPx > 0.0 ? (endPx / viewportExtent).clamp(0.0, 0.5).toDouble() : 0.0;
  if (s <= 0.0 && e <= 0.0) return null;
  return (positions: <double>[0.0, s, 1.0 - e, 1.0], alphas: <double>[s > 0.0 ? 0.0 : 1.0, 1.0, 1.0, e > 0.0 ? 0.0 : 1.0]);
}

/// Resolves horizontal and vertical scroll fading-edge stop masks in one call.
({NvFadingEdgeStops? x, NvFadingEdgeStops? y}) nvResolveScrollFadingStops({
  required double scrollX,
  required double scrollY,
  required double contentW,
  required double contentH,
  required double viewportW,
  required double viewportH,
  required double fadingEdgeLength,
  required bool allowX,
  required bool allowY,
}) {
  if (!fadingEdgeLength.isFinite || fadingEdgeLength <= 0.0) return (x: null, y: null);
  NvFadingEdgeStops? sx, sy;
  if (allowX && viewportW > 0.0) {
    final (ls, rs) = nvComputeFadingEdgeExtents(scrollX, contentW, viewportW, fadingEdgeLength);
    sx = nvFadingEdgeMaskStops(ls, rs, viewportW);
  }
  if (allowY && viewportH > 0.0) {
    final (ts, bs) = nvComputeFadingEdgeExtents(scrollY, contentH, viewportH, fadingEdgeLength);
    sy = nvFadingEdgeMaskStops(ts, bs, viewportH);
  }
  return (x: sx, y: sy);
}

/// Nearest viewport-multiple paging snap offset along one axis, clamped to `[0, max(0, content - viewport)]`.
double nvPagingSnapAxis(double offset, double viewport, double content) {
  if (!offset.isFinite || !viewport.isFinite || !content.isFinite || !(viewport > 0.0)) {
    return offset.isFinite && offset > 0.0 ? offset : 0.0;
  }
  final maxScroll = math.max(0.0, content - viewport);
  if (maxScroll <= 0.5) return 0.0;
  final clamped = offset.clamp(0.0, maxScroll).toDouble();
  return ((clamped / viewport).roundToDouble() * viewport).clamp(0.0, maxScroll).toDouble();
}

/// Paging snap target `(x, y)` respecting [NvScrollAxes].
({double x, double y}) nvPagingSnapTarget({
  required int axes,
  required double x,
  required double y,
  required double viewportW,
  required double viewportH,
  required double contentW,
  required double contentH,
}) {
  final allowX = axes == NvScrollAxes.horizontal || axes == NvScrollAxes.both;
  final allowY = axes == NvScrollAxes.vertical || axes == NvScrollAxes.both;
  return (
    x: allowX ? nvPagingSnapAxis(x, viewportW, contentW) : (x.isFinite && x > 0.0 ? x : 0.0),
    y: allowY ? nvPagingSnapAxis(y, viewportH, contentH) : (y.isFinite && y > 0.0 ? y : 0.0),
  );
}
