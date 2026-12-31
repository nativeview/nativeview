// Light dismiss on the live runtime + kitchen sink (the `nativeview_layout::top_layer_press` host
// contract): a primary press outside an open light-dismiss popover closes it first and then
// continues like any press (press focus, `pointerDown`) unless a modal stops it; one
// deepest-painted hit feeds both the top-layer policy and press focus.
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

void main() {
  testKitchenSink('a press that light-dismisses a popover still focuses and reaches its target', (tester, c) async {
    final seen = <RuntimeEvent>[];
    c.onEvent = seen.add;
    await tester.pumpWidget(liveHost(c, autofocus: true));
    await settle(tester, c);
    final tab = liveNode(c, 'ks-mobile-tab-overlays');
    expect(tab, isNot(0), reason: 'the 390 px surface shows the section tabs');
    c.dispatch([RuntimeEvent.press(tab, 1, 1)]);
    await settle(tester, c);
    final trigger = liveNode(c, 'ks-popover-trigger');
    expect(trigger, isNot(0), reason: 'kitchen sink mounts the popover trigger');
    final triggerRect = await revealInGallery(tester, c, 'ks-popover-trigger');
    await tester.tapAt(triggerRect.center);
    await settle(tester, c);
    final popover = c.withTree((t) {
      final ov = t.s.overlays;
      for (var k = 0; k < ov.count; k++) {
        if (ov.lightDismiss(k) && !ov.isModal(k)) return ov.nodeId(k);
      }
      return 0;
    });
    expect(popover, isNot(0), reason: 'the trigger opened a light-dismiss popover');

    expect(popover, liveNode(c, 'ks-popover-content'));
    expect(c.closeRequestTarget.value, popover);

    // A visible focusable node outside every open overlay whose center the runtime's press hit
    // focuses (no modal open).
    final candidates = c.withTree((t) => [
          for (var i = 1; i < t.s.nodeCapacity; i++)
            if (t.s.isLive(i) && t.s.facts.focusableAt(i) != 0 && t.s.nodeId(i) != trigger && !t.visualRect(i).isEmpty)
              (t.s.nodeId(i), t.visualRect(i).center),
        ]);
    var (target, at) = (0, Offset.zero);
    for (final (id, center) in candidates) {
      if (!(Offset.zero & liveSurface).contains(center)) continue;
      final hit = c.pressHit(center)!;
      final ok = c.withTree((t) {
        final ov = t.s.overlays;
        for (var k = 0; k < ov.count; k++) {
          if (ov.isWithin(hit, ov.nodeId(k)) || Rect.fromLTWH(ov.x(k), ov.y(k), ov.width(k), ov.height(k)).contains(center) ||
              ov.isWithin(hit, ov.anchorNodeId(k))) {
            return false;
          }
        }
        return t.s.pressFocusTarget(hit, c.focusedNodeId) == id;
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
    // The closing panel immediately relinquishes input and then animates out on the native clock.
    expect(c.closeRequestTarget.value, 0);
    expect(c.focusedNodeId, isNot(target), reason: 'the finger may still begin to scroll');
    await pumpNative(tester, c, ms: 2000, until: () => c.withTree((t) => t.s.overlays.find(popover) < 0));
    final openAfter = c.withTree((t) => [for (var k = 0; k < t.s.overlays.count; k++) t.s.overlays.nodeId(k)]);
    expect(openAfter, isNot(contains(popover)), reason: 'the core pointer stage light-dismisses the popover on the press');
    expect(seen.where((e) => e.isCustom && e.name == 'close'), isEmpty,
        reason: 'hosts never synthesize close; the core pointer stage does');
    expect(seen.where((e) => e.interaction == NvInteractionEvent.pointerDown && e.isRawPointer && e.nodeId == 0), isNotEmpty,
        reason: 'the canvas forwards the raw press');
    await press.up();
    await settle(tester, c);
    // What the target does then may move the focus on.
    expect(seen.where((e) => e.interaction == NvInteractionEvent.focus && e.nodeId == target), hasLength(1),
        reason: 'the dismissing press still moves focus');
  });
}
