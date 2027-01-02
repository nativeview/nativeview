import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

void runSticky(Check c) {
  c.closeTo(nvClampStickyAxis(120, 40, 100, 400, 0, 300, 0, 10, null, true), 0, 1e-4, 'top before');
  c.closeTo(nvClampStickyAxis(120, 40, 100, 400, 0, 300, 200, 10, null, true), 90, 1e-4, 'top mid');
  c.closeTo(nvClampStickyAxis(120, 40, 100, 400, 0, 300, 480, 10, null, true), 340, 1e-4, 'top push-out');

  c.closeTo(nvClampStickyAxis(500, 40, 0, 1000, 0, 200, 0, 10, 10, true), -350, 1e-4, 'top+bottom sy=0');
  c.closeTo(nvClampStickyAxis(500, 40, 0, 1000, 0, 200, 400, 10, 10, true), 0, 1e-4, 'top+bottom sy=400');
  c.closeTo(nvClampStickyAxis(500, 40, 0, 1000, 0, 200, 600, 10, 10, true), 110, 1e-4, 'top+bottom sy=600');

  // CSS Position 3 §3.5 oversized-box inset reduction (opposing + one-sided)
  c.closeTo(nvClampStickyAxis(500, 300, 0, 1000, 0, 200, 0, 10, 10, true), -490, 1e-4, 'LTR oversized pins start');
  c.closeTo(nvClampStickyAxis(500, 300, 0, 1000, 0, 200, 600, 10, 10, true), 110, 1e-4, 'LTR oversized sticks left');
  c.closeTo(nvClampStickyAxis(500, 300, 0, 1000, 0, 200, 0, 10, 10, false), -500, 1e-4, 'RTL oversized pins end');
  c.closeTo(nvClampStickyAxis(500, 300, 0, 1000, 0, 200, 400, null, 10, true), -100, 1e-4, 'one-sided oversized right');
  c.closeTo(nvClampStickyAxis(0, 300, 0, 1000, 0, 200, 200, 10, null, false), 100, 1e-4, 'one-sided oversized RTL left');
  c.closeTo(nvClampStickyAxis(100, 100, -400, 600, 0, 200, -200, null, 10, false), -210, 1e-4, 'RTL neg scroll_x');
  c.closeTo(nvClampStickyAxis(100, 40, 0, 500, 0, 300, 120, -10, null, true), 10, 1e-4, 'neg top inset');
  c.eq(nvClampStickyAxis(double.nan, 40, 0, 400, 0, 200, double.infinity, null, null, true), 0.0, 'NaN safe');

  final b = SceneBuilder();
  final root = b.addNode(0, 0, 300, 200);
  final scroller = b.addNode(0, 0, 300, 200, parent: root);
  b.bits(scrollShape, scroller, ScrollTable.axes, NvScrollAxes.vertical);
  b.bits(visualShape, scroller, VisualTable.overflowY, NvOverflow.scroll);
  final hiddenWrap = b.addNode(0, 0, 300, 300, parent: scroller);
  b.bits(visualShape, hiddenWrap, VisualTable.overflowY, NvOverflow.hidden);
  final hiddenSticky = b.addNode(0, 0, 300, 40, parent: hiddenWrap);
  b.bits(layoutShape, hiddenSticky, LayoutTable.position, NvPosition.sticky);
  b.length(layoutShape, hiddenSticky, LayoutTable.insetTop, 0);

  final clipWrap = b.addNode(0, 300, 300, 300, parent: scroller);
  b.bits(visualShape, clipWrap, VisualTable.overflowY, NvOverflow.clip);
  final clipSticky = b.addNode(0, 300, 300, 40, parent: clipWrap);
  b.bits(layoutShape, clipSticky, LayoutTable.position, NvPosition.sticky);
  b.length(layoutShape, clipSticky, LayoutTable.insetTop, 0);
  b.boxKind(clipSticky, nvBoxKindFlow);
  b.scrollOffset(scroller, 0, 380);

  final s = b.build();
  final lt = s.findTable(LayoutTable.key);
  final vt = s.findTable(VisualTable.key);
  final st = s.findTable(ScrollTable.key);
  c.closeTo(nvComputeSceneStickyOffset(s, lt, vt, st, hiddenSticky).$2, 0.0, 1e-4, 'overflow:hidden traps sticky');
  c.closeTo(nvComputeSceneStickyOffset(s, lt, vt, st, clipSticky).$2, 80.0, 1e-4, 'overflow:clip sticks');
}
