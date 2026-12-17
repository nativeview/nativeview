/// Flutter [SemanticsNode]s for a published runtime scene: one node per element that carries an
/// `Accessibility` row, visible text, a text input, or a press target, with stable ids
/// across frames, ARIA roles mapped onto Flutter flags, and taps routed back as presses.
library;

import 'package:flutter/rendering.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_painter.dart';
import 'scene_tree.dart';

final class NvCanvasSemanticsAssembler {
  final Map<int, SemanticsNode> _nodes = <int, SemanticsNode>{};
  final NvTreeWalk _walk = NvTreeWalk();

  void clear() => _nodes.clear();

  /// Children of the canvas semantics node in paint order; [onTap] receives the raw `NodeId`
  /// and its on-screen center.
  List<SemanticsNode> build(NvSceneTree tree, Rect surface, void Function(int nodeId, Offset center) onTap,
      {List<NvTablePainter> tablePainters = const <NvTablePainter>[], Set<int>? skipNodeIds}) {
    final out = <SemanticsNode>[];
    final live = <int>{};
    final collector = _Collector(tree, _nodes, live, out, onTap, tablePainters, skipNodeIds);
    final w = tree.walk(_walk);
    final s = tree.s;
    // Everything beneath the runtime's `topmost_modal` fact is inert: hidden from accessibility
    // (never disabled).
    final ov = s.overlays;
    final modal = ov.find(s.facts.topmostModal);
    final root = tree.root;
    if (root >= 0 && modal < 0) {
      collector.visit(w, root, Offset.zero, surface);
    }
    for (var k = modal < 0 ? 0 : modal; k < ov.count; k++) {
      final ovIdx = s.indexOf(ov.nodeId(k));
      collector.visit(w, ovIdx, Offset(s.x(ovIdx) - ov.x(k), s.y(ovIdx) - ov.y(k)), surface);
    }
    _nodes.removeWhere((id, _) => !live.contains(id));
    return out;
  }
}

final class _Collector {
  _Collector(this.t, this.cache, this.live, this.out, this.onTap, List<NvTablePainter> painters, this.skipNodeIds)
      : a11y = t.s.findTable(AccessibilityTable.key),
        text = t.s.findTable(TextTable.key),
        boundPainters = [for (final p in painters) if (t.s.findTable(p.tableKey) case final tbl?) (p, tbl)];

  final NvSceneTree t;
  final Map<int, SemanticsNode> cache;
  final Set<int> live;
  final List<SemanticsNode> out;
  final void Function(int nodeId, Offset center) onTap;
  final TableReader? a11y, text;
  final List<(NvTablePainter, TableReader)> boundPainters;
  final Set<int>? skipNodeIds;

  SceneReader get s => t.s;

  /// `aria-hidden` prunes the subtree; [invisible] is inherited `visibility: hidden`, which a
  /// descendant's `visibility: visible` overrides (as painted).
  void visit(NvTreeWalk w, int index, Offset shift, Rect clip, [bool invisible = false]) {
    if (!w.enter(index) || t.isDisplayNone(index)) {
      return;
    }
    final vr = s.rowOf(t.visual, index);
    if (vr >= 0 && t.visual!.f32(vr, VisualTable.opacity) <= 0.001) {
      return; // fully transparent subtree: not painted, not exposed
    }
    final hidden = vr < 0
        ? invisible
        : switch (t.visual!.enumValue(vr, VisualTable.visibility)) {
            NvVisibility.visible => false,
            NvVisibility.hidden => true,
            _ => invisible,
          };
    final rect = t.rectOf(index).shift(-shift);
    final ar = s.rowOf(a11y, index);
    if (ar >= 0 && a11y!.boolean(ar, AccessibilityTable.hidden)) {
      return;
    }
    if (!hidden && !rect.intersect(clip).isEmpty) {
      _emit(index, rect, ar);
    }
    final childClip = t.clipsChildren(index) ? clip.intersect(rect) : clip;
    final childShift = shift + t.scrollShift(index);
    for (final kid in t.paintOrder(index)) {
      visit(w, kid, childShift, childClip, hidden);
    }
  }

  void _emit(int index, Rect rect, int ar) {
    final id = s.nodeId(index);
    if (skipNodeIds?.contains(id) ?? false) {
      return;
    }
    final role = ar >= 0 ? a11y!.optEnumValue(ar, AccessibilityTable.role) : null;
    if (role == NvAriaRole.presentation) {
      return;
    }
    final tr = s.rowOf(text, index);
    final pressable = t.eventMask(index) & NvInteractionEventSet.press != 0;
    var isImage = role == NvAriaRole.image;
    var isTextField = role == NvAriaRole.textBox || role == NvAriaRole.searchBox;
    String a11yStr(FieldSpec f) => ar >= 0 ? s.str(a11y!, ar, f) : '';
    var label = a11yStr(AccessibilityTable.label);
    var value = a11yStr(AccessibilityTable.valueText);
    final hint = a11yStr(AccessibilityTable.hint);
    for (final (painter, table) in boundPainters) {
      final row = s.rowOf(table, index);
      if (row < 0) continue;
      if (!isImage && painter.isSemanticImage(s, table, row, index)) isImage = true;
      if (!isTextField && painter.isSemanticTextField(s, table, row, index)) isTextField = true;
      if (value.isEmpty) value = painter.semanticValue(s, table, row, index) ?? '';
      if (label.isEmpty) label = painter.semanticLabel(s, table, row, index) ?? '';
    }
    if (label.isEmpty && !isTextField) {
      final pSlot = s.paragraphSlot(index);
      if (pSlot >= 0) {
        // The logical text, never the painted `text-overflow` cut.
        label = s.paragraphFullText(pSlot);
      } else if (tr >= 0) {
        label = s.str(text!, tr, TextTable.text);
      }
    }
    if (label.isEmpty && value.isEmpty && hint.isEmpty && !pressable && ar < 0 && !isImage && !isTextField) {
      return;
    }
    live.add(id);
    final node = cache[id] ??= SemanticsNode();
    final config = SemanticsConfiguration()
      ..isSemanticBoundary = true
      ..label = label
      ..value = value
      ..hint = hint
      ..textDirection = TextDirection.ltr
      ..isButton = role == NvAriaRole.button || (pressable && !isTextField && role == null)
      ..isLink = role == NvAriaRole.link
      ..isHeader = role == NvAriaRole.heading
      ..isImage = isImage
      ..isTextField = isTextField
      ..isSlider = role == NvAriaRole.slider;
    if (ar >= 0) {
      _states(config, ar, role);
    }
    if (pressable) {
      config.onTap = () => onTap(id, rect.center);
    }
    node
      ..rect = rect
      ..updateWith(config: config);
    out.add(node);
  }

  void _states(SemanticsConfiguration c, int row, int? role) {
    final a = a11y!;
    int? opt(FieldSpec f) => a.optEnumValue(row, f);
    final checked = opt(AccessibilityTable.checked);
    if (checked != null) {
      if (role == NvAriaRole.switchValue) {
        c.isToggled = checked == NvAriaTriState.trueValue;
      } else {
        c
          ..isChecked = checked == NvAriaTriState.trueValue
          ..isCheckStateMixed = checked == NvAriaTriState.mixed;
      }
    }
    final selected = opt(AccessibilityTable.selected);
    final current = opt(AccessibilityTable.current);
    if (selected != null || current != null) {
      c.isSelected = selected == NvAriaTriState.trueValue || current != null;
    }
    final expanded = opt(AccessibilityTable.expanded);
    if (expanded != null) {
      c.isExpanded = expanded == NvAriaTriState.trueValue;
    }
    final pressed = opt(AccessibilityTable.pressed);
    if (pressed != null) {
      c.isToggled = pressed == NvAriaTriState.trueValue;
    }
    if (a.boolean(row, AccessibilityTable.modal)) {
      c.scopesRoute = true;
    }
    if (a.boolean(row, AccessibilityTable.required)) {
      c.isRequired = true;
    }
    final live = opt(AccessibilityTable.live);
    if (live != null && live >= NvAriaLive.polite) {
      c.liveRegion = true;
    }
  }
}
