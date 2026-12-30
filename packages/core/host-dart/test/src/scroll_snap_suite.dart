import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';
import 'scroll_snap_vectors.generated.dart';

/// Where scrolling comes to rest in a scene: the generated vectors of the Rust reference
/// ([INV:scroll-snap-conformance]), and paging.
void runScrollSnap(Check c) {
  for (final v in scrollSnapVectors) {
    _answersAsTheReference(c, v);
  }
  _pagesRightToLeft(c);
}

SceneReader _scene(ScrollSnapVector v) {
  final b = SceneBuilder();
  for (final n in v.nodes) {
    final [x, y, width, height] = n.rect;
    final slot = b.addNode(x, y, width, height, parent: n.parent);
    b.boxKind(slot, n.boxKind);
    if (n.isTopLayer) b.addOverlay(slot, x, y, width, height);
    if (v.isRtl) b.layoutDirection(slot, nvLayoutDirRtl);
    b.bits(layoutShape, slot, LayoutTable.position, n.position);
    b.bits(layoutShape, slot, LayoutTable.scrollSnapAlign, n.align);
    b.bits(layoutShape, slot, LayoutTable.scrollSnapStop, n.stop);
    b.bits(visualShape, slot, VisualTable.overflowX, n.overflow);
    b.bits(visualShape, slot, VisualTable.overflowY, n.overflow);
    if (n.axes >= 0) b.bits(scrollShape, slot, ScrollTable.axes, n.axes);
  }
  final [top, right, bottom, left] = v.padding;
  b.bits(scrollShape, v.container, ScrollTable.scrollSnapAxis, v.axis);
  b.bits(scrollShape, v.container, ScrollTable.scrollSnapStrictness, v.strictness);
  b.bits(scrollShape, v.container, ScrollTable.scrollPaddingTop, top);
  b.bits(scrollShape, v.container, ScrollTable.scrollPaddingRight, right);
  b.bits(scrollShape, v.container, ScrollTable.scrollPaddingBottom, bottom);
  b.bits(scrollShape, v.container, ScrollTable.scrollPaddingLeft, left);
  return b.build();
}

void _answersAsTheReference(Check c, ScrollSnapVector v) {
  final s = _scene(v);
  final layout = s.findTable(LayoutTable.key), visual = s.findTable(VisualTable.key), scroll = s.findTable(ScrollTable.key);
  final items = <int>[];
  nvForEachSnapItem(s, v.container, (index, align, stop, itemIndex) {
    final n = v.nodes[index - 1];
    c.eq((itemIndex, align, stop), (items.length, n.align, n.stop), '${v.name}: item $index');
    items.add(index);
  }, layout: layout, visual: visual, scroll: scroll);
  c.eq(items.join(','), v.items.join(','), '${v.name}: items');
  for (final f in v.flings) {
    final rest = nvResolveSceneScrollSnap(
      s, v.container,
      layout: layout, visual: visual, scroll: scroll,
      contentW: v.contentWidth, contentH: v.contentHeight,
      currentX: f.isHorizontal ? f.current : 0.0, currentY: f.isHorizontal ? 0.0 : f.current,
      projectedX: f.isHorizontal ? f.projected : 0.0, projectedY: f.isHorizontal ? 0.0 : f.projected,
    );
    final what = '${v.name}: ${f.current} -> ${f.projected}';
    c.closeTo(f.isHorizontal ? rest.x : rest.y, f.offset, 0.01, '$what rests');
    c.eq(rest.itemIndexPlusOne - 1, f.item, '$what is on item');
  }
}

/// Paging keeps the negative offsets of a right-to-left container: `[-400, 0]` settles at -200, not 0.
void _pagesRightToLeft(Check c) {
  final b = SceneBuilder();
  final port = b.addNode(0, 0, 200, 100, parent: b.addNode(0, 0, 200, 100));
  b.layoutDirection(port, nvLayoutDirRtl);
  b.bits(scrollShape, port, ScrollTable.axes, NvScrollAxes.horizontal);
  b.bits(scrollShape, port, ScrollTable.paging, 1);
  final s = b.build();
  final rest = nvResolveSceneScrollSnap(
    s, port,
    layout: s.findTable(LayoutTable.key), visual: s.findTable(VisualTable.key), scroll: s.findTable(ScrollTable.key),
    contentW: 600, contentH: 100, currentX: -120, currentY: 0, projectedX: -180, projectedY: 0,
  );
  c.eq((rest.x, rest.y, rest.snappedX, rest.itemIndexPlusOne), (-200.0, 0.0, true, 0), 'right-to-left paging');
}
