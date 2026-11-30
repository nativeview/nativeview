import 'generated/nve_abi_const.generated.dart' show nveTopLayerStateHidden;
import 'generated/nve_tables.generated.dart';
import 'scene_reader.dart';
import 'table_reader.dart';

/// The engine's focus rules (`nve_engine::press_focus_target` / `is_focusable_node`) on a
/// published scene, for hosts that own focus themselves (a canvas host has no native focus).
extension PressFocus on SceneReader {
  /// Focus target (raw `NodeId`, `0` blurs) of a primary press on raw [hit]: the nearest focusable
  /// ancestor-or-self, or [current] unchanged when the press lands inside an
  /// `Interaction.keep_focus_on_press` node first (HTML `mousedown` `preventDefault`).
  int pressFocusTarget(int hit, int current) {
    final interaction = findTable(InteractionTable.key);
    var cur = indexOf(hit);
    for (var depth = 0; cur > 0 && depth < nodeCapacity; depth++) {
      if (_isFocusableSelf(cur, interaction) && _isEnabledAndShown(cur, interaction)) {
        return nodeId(cur);
      }
      final row = rowOf(interaction, cur);
      if (row >= 0 && interaction!.boolean(row, InteractionTable.keepFocusOnPress)) {
        return current;
      }
      final next = indexOf(parentId(cur));
      if (next == cur) {
        return 0;
      }
      cur = next;
    }
    return 0;
  }

  /// Whether raw [node] can hold focus: live, focusable itself, and in no disabled subtree and no
  /// closed overlay (a focused node that stops being one loses focus).
  bool isFocusable(int node) {
    final interaction = findTable(InteractionTable.key);
    final index = indexOf(node);
    return index > 0 && _isFocusableSelf(index, interaction) && _isEnabledAndShown(index, interaction);
  }

  /// Text entry (a non-hidden `TextInput`), link, `focusable`, a `tab_index`, or focus listeners
  /// (`nve_engine::is_focusable_self`).
  bool _isFocusableSelf(int index, TableReader? interaction) {
    final input = findTable(TextInputTable.key);
    final inputRow = rowOf(input, index);
    if (inputRow >= 0 && input!.enumValue(inputRow, TextInputTable.inputKind) != NveInputKind.hidden) {
      return true;
    }
    if (rowOf(findTable(LinkTable.key), index) >= 0) {
      return true;
    }
    final row = rowOf(interaction, index);
    if (row < 0) {
      return false;
    }
    const focusListeners = NveInteractionEventSet.focus | NveInteractionEventSet.blur;
    return interaction!.boolean(row, InteractionTable.focusable) ||
        interaction.isPresent(row, InteractionTable.tabIndex) ||
        interaction.eventMask(row, InteractionTable.eventsWord) & focusListeners != 0;
  }

  /// No ancestor-or-self of [index] is `disabled` or a closed (`HIDDEN`) overlay root.
  bool _isEnabledAndShown(int index, TableReader? interaction) {
    final ov = overlays;
    var cur = index;
    for (var depth = 0; cur > 0 && depth < nodeCapacity; depth++) {
      final row = rowOf(interaction, cur);
      if ((row >= 0 && interaction!.boolean(row, InteractionTable.disabled)) ||
          ov.topLayerState(nodeId(cur)) == nveTopLayerStateHidden) {
        return false;
      }
      final next = indexOf(parentId(cur));
      if (next == cur) {
        return true;
      }
      cur = next;
    }
    return true;
  }
}
