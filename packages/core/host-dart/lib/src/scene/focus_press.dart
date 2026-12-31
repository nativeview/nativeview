import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_gesture_policy.generated.dart';
import '../generated/nv_tables.generated.dart';
import 'reader.dart';

/// Where a press moves the focus: the port of `nativeview_engine::press_focus_target` ([INV:press-focus-conformance]) on a
/// published scene, for hosts that own focus themselves (a canvas host has no native focus).
extension PressFocus on SceneReader {
  /// Focus target (raw `NodeId`, `0` blurs) of a primary press on raw [hit] (the deepest painted
  /// node): the nearest focusable ancestor-or-self, or [current] unchanged when the walk reaches an
  /// `Interaction.keep_focus_on_press` node first (the keeper itself never takes focus).
  int pressFocusTarget(int hit, int current) {
    final interaction = findTable(InteractionTable.key);
    var cur = indexOf(hit);
    for (var depth = 0; cur > 0 && depth < nvMaxTreeDepth; depth++) {
      final row = rowOf(interaction, cur);
      if (row >= 0 && interaction!.boolean(row, InteractionTable.keepFocusOnPress)) {
        return current;
      }
      if (facts.focusableAt(cur) != 0) {
        return nodeId(cur);
      }
      final next = indexOf(parentId(cur));
      if (next == cur) {
        return 0;
      }
      cur = next;
    }
    return 0;
  }

  /// Whether raw [node] is live (current generation) and can hold focus per the `focusable` fact
  /// (a focused node that stops being one loses focus).
  bool isFocusable(int node) {
    final index = indexOf(node);
    return index > 0 && facts.focusableAt(index) != 0;
  }
}

/// Finds the press that moves the focus among the samples of all contacts: the port of
/// `nativeview_engine::FocusPress` ([INV:press-focus-conformance]).
///
/// - A mouse presses on the way down, with its primary button.
/// - A finger or a pen presses when it lifts: scrolling a page does not end an edit. It was the only contact, stayed within
///   [slop], lifted before [longPress], and no gesture took it.
///
/// Ask twice for each sample. [before] comes before the app hears of it, so that what the app focuses in answer to the release
/// of a finger keeps the focus. [after] comes with the answer of the core. Samples that go to a native control and not to the
/// core count too, with an empty answer.
final class FocusPress {
  FocusPress({double? slop, Duration? longPress})
      : slop = slop ?? NvGesturePolicy.touchSlopDp.toDouble(),
        longPress = longPress ?? const Duration(milliseconds: NvGesturePolicy.longPressMs);

  /// How far a finger can move and still press, in logical points.
  double slop;

  /// When a finger that stays holds, and does not press.
  Duration longPress;

  final Set<int> _down = {};

  /// The finger that can still turn out to be a press.
  ({int id, double x, double y, int sinceUs})? _candidate;

  /// Whether the app captured that finger when it went down (`null`: it has not answered yet).
  bool? _isCaptured;

  /// Whether this sample ends the press of a finger or pen that moves the focus.
  bool before(NvInteractionEvent event, {required int id, required int pointerType, required double x, required double y,
      required int timestampUs}) {
    if (pointerType == nvPointerTypeMouse) return false;
    switch (event) {
      case NvInteractionEvent.pointerDown:
        _down.remove(id); // its release was lost
        _candidate = _down.isEmpty ? (id: id, x: x, y: y, sinceUs: timestampUs) : null;
        _isCaptured = null;
        _down.add(id);
      case NvInteractionEvent.pointerMove:
        if (_candidate?.id == id && !_isNear(x, y)) _candidate = null;
      case NvInteractionEvent.pointerUp:
        _down.remove(id);
        final candidate = _candidate;
        if (candidate == null || candidate.id != id) return false;
        final isPress = _isNear(x, y) && timestampUs - candidate.sinceUs < longPress.inMicroseconds;
        _candidate = null;
        return isPress;
      case NvInteractionEvent.pointerCancel:
        _down.remove(id);
        _candidate = null;
      default:
    }
    return false;
  }

  /// Whether this sample, which the core answered with the `nvPointerOutcome*` bits [outcome], is the press of a mouse that
  /// moves the focus.
  bool after(NvInteractionEvent event, {required int pointerType, required int button, required int outcome}) {
    final isTaken = outcome & (nvPointerOutcomeConsumed | nvPointerOutcomeModalBarrier) != 0;
    if (pointerType == nvPointerTypeMouse) {
      return event == NvInteractionEvent.pointerDown && button == 0 && !isTaken;
    }
    // What captures every contact that goes down still gets presses. What captures one later started a gesture.
    final isClaimed = outcome & nvPointerOutcomeClaimed != 0;
    final wasCaptured = _isCaptured ??= isClaimed;
    if (isTaken || (isClaimed && !wasCaptured)) _candidate = null;
    return false;
  }

  /// Forgets all contacts: the OS took them away, or the surface is gone.
  void clear() {
    _down.clear();
    _candidate = null;
  }

  bool _isNear(double x, double y) {
    final (dx, dy) = (x - _candidate!.x, y - _candidate!.y);
    return dx * dx + dy * dy <= slop * slop;
  }
}
