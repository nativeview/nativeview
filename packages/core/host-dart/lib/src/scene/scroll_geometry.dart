/// Scroll fading-edge mask and viewport-multiple paging snap geometry helpers shared by Dart/Flutter hosts.
library;

import 'dart:math' as math;

import '../generated/nv_abi_const.generated.dart'
    show
        nvBoxKindContents,
        nvBoxKindNone,
        nvLayoutDirRtl,
        nvScrollSnapProximityMaxPx,
        nvScrollSnapProximityRatioDen,
        nvScrollSnapProximityRatioNum;
import '../generated/nv_tables.generated.dart'
    show
        LayoutTable,
        NvScrollAxes,
        NvScrollSnapAlign,
        NvScrollSnapAxis,
        NvScrollSnapStop,
        NvScrollSnapStrictness,
        ScrollTable;
import 'reader.dart' show SceneReader;
import 'table_reader.dart' show TableReader;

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

/// One snap-eligible child span along a single axis (container-relative logical px).
typedef NvItemSnapSpan = ({double start, double extent, int align, int stop, int index});

/// Single-axis item-level scroll-snap parameters matching Rust `AxisSnapParams`.
final class NvItemSnapAxisParams {
  const NvItemSnapAxisParams({
    required this.currentOffset,
    required this.projectedOffset,
    required this.velocity,
    required this.viewport,
    required this.minOffset,
    required this.maxOffset,
    this.padStart = 0.0,
    this.padEnd = 0.0,
    this.strictness = NvScrollSnapStrictness.proximity,
    this.isRtl = false,
  });

  final double currentOffset;
  final double projectedOffset;
  final double velocity;
  final double viewport;
  final double minOffset;
  final double maxOffset;
  final double padStart;
  final double padEnd;
  final int strictness;
  final bool isRtl;
}

/// Resolved single-axis snap offset and 0-based snapped item index.
typedef NvItemSnapAxisResult = ({double offset, int itemIndex});

/// Resolved 2D scroll-snap landing target `(x, y)` and optional 1-based snapped item index (`0` = none).
typedef NvSceneScrollSnapResult = ({double x, double y, bool snappedX, bool snappedY, int itemIndexPlusOne});

/// Single-source proximity threshold derived from generated `nvScrollSnapProximity*` ABI constants.
double nvScrollSnapProximityThreshold(double snapportSize) {
  if (!snapportSize.isFinite || !(snapportSize > 0.0)) return 0.0;
  final ratio = nvScrollSnapProximityRatioNum / nvScrollSnapProximityRatioDen;
  return math.min(snapportSize * ratio, nvScrollSnapProximityMaxPx.toDouble());
}

/// Clamped target scroll offset for a single child span along one axis (matches Rust `item_snap_offset`).
double? nvItemSnapOffset({
  required double itemStart,
  required double itemExtent,
  required int align,
  required double viewport,
  required double minOffset,
  required double maxOffset,
  double padStart = 0.0,
  double padEnd = 0.0,
  bool isRtl = false,
}) {
  if (align == NvScrollSnapAlign.none ||
      !itemStart.isFinite ||
      !itemExtent.isFinite ||
      !viewport.isFinite ||
      !(viewport > 0.0) ||
      !minOffset.isFinite ||
      !maxOffset.isFinite) {
    return null;
  }
  final ps = padStart.isFinite ? padStart.clamp(0.0, viewport).toDouble() : 0.0;
  final pe = padEnd.isFinite ? padEnd.clamp(0.0, viewport - ps).toDouble() : 0.0;
  final snapportStart = ps;
  final snapportEnd = math.max(snapportStart, viewport - pe);
  final snapportSize = snapportEnd - snapportStart;
  var eff = align;
  if (isRtl) {
    if (eff == NvScrollSnapAlign.start) {
      eff = NvScrollSnapAlign.end;
    } else if (eff == NvScrollSnapAlign.end) {
      eff = NvScrollSnapAlign.start;
    }
  }
  final double raw;
  switch (eff) {
    case NvScrollSnapAlign.start:
      raw = itemStart - snapportStart;
    case NvScrollSnapAlign.center:
      raw = (itemStart + 0.5 * itemExtent) - (snapportStart + 0.5 * snapportSize);
    case NvScrollSnapAlign.end:
      raw = (itemStart + itemExtent) - snapportEnd;
    default:
      return null;
  }
  if (!raw.isFinite) return null;
  final lo = math.min(minOffset, maxOffset);
  final hi = math.max(minOffset, maxOffset);
  return raw.clamp(lo, hi).toDouble();
}

/// Single-pass item-level snap target solver matching Rust `resolve_axis_snap_iter`.
NvItemSnapAxisResult? nvResolveItemSnapAxis(
  NvItemSnapAxisParams p,
  void Function(void Function(NvItemSnapSpan) emit) forEachItem,
) {
  const snapEps = 0.5;
  const tieEps = 1e-4;
  if (!p.viewport.isFinite || !(p.viewport > 0.0) || !p.minOffset.isFinite || !p.maxOffset.isFinite) {
    return null;
  }
  final lo = math.min(p.minOffset, p.maxOffset);
  final hi = math.max(p.minOffset, p.maxOffset);
  final origin = p.currentOffset.isFinite ? p.currentOffset.clamp(lo, hi).toDouble() : lo;
  final projected = p.projectedOffset.isFinite ? p.projectedOffset.clamp(lo, hi).toDouble() : origin;
  final ps = p.padStart.isFinite ? p.padStart.clamp(0.0, p.viewport).toDouble() : 0.0;
  final pe = p.padEnd.isFinite ? p.padEnd.clamp(0.0, p.viewport - ps).toDouble() : 0.0;
  final snapportSize = math.max(0.0, p.viewport - ps - pe);
  final movingForward = projected > origin + snapEps;
  final movingBackward = projected < origin - snapEps;

  double? bestDist;
  NvItemSnapAxisResult? best;
  NvItemSnapAxisResult? barrier;

  forEachItem((item) {
    final target = nvItemSnapOffset(
      itemStart: item.start,
      itemExtent: item.extent,
      align: item.align,
      viewport: p.viewport,
      minOffset: lo,
      maxOffset: hi,
      padStart: ps,
      padEnd: pe,
      isRtl: p.isRtl,
    );
    if (target == null) return;
    final dist = (target - projected).abs();
    if (best == null ||
        dist + tieEps < bestDist! ||
        ((dist - bestDist!).abs() <= tieEps && item.index < best!.itemIndex)) {
      bestDist = dist;
      best = (offset: target, itemIndex: item.index);
    }
    if (item.stop == NvScrollSnapStop.always) {
      if (movingForward && target > origin + snapEps && target < projected - snapEps) {
        if (barrier == null ||
            target + tieEps < barrier!.offset ||
            ((target - barrier!.offset).abs() <= tieEps && item.index < barrier!.itemIndex)) {
          barrier = (offset: target, itemIndex: item.index);
        }
      } else if (movingBackward && target < origin - snapEps && target > projected + snapEps) {
        if (barrier == null ||
            target > barrier!.offset + tieEps ||
            ((target - barrier!.offset).abs() <= tieEps && item.index < barrier!.itemIndex)) {
          barrier = (offset: target, itemIndex: item.index);
        }
      }
    }
  });

  if (barrier != null) return barrier;
  if (best == null) return null;
  if (p.strictness == NvScrollSnapStrictness.proximity && bestDist! > nvScrollSnapProximityThreshold(snapportSize)) {
    return null;
  }
  return best;
}

/// Visits live scroll-snap descendant slots of [containerIdx], descending through `display: contents`.
void nvForEachSnapChild(
  SceneReader s,
  TableReader? layout,
  int containerIdx,
  void Function(int childIdx, int align, int stop, int itemIndex) visit,
) {
  var itemIdx = 0;
  void walk(int parentIdx, int depth) {
    if (depth >= 16) return;
    for (final childId in s.children(parentIdx)) {
      final idx = s.indexOf(childId);
      if (idx <= 0 || !s.isLive(idx) || s.facts.boxKindsAt(idx) == nvBoxKindNone) continue;
      if (s.facts.boxKindsAt(idx) == nvBoxKindContents) {
        walk(idx, depth + 1);
        continue;
      }
      final lr = s.rowOf(layout, idx);
      final align = lr >= 0 ? layout!.enumValue(lr, LayoutTable.scrollSnapAlign) : NvScrollSnapAlign.none;
      if (align == NvScrollSnapAlign.none) continue;
      final stop = lr >= 0 ? layout!.enumValue(lr, LayoutTable.scrollSnapStop) : NvScrollSnapStop.normal;
      visit(idx, align, stop, itemIdx++);
    }
  }
  walk(containerIdx, 0);
}

/// Resolves scene-level scroll snap (paging or CSS item snap) for [containerIdx] given its
/// content size `(contentW, contentH)`.
NvSceneScrollSnapResult nvResolveSceneScrollSnap(
  SceneReader s,
  TableReader? layout,
  TableReader? scroll,
  int containerIdx, {
  required double contentW,
  required double contentH,
  required double currentX,
  required double currentY,
  required double projectedX,
  required double projectedY,
}) {
  final boxLeft = s.x(containerIdx), boxTop = s.y(containerIdx);
  final vw = s.width(containerIdx), vh = s.height(containerIdx);
  final maxX = contentW > vw ? contentW - vw : 0.0;
  final maxY = contentH > vh ? contentH - vh : 0.0;
  final curX = currentX.isFinite ? currentX.clamp(0.0, maxX).toDouble() : 0.0;
  final curY = currentY.isFinite ? currentY.clamp(0.0, maxY).toDouble() : 0.0;
  final projX = projectedX.isFinite ? projectedX.clamp(0.0, maxX).toDouble() : curX;
  final projY = projectedY.isFinite ? projectedY.clamp(0.0, maxY).toDouble() : curY;
  final sr = s.rowOf(scroll, containerIdx);
  final axes = sr >= 0 ? scroll!.enumValue(sr, ScrollTable.axes) : NvScrollAxes.vertical;
  final allowX = axes == NvScrollAxes.horizontal || axes == NvScrollAxes.both;
  final allowY = axes == NvScrollAxes.vertical || axes == NvScrollAxes.both;
  final snapAxis = sr >= 0 ? scroll!.enumValue(sr, ScrollTable.scrollSnapAxis) : NvScrollSnapAxis.none;

  if (snapAxis == NvScrollSnapAxis.none) {
    if (sr < 0 || !scroll!.boolean(sr, ScrollTable.paging)) {
      return (x: projX, y: projY, snappedX: false, snappedY: false, itemIndexPlusOne: 0);
    }
    final p = nvPagingSnapTarget(
      axes: axes, x: projX, y: projY, viewportW: vw, viewportH: vh, contentW: contentW, contentH: contentH,
    );
    return (x: p.x, y: p.y, snappedX: allowX && vw > 0.0, snappedY: allowY && vh > 0.0, itemIndexPlusOne: 0);
  }

  final strictness = scroll!.enumValue(sr, ScrollTable.scrollSnapStrictness);
  final padTop = scroll.u32(sr, ScrollTable.scrollPaddingTop).toDouble();
  final padRight = scroll.u32(sr, ScrollTable.scrollPaddingRight).toDouble();
  final padBottom = scroll.u32(sr, ScrollTable.scrollPaddingBottom).toDouble();
  final padLeft = scroll.u32(sr, ScrollTable.scrollPaddingLeft).toDouble();
  final isRtl = containerIdx >= 0 && s.facts.layoutDirectionAt(containerIdx) == nvLayoutDirRtl;
  final snapX = allowX && (snapAxis == NvScrollSnapAxis.x || snapAxis == NvScrollSnapAxis.both);
  final snapY = allowY && (snapAxis == NvScrollSnapAxis.y || snapAxis == NvScrollSnapAxis.both);

  var outX = projX, outY = projY;
  NvItemSnapAxisResult? resX;
  NvItemSnapAxisResult? resY;

  if (snapX && vw > 0.0) {
    resX = nvResolveItemSnapAxis(
      NvItemSnapAxisParams(
        currentOffset: curX, projectedOffset: projX, velocity: projX - curX, viewport: vw,
        minOffset: 0.0, maxOffset: maxX, padStart: padLeft, padEnd: padRight, strictness: strictness, isRtl: isRtl,
      ),
      (emit) => nvForEachSnapChild(s, layout, containerIdx, (cidx, align, stop, itemIdx) {
        emit((start: s.x(cidx) - boxLeft, extent: s.width(cidx), align: align, stop: stop, index: itemIdx));
      }),
    );
    if (resX != null) outX = resX.offset;
  }

  if (snapY && vh > 0.0) {
    resY = nvResolveItemSnapAxis(
      NvItemSnapAxisParams(
        currentOffset: curY, projectedOffset: projY, velocity: projY - curY, viewport: vh,
        minOffset: 0.0, maxOffset: maxY, padStart: padTop, padEnd: padBottom, strictness: strictness, isRtl: false,
      ),
      (emit) => nvForEachSnapChild(s, layout, containerIdx, (cidx, align, stop, itemIdx) {
        emit((start: s.y(cidx) - boxTop, extent: s.height(cidx), align: align, stop: stop, index: itemIdx));
      }),
    );
    if (resY != null) outY = resY.offset;
  }

  final int idxPlusOne;
  if (resX != null && (resY == null || (projX - curX).abs() >= (projY - curY).abs())) {
    idxPlusOne = resX.itemIndex + 1;
  } else if (resY != null) {
    idxPlusOne = resY.itemIndex + 1;
  } else {
    idxPlusOne = 0;
  }
  return (x: outX, y: outY, snappedX: resX != null, snappedY: resY != null, itemIndexPlusOne: idxPlusOne);
}
