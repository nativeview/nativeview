import '../generated/nv_tables.generated.dart';
import 'reader.dart';

/// The engine's press-focus walk (`nativeview_engine::press_focus_target`) on a published scene, for
/// hosts that own focus themselves (a canvas host has no native focus). Focusability is the
/// runtime's per-node `focusable` scene fact (`nativeview_engine::is_focusable_node`), never re-derived.
extension PressFocus on SceneReader {
  /// Focus target (raw `NodeId`, `0` blurs) of a primary press on raw [hit] (the deepest painted
  /// node): the nearest focusable ancestor-or-self, or [current] unchanged when the walk reaches an
  /// `Interaction.keep_focus_on_press` node first (HTML `mousedown` `preventDefault`; the keeper
  /// itself never takes focus).
  int pressFocusTarget(int hit, int current) {
    final interaction = findTable(InteractionTable.key);
    var cur = indexOf(hit);
    for (var depth = 0; cur > 0 && depth < nodeCapacity; depth++) {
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
