import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';
import 'press_focus_vectors.generated.dart';

/// The press that moves the focus, over the generated vectors of the Rust reference ([INV:press-focus-conformance]).
void runFocusPress(Check c) {
  for (final v in pressFocusTargetVectors) {
    _goesWhereTheReferenceSays(c, v);
  }
  for (final v in pressFocusGestureVectors) {
    _findsThePressOfTheReference(c, v);
  }
  _hasDefaultsAndForgets(c);
}

void _goesWhereTheReferenceSays(Check c, PressFocusTargetVector v) {
  final b = SceneBuilder();
  for (final n in v.nodes) {
    final slot = b.addNode(0, 0, 10, 10, parent: n.parent);
    b.focusable(slot, n.isFocusable);
    if (n.keepsFocus) b.bits(interactionShape, slot, InteractionTable.keepFocusOnPress, 1);
  }
  final s = b.build();
  for (final p in v.presses) {
    c.eq(s.pressFocusTarget(p.hit, p.focused), p.target, '${v.name}: a press on ${p.hit} while ${p.focused} has the focus');
  }
}

void _findsThePressOfTheReference(Check c, PressFocusGestureVector v) {
  final press = FocusPress(slop: v.slop, longPress: Duration(milliseconds: v.longPressMs));
  for (final (i, s) in v.samples.indexed) {
    final event = NvInteractionEvent.fromCode(s.event)!;
    c.eq(press.before(event, id: s.id, pointerType: s.pointerType, x: s.x, y: s.y, timestampUs: s.timestampUs), s.before,
        '${v.name}: before the app hears of sample $i');
    c.eq(press.after(event, pointerType: s.pointerType, button: s.button, outcome: s.outcome), s.after,
        '${v.name}: after the app heard of sample $i');
  }
}

void _hasDefaultsAndForgets(Check c) {
  final press = FocusPress();
  bool finger(NvInteractionEvent event, double x, int ms) =>
      press.before(event, id: 7, pointerType: nvPointerTypeTouch, x: x, y: 0, timestampUs: ms * 1000);
  finger(NvInteractionEvent.pointerDown, 0, 0);
  c.eq(finger(NvInteractionEvent.pointerUp, NvGesturePolicy.touchSlopDp.toDouble(), NvGesturePolicy.longPressMs - 1), true,
      'the limits of the engine');
  finger(NvInteractionEvent.pointerDown, 0, 0);
  press.clear();
  c.eq(finger(NvInteractionEvent.pointerUp, 0, 10), false, 'a cleared contact is no press');
  finger(NvInteractionEvent.pointerDown, 0, 20);
  c.eq(finger(NvInteractionEvent.pointerUp, 0, 30), true, 'the next one is');
}
