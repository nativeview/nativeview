import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/src/scene_tree.dart';
import 'package:nativeview_host/nativeview_host.dart';

void main() {
  test('Flutter NvSceneTree sticky clamping, stacking above normal flow, and hit-testing', () {
    SceneReader buildScene(double scrollY) {
      final b = SceneBuilder();
      final root = b.addNode(0, 0, 300, 200);
      final scroller = b.addNode(0, 0, 300, 200, parent: root);
      b.bits(scrollShape, scroller, ScrollTable.axes, NvScrollAxes.vertical);
      b.bits(visualShape, scroller, VisualTable.overflowY, NvOverflow.scroll);

      final sec1 = b.addNode(0, 0, 300, 300, parent: scroller);
      final hdr1 = b.addNode(0, 0, 300, 40, parent: sec1);
      b.bits(layoutShape, hdr1, LayoutTable.position, NvPosition.sticky);
      b.length(layoutShape, hdr1, LayoutTable.insetTop, 0);
      b.addNode(0, 40, 300, 260, parent: sec1); // body1 = slot 5

      final hiddenWrap = b.addNode(0, 300, 300, 200, parent: scroller);
      b.bits(visualShape, hiddenWrap, VisualTable.overflowY, NvOverflow.hidden);
      final hiddenSticky = b.addNode(0, 300, 300, 40, parent: hiddenWrap);
      b.bits(layoutShape, hiddenSticky, LayoutTable.position, NvPosition.sticky);
      b.length(layoutShape, hiddenSticky, LayoutTable.insetTop, 0);

      b.scrollOffset(scroller, 0, scrollY);
      return b.build();
    }

    // At scrollY = 120: hdr1 sticks at visual y = 0..40 (stickyOffset dy = +120), stacks above body1,
    // and deepestAt(50, 20) hits hdr1 instead of body1!
    final t1 = NvSceneTree(buildScene(120));
    expect(t1.stickyOffset(4), const Offset(0, 120));
    expect(t1.paintOrder(3), <int>[5, 4], reason: 'sticky hdr1 paints above normal-flow body1');
    expect(t1.deepestAt(const Offset(50, 20), (_) => true), 4);
    expect(t1.deepestAt(const Offset(50, 60), (_) => true), 5);
    expect(t1.visualRect(4), const Rect.fromLTWH(0, 0, 300, 40));

    // At scrollY = 280: hdr1 pushed out by sec1 bottom (cb_max_y = 260 -> visual y = -20..20).
    // Visual y = 10 & 19 hit hdr1 (slot 4); y = 25 hits hiddenSticky (slot 7, visual y=20..60);
    // y = 65 falls past hiddenSticky onto hiddenWrap (slot 6, visual y=20..220).
    final t2 = NvSceneTree(buildScene(280));
    expect(t2.stickyOffset(4), const Offset(0, 260));
    expect(t2.deepestAt(const Offset(50, 10), (_) => true), 4);
    expect(t2.deepestAt(const Offset(50, 19), (_) => true), 4);
    expect(t2.deepestAt(const Offset(50, 25), (_) => true), 7);
    expect(t2.deepestAt(const Offset(50, 65), (_) => true), 6);

    // overflow:hidden ancestor traps hiddenSticky (slot 7) at 0 even when outer scroller is at 350.
    final t3 = NvSceneTree(buildScene(350));
    expect(t3.stickyOffset(7), Offset.zero);
  });
}
