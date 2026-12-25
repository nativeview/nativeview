// Light dismiss on the live runtime + kitchen sink (the `nativeview_layout::top_layer_press` host
// contract): a primary press outside an open light-dismiss popover closes it first and then
// continues like any press (press focus, `pointerDown`) unless a modal stops it; one
// deepest-painted hit feeds both the top-layer policy and press focus.
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

/// Raw `NodeId` of the live node whose `DebugId.id` or `DebugId.test_id` is [name], or `0`.
int _byDebugId(NvCanvasController c, String name) => c.withTree((t) {
      final table = t.s.findTable(DebugIdTable.key);
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        final r = t.s.rowOf(table, i);
        if (r >= 0 && (t.s.str(table!, r, DebugIdTable.id) == name || t.s.str(table, r, DebugIdTable.testId) == name)) {
          return t.s.nodeId(i);
        }
      }
      return 0;
    });

void main() {
  late NvCanvasController c;
  final seen = <RuntimeEvent>[];

  setUp(() {
    c = openKitchenSink()..onEvent = seen.add;
    seen.clear();
  });

  tearDown(() {
    if (!c.isDisposed) {
      c.dispose();
    }
  });

  testWidgets('a press that light-dismisses a popover still focuses and reaches its target', (tester) async {
    await tester.pumpWidget(liveHost(c, autofocus: true));
    await settle(tester, c);
    final tab = _byDebugId(c, 'ks-mobile-tab-overlays');
    expect(tab, isNot(0), reason: 'the 390 px surface shows the section tabs');
    c.dispatch([RuntimeEvent.press(tab, 1, 1)]);
    await settle(tester, c);
    final trigger = _byDebugId(c, 'ks-popover-trigger');
    expect(trigger, isNot(0), reason: 'kitchen sink mounts the popover trigger');
    c.dispatch([RuntimeEvent.press(trigger, 1, 1)]);
    await settle(tester, c);
    final popover = c.withTree((t) {
      final ov = t.s.overlays;
      for (var k = 0; k < ov.count; k++) {
        if (ov.lightDismiss(k) && !ov.isModal(k)) return ov.nodeId(k);
      }
      return 0;
    });
    expect(popover, isNot(0), reason: 'the trigger opened a light-dismiss popover');

    // A visible focusable node outside every open overlay whose center the runtime's press hit
    // focuses (no modal open).
    final candidates = c.withTree((t) => [
          for (var i = 1; i < t.s.nodeCapacity; i++)
            if (t.s.isLive(i) && t.s.facts.focusableAt(i) != 0 && t.s.nodeId(i) != trigger)
              (t.s.nodeId(i), t.visualRect(i).center),
        ]);
    var (target, at) = (0, Offset.zero);
    for (final (id, center) in candidates) {
      if (!(Offset.zero & liveSurface).contains(center)) continue;
      final hit = c.pressHit(center)!;
      final ok = c.withTree((t) {
        bool within(int node, int ancestor) {
          var cur = node;
          for (var depth = 0; cur != 0 && depth <= t.s.nodeCapacity; depth++) {
            if (cur == ancestor) return true;
            final idx = t.s.indexOf(cur);
            if (idx <= 0) return false;
            cur = t.s.parentId(idx);
          }
          return false;
        }
        final ov = t.s.overlays;
        for (var k = 0; k < ov.count; k++) {
          if (within(hit, ov.nodeId(k)) || Rect.fromLTWH(ov.x(k), ov.y(k), ov.width(k), ov.height(k)).contains(center) ||
              within(hit, ov.anchorNodeId(k))) {
            return false;
          }
        }
        return t.s.pressFocusTarget(hit, 0) == id;
      });
      if (ok) {
        (target, at) = (id, center);
        break;
      }
    }
    expect(target, isNot(0), reason: 'a focusable press target outside the popover');

    seen.clear();
    final press = await tester.startGesture(at);
    await settle(tester, c);
    final openAfter = c.withTree((t) => [for (var k = 0; k < t.s.overlays.count; k++) t.s.overlays.nodeId(k)]);
    expect(openAfter, isNot(contains(popover)), reason: 'the core pointer stage light-dismisses the popover on the press');
    expect(seen.where((e) => e.isCustom && e.name == 'close'), isEmpty,
        reason: 'hosts never synthesize close; the core pointer stage does');
    expect(seen.where((e) => e.interaction == NvInteractionEvent.pointerDown && e.isRawPointer && e.nodeId == 0), isNotEmpty,
        reason: 'the canvas forwards the raw press');
    expect(c.focusedNodeId, target, reason: 'the dismissing press still moves focus');
    expect(seen.where((e) => e.interaction == NvInteractionEvent.focus).map((e) => e.nodeId), [target]);
    await press.up();
    await settle(tester, c);
    await unmount(tester, c);
  });
}
