import 'dart:math' as math;

import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_tables.generated.dart';
import 'reader.dart';
import 'table_reader.dart';

/// Mirrors `nativeview_tables::layout_ext::clamp_sticky_axis` bit-for-bit (CSS Position 3 §3.5).
double nvClampStickyAxis(
  double itemPos,
  double itemSize,
  double cbPos,
  double cbSize,
  double vpPos,
  double vpSize,
  double scroll,
  double? minInset,
  double? maxInset,
  bool startWins,
) {
  var effMin = (minInset != null && minInset.isFinite) ? minInset : null;
  var effMax = (maxInset != null && maxInset.isFinite) ? maxInset : null;
  if (effMin == null && effMax == null) return 0.0;
  final ip = itemPos.isFinite ? itemPos : 0.0;
  final isz = itemSize.isFinite && itemSize > 0.0 ? itemSize : 0.0;
  final cp = cbPos.isFinite ? cbPos : 0.0;
  final csz = cbSize.isFinite && cbSize > 0.0 ? cbSize : 0.0;
  final vp = vpPos.isFinite ? vpPos : 0.0;
  final vsz = vpSize.isFinite && vpSize > 0.0 ? vpSize : 0.0;
  final sc = scroll.isFinite ? scroll : 0.0;

  final cbMin = cp;
  final cbMax = math.max(cp + csz - isz, cbMin);
  final minDelta = math.min(cbMin - ip, 0.0);
  final maxDelta = math.max(cbMax - ip, 0.0);
  final visStart = vp + sc;
  final visEnd = vp + vsz + sc;

  final minR = effMin ?? 0.0;
  final maxR = effMax ?? 0.0;
  if (vsz - minR - maxR < isz) {
    if (startWins) {
      if (effMin != null && effMax != null) {
        return ((visStart + minR) - ip).clamp(minDelta, maxDelta).toDouble();
      }
      if (effMax != null) effMax = vsz - minR - isz;
    } else {
      if (effMin != null && effMax != null) {
        return ((visEnd - maxR - isz) - ip).clamp(minDelta, maxDelta).toDouble();
      }
      if (effMin != null) effMin = vsz - maxR - isz;
    }
  }

  var delta = 0.0;
  if (effMax != null) {
    final want = (visEnd - effMax - isz) - ip;
    if (delta > want) delta = math.max(want, minDelta);
  }
  if (effMin != null) {
    final want = (visStart + effMin) - ip;
    if (delta < want) delta = math.min(want, maxDelta);
  }
  return delta;
}

/// True when slot [index] is a non-hoisted box with `Position::Sticky`.
bool nvIsStickyNode(SceneReader s, TableReader? layout, int index) {
  if (layout == null || !s.isLive(index)) return false;
  final kind = s.facts.boxKindsAt(index);
  if (kind == nvBoxKindNone || kind == nvBoxKindContents) return false;
  if (s.facts.topLayerStatesAt(index) == nvTopLayerStateHoisted) return false;
  final r = s.rowOf(layout, index);
  return r >= 0 && layout.enumValue(r, LayoutTable.position) == NvPosition.sticky;
}

double? _resolveInset(LengthValue len, double axis, double vw, double vh) {
  if (!len.value.isFinite) return null;
  return switch (len.unit) {
    LengthUnit.points => len.value,
    LengthUnit.percent => axis * (len.value / 100.0),
    LengthUnit.vw || LengthUnit.cqw || LengthUnit.cqi => vw * (len.value / 100.0),
    LengthUnit.vh || LengthUnit.dvh || LengthUnit.svh || LengthUnit.lvh || LengthUnit.cqh || LengthUnit.cqb =>
      vh * (len.value / 100.0),
    LengthUnit.vmin => math.min(vw, vh) * (len.value / 100.0),
    LengthUnit.vmax => math.max(vw, vh) * (len.value / 100.0),
    _ => null,
  };
}

int _boxParent(SceneReader s, int index) {
  var raw = s.parentId(index);
  for (var step = 0; step < nvMaxTreeDepth && raw != 0; step++) {
    final p = s.indexOf(raw);
    if (p <= 0) return -1;
    if (p == 1 || s.facts.boxKindsAt(p) != nvBoxKindContents) return p;
    raw = s.parentId(p);
  }
  return -1;
}

bool _scrolls(int ov) => ov == NvOverflow.scroll || ov == NvOverflow.auto || ov == NvOverflow.hidden;

/// Whether slot [index] is a CSS scroll container: `Scroll.axes`, `overflow: scroll | auto | hidden`, or a
/// published scroll offset. `overflow: clip` is none. The port of `StyleCascade::is_scroll_box`.
bool nvIsScrollBox(SceneReader s, TableReader? visual, TableReader? scroll, int index) {
  final (sx, sy) = s.scrollShift(index);
  if (sx != 0.0 || sy != 0.0) return true;
  if (scroll != null) {
    final sr = s.rowOf(scroll, index);
    if (sr >= 0 && scroll.enumValue(sr, ScrollTable.axes) != NvScrollAxes.none) return true;
  }
  if (visual != null) {
    final vr = s.rowOf(visual, index);
    if (vr >= 0 &&
        (_scrolls(visual.enumValue(vr, VisualTable.overflowX)) ||
            _scrolls(visual.enumValue(vr, VisualTable.overflowY)))) {
      return true;
    }
  }
  return false;
}

(double, double, double, double) _scrollerContentBounds(
    SceneReader s, TableReader? scroll, int scrollerIdx, double vpX, double vpY, double vpW, double vpH, bool rtl) {
  var minX = 0.0, maxW = vpW, maxH = vpH;
  if (scroll != null) {
    final sr = s.rowOf(scroll, scrollerIdx);
    if (sr >= 0) {
      final vw = scroll.optF32(sr, ScrollTable.virtualTotalWidth);
      if (vw != null && vw.isFinite) maxW = math.max(maxW, vw);
      final vh = scroll.optF32(sr, ScrollTable.virtualTotalHeight);
      if (vh != null && vh.isFinite) maxH = math.max(maxH, vh);
    }
  }
  final stackP = <int>[scrollerIdx];
  final stackK = <int>[0];
  final budget = s.nodeCapacity;
  var visited = 0;
  while (stackP.isNotEmpty && visited < budget) {
    final top = stackP.length - 1;
    final p = stackP[top];
    final kids = s.children(p);
    final k = stackK[top];
    if (k >= kids.length) {
      stackP.removeLast();
      stackK.removeLast();
      continue;
    }
    stackK[top] = k + 1;
    visited++;
    final c = s.indexOf(kids[k]);
    if (c <= 0 || s.facts.topLayerStatesAt(c) == nvTopLayerStateHoisted) continue;
    final bk = s.facts.boxKindsAt(c);
    if (bk == nvBoxKindNone) continue;
    if (bk == nvBoxKindContents) {
      if (stackP.length < nvMaxTreeDepth && s.children(c).isNotEmpty) {
        stackP.add(c);
        stackK.add(0);
      }
      continue;
    }
    final rx = s.x(c) - vpX;
    if (rtl) minX = math.min(minX, rx);
    maxW = math.max(maxW, rx + s.width(c));
    maxH = math.max(maxH, (s.y(c) - vpY) + s.height(c));
  }
  final cw = rtl ? math.max(maxW, vpW - minX) : maxW;
  return (rtl ? vpX + minX : vpX, vpY, math.max(cw, 0.0), math.max(maxH, 0.0));
}

/// Resolves sticky `(dx, dy)` for slot [index] directly from [s] (iterative outermost-first pass,
/// flattened direct-child + virtual content extent, O(1) bypass on non-sticky nodes).
(double, double) nvComputeSceneStickyOffset(
  SceneReader s,
  TableReader? layout,
  TableReader? visual,
  TableReader? scroll,
  int index,
) {
  if (!nvIsStickyNode(s, layout, index)) return (0.0, 0.0);
  final parentIdx = _boxParent(s, index);
  if (parentIdx <= 0) return (0.0, 0.0);

  var scrollerIdx = 1;
  List<int>? ancChain;
  var cur = parentIdx;
  for (var step = 0; step < nvMaxTreeDepth && cur > 0; step++) {
    if (nvIsScrollBox(s, visual, scroll, cur)) {
      scrollerIdx = cur;
      break;
    }
    if (nvIsStickyNode(s, layout, cur)) {
      (ancChain ??= <int>[]).add(cur);
    }
    cur = _boxParent(s, cur);
  }
  if (!s.isLive(scrollerIdx)) return (0.0, 0.0);

  final vpX = s.x(scrollerIdx), vpY = s.y(scrollerIdx);
  final vpW = s.width(scrollerIdx), vpH = s.height(scrollerIdx);
  final surfW = s.isLive(1) ? s.width(1) : vpW;
  final surfH = s.isLive(1) ? s.height(1) : vpH;
  final (sx, sy) = s.scrollShift(scrollerIdx);
  final isRtl = s.facts.layoutDirectionAt(scrollerIdx) == nvLayoutDirRtl;

  (double, double) evalOne(int idx, int pIdx, double shiftX, double shiftY) {
    final lRow = s.rowOf(layout!, idx);
    if (lRow < 0) return (0.0, 0.0);
    final top = _resolveInset(layout.length(lRow, LayoutTable.insetTop), vpH, surfW, surfH);
    final right = _resolveInset(layout.length(lRow, LayoutTable.insetRight), vpW, surfW, surfH);
    final bottom = _resolveInset(layout.length(lRow, LayoutTable.insetBottom), vpH, surfW, surfH);
    final left = _resolveInset(layout.length(lRow, LayoutTable.insetLeft), vpW, surfW, surfH);
    if (top == null && right == null && bottom == null && left == null) return (0.0, 0.0);
    final (cbX, cbY, cbW, cbH) = pIdx == scrollerIdx
        ? _scrollerContentBounds(s, scroll, scrollerIdx, vpX, vpY, vpW, vpH, isRtl)
        : (s.x(pIdx), s.y(pIdx), s.width(pIdx), s.height(pIdx));
    return (
      nvClampStickyAxis(s.x(idx) + shiftX, s.width(idx), cbX + shiftX, cbW, vpX, vpW, sx, left, right, !isRtl),
      nvClampStickyAxis(s.y(idx) + shiftY, s.height(idx), cbY + shiftY, cbH, vpY, vpH, sy, top, bottom, true),
    );
  }

  var ancDx = 0.0, ancDy = 0.0;
  if (ancChain != null) {
    for (var k = ancChain.length - 1; k >= 0; k--) {
      final aIdx = ancChain[k];
      final aParent = _boxParent(s, aIdx);
      if (aParent <= 0) continue;
      final (adx, ady) = evalOne(aIdx, aParent, ancDx, ancDy);
      ancDx += adx;
      ancDy += ady;
    }
  }
  return evalOne(index, parentIdx, ancDx, ancDy);
}
