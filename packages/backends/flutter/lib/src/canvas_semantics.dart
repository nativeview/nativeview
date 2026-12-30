/// Flutter [SemanticsNode]s for a published runtime scene: one node per element that carries an
/// `Accessibility` row, visible text, a text input, or a press target, with stable ids
/// across frames, ARIA roles mapped onto Flutter flags, and taps routed back as presses.
library;

import 'dart:convert' show utf8;
import 'dart:typed_data' show ByteData, Endian;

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
        debugId = t.s.findTable(DebugIdTable.key),
        boundPainters = [for (final p in painters) if (t.s.findTable(p.tableKey) case final tbl?) (p, tbl)];

  final NvSceneTree t;
  final Map<int, SemanticsNode> cache;
  final Set<int> live;
  final List<SemanticsNode> out;
  final void Function(int nodeId, Offset center) onTap;
  final TableReader? a11y, text, debugId;
  final List<(NvTablePainter, TableReader)> boundPainters;
  final Set<int>? skipNodeIds;
  final Set<int> _accVisited = <int>{};
  final Set<int> _inlineScanVisited = <int>{};
  final StringBuffer _accBuf = StringBuffer();

  SceneReader get s => t.s;

  bool _isCountedListItem(int index) {
    if (index <= 0 || t.isDisplayNone(index)) return false;
    final ar = s.rowOf(a11y, index);
    return ar >= 0 && a11y!.optEnumValue(ar, AccessibilityTable.role) == NvAriaRole.listItem;
  }

  int _listItemCount(int listIndex) {
    var count = 0;
    for (final rawId in s.children(listIndex)) {
      if (_isCountedListItem(s.indexOf(rawId))) count++;
    }
    return count;
  }

  (int, int) _listItemPosition(int index) {
    if (!_isCountedListItem(index)) return (0, 0);
    final pid = s.parentId(index);
    if (pid == 0) return (0, 0);
    final parent = s.indexOf(pid);
    if (parent <= 0 || parent == index) return (0, 0);
    var count = 0;
    var pos = 0;
    for (final rawId in s.children(parent)) {
      final ci = s.indexOf(rawId);
      if (!_isCountedListItem(ci)) continue;
      count++;
      if (ci == index) pos = count;
    }
    return pos == 0 ? (0, 0) : (pos, count);
  }

  /// `aria-hidden` prunes the subtree; [invisible] is inherited `visibility: hidden`, which a
  /// descendant's `visibility: visible` overrides (as painted).
  void visit(NvTreeWalk w, int index, Offset shift, Rect clip,
      [bool invisible = false,
      List<SemanticsNode>? targetOut,
      Offset parentOrigin = Offset.zero,
      bool parentIsList = false,
      bool inListItem = false]) {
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
    final nodeShift = shift - t.stickyOffset(index);
    final rect = t.rectOf(index).shift(-nodeShift);
    final ar = s.rowOf(a11y, index);
    if (ar >= 0 && (a11y!.boolean(ar, AccessibilityTable.hidden) ||
        a11y!.boolean(ar, AccessibilityTable.untilFound))) {
      return;
    }
    final ir = s.rowOf(t.interaction, index);
    if (ir >= 0 && t.interaction!.boolean(ir, InteractionTable.inert)) {
      return;
    }
    final role = ar >= 0 ? a11y!.optEnumValue(ar, AccessibilityTable.role) : null;
    final dest = targetOut ?? out;
    final childClip = t.clipsChildren(index) ? clip.intersect(rect) : clip;
    final childShift = nodeShift + t.scrollShift(index);
    if (!hidden && !rect.intersect(clip).isEmpty && role == NvAriaRole.list) {
      final listChildren = <SemanticsNode>[];
      for (final kid in t.paintOrder(index)) {
        visit(w, kid, childShift, childClip, hidden, listChildren, rect.topLeft, true, false);
      }
      _emit(index, rect, ar, dest, parentOrigin, parentIsList, false, listChildren: listChildren);
      return;
    }
    if (!hidden && !rect.intersect(clip).isEmpty && role == NvAriaRole.listItem) {
      final itemChildren = <SemanticsNode>[];
      for (final kid in t.paintOrder(index)) {
        visit(w, kid, childShift, childClip, hidden, itemChildren, rect.topLeft, false, true);
      }
      _emit(index, rect, ar, dest, parentOrigin, parentIsList, false, listChildren: itemChildren);
      return;
    }
    if (!hidden && !rect.intersect(clip).isEmpty) {
      _emit(index, rect, ar, dest, parentOrigin, parentIsList, inListItem);
    }
    for (final kid in t.paintOrder(index)) {
      visit(w, kid, childShift, childClip, hidden, dest, parentOrigin, parentIsList, inListItem);
    }
  }

  bool _hasRichAriaState(int ar) {
    if (ar < 0 || a11y == null) return false;
    final a = a11y!;
    final liveVal = a.optEnumValue(ar, AccessibilityTable.live);
    return a.optEnumValue(ar, AccessibilityTable.checked) != null ||
        a.optEnumValue(ar, AccessibilityTable.selected) != null ||
        a.optEnumValue(ar, AccessibilityTable.current) != null ||
        a.optEnumValue(ar, AccessibilityTable.expanded) != null ||
        a.optEnumValue(ar, AccessibilityTable.pressed) != null ||
        a.boolean(ar, AccessibilityTable.modal) ||
        a.boolean(ar, AccessibilityTable.required) ||
        (liveVal != null && liveVal >= NvAriaLive.polite);
  }

  bool _isEffectivePresentation(int index, int ar) {
    if (ar < 0 || a11y == null) return false;
    final a = a11y!;
    if (a.optEnumValue(ar, AccessibilityTable.role) != NvAriaRole.presentation) return false;
    if (!t.isSubtreeDisabled(index) && s.facts.focusableAt(index) != 0) return false;
    return s.str(a, ar, AccessibilityTable.label).isEmpty &&
        s.str(a, ar, AccessibilityTable.hint).isEmpty &&
        s.str(a, ar, AccessibilityTable.keyShortcuts).isEmpty &&
        a.optEnumValue(ar, AccessibilityTable.live) == null &&
        a.optEnumValue(ar, AccessibilityTable.current) == null &&
        !a.boolean(ar, AccessibilityTable.invalid) &&
        !a.boolean(ar, AccessibilityTable.busy) &&
        a.optEnumValue(ar, AccessibilityTable.hasPopup) == null &&
        a.resource(ar, AccessibilityTable.relations) == 0;
  }

  void _emit(int index, Rect rect, int ar, List<SemanticsNode> dest, Offset parentOrigin,
      bool parentIsList, bool inListItem,
      {List<SemanticsNode>? listChildren}) {
    final id = s.nodeId(index);
    if (skipNodeIds?.contains(id) ?? false) {
      return;
    }
    final rawRole = ar >= 0 ? a11y!.optEnumValue(ar, AccessibilityTable.role) : null;
    if (_isEffectivePresentation(index, ar)) {
      return;
    }
    final role = rawRole == NvAriaRole.presentation ? null : rawRole;
    final tr = s.rowOf(text, index);
    final pressable = t.eventMask(index) & NvInteractionEventSet.press != 0;
    var isImage = role == NvAriaRole.image;
    var isTextField = role == NvAriaRole.textBox || role == NvAriaRole.searchBox;
    String a11yStr(FieldSpec f) => ar >= 0 ? s.str(a11y!, ar, f) : '';
    var label = ar >= 0 ? _computeLabelledBy(ar) : '';
    if (label.isEmpty) label = a11yStr(AccessibilityTable.label);
    var value = a11yStr(AccessibilityTable.valueText);
    final hint = a11yStr(AccessibilityTable.hint);
    final keyShortcuts = a11yStr(AccessibilityTable.keyShortcuts);
    final effectiveHint = keyShortcuts.isEmpty
        ? hint
        : (hint.isEmpty ? 'Shortcut: $keyShortcuts' : '$hint, Shortcut: $keyShortcuts');
    for (final (painter, table) in boundPainters) {
      final row = s.rowOf(table, index);
      if (row < 0) continue;
      if (!isImage && painter.isSemanticImage(s, table, row, index)) isImage = true;
      if (!isTextField && painter.isSemanticTextField(s, table, row, index)) isTextField = true;
      if (value.isEmpty) value = painter.semanticValue(s, table, row, index) ?? '';
      if (label.isEmpty) label = painter.semanticLabel(s, table, row, index) ?? '';
    }
    if (inListItem) {
      final isInteractiveRole = pressable ||
          isTextField ||
          isImage ||
          role == NvAriaRole.button ||
          role == NvAriaRole.link ||
          role == NvAriaRole.heading ||
          role == NvAriaRole.checkbox ||
          role == NvAriaRole.switchValue ||
          role == NvAriaRole.radio ||
          role == NvAriaRole.slider ||
          role == NvAriaRole.tab ||
          role == NvAriaRole.menuItem ||
          role == NvAriaRole.option ||
          role == NvAriaRole.list ||
          role == NvAriaRole.listItem;
      if (!isInteractiveRole && value.isEmpty && effectiveHint.isEmpty && !_hasRichAriaState(ar)) {
        return;
      }
    }
    if (label.isEmpty && !isTextField) {
      final pSlot = s.paragraphSlot(index);
      if (pSlot >= 0 && !_hasHiddenInlineDescendant(index)) {
        // The logical text, never the painted `text-overflow` cut.
        label = s.paragraphFullText(pSlot);
      } else if (pSlot >= 0) {
        label = _computeChildAccessibleName(index, stopAtList: role == NvAriaRole.listItem);
      } else if (tr >= 0) {
        label = s.str(text!, tr, TextTable.text);
      } else if (_roleSupportsNameFromContent(role, pressable)) {
        label = _computeChildAccessibleName(index, stopAtList: role == NvAriaRole.listItem);
      }
    }
    if (label.isEmpty && value.isEmpty && effectiveHint.isEmpty && !pressable && ar < 0 && !isImage && !isTextField) {
      return;
    }
    live.add(id);
    final node = cache[id] ??= SemanticsNode();
    final config = SemanticsConfiguration()
      ..isSemanticBoundary = true
      ..label = label
      ..value = value
      ..hint = effectiveHint
      ..textDirection = TextDirection.ltr
      ..isButton = role == NvAriaRole.button || (pressable && !isTextField && role == null)
      ..isLink = role == NvAriaRole.link
      ..isHeader = role == NvAriaRole.heading
      ..isImage = isImage
      ..isTextField = isTextField
      ..isSlider = role == NvAriaRole.slider;
    if (role == NvAriaRole.list) {
      config.role = SemanticsRole.list;
      final count = _listItemCount(index);
      if (count > 0) config.scrollChildCount = count;
    } else if (role == NvAriaRole.listItem) {
      final (pos, size) = _listItemPosition(index);
      if (pos > 0 && size > 0) {
        if (parentIsList) config.role = SemanticsRole.listItem;
        config
          ..indexInParent = pos - 1
          ..scrollIndex = pos - 1;
      }
    }
    if (ar >= 0) {
      _states(config, ar, role);
    }
    if (pressable) {
      config.onTap = () => onTap(id, rect.center);
    }
    final orderedChildren = listChildren == null || listChildren.isEmpty
        ? const <SemanticsNode>[]
        : listChildren.reversed.toList(growable: false);
    node
      ..rect = rect.shift(-parentOrigin)
      ..updateWith(
        config: config,
        childrenInInversePaintOrder: orderedChildren,
      );
    dest.add(node);
  }

  bool _roleSupportsNameFromContent(int? role, bool pressable) {
    if (role == null) return pressable;
    return role == NvAriaRole.button ||
        role == NvAriaRole.link ||
        role == NvAriaRole.heading ||
        role == NvAriaRole.text ||
        role == NvAriaRole.checkbox ||
        role == NvAriaRole.switchValue ||
        role == NvAriaRole.radio ||
        role == NvAriaRole.tab ||
        role == NvAriaRole.menuItem ||
        role == NvAriaRole.option ||
        role == NvAriaRole.listItem ||
        role == NvAriaRole.treeItem ||
        role == NvAriaRole.cell ||
        role == NvAriaRole.gridCell ||
        role == NvAriaRole.columnHeader ||
        role == NvAriaRole.rowHeader ||
        role == NvAriaRole.tooltip ||
        role == NvAriaRole.code ||
        role == NvAriaRole.codeBlock;
  }

  bool _isNodeHidden(int index) {
    if (t.isDisplayNone(index)) return true;
    final ir = s.rowOf(t.interaction, index);
    if (ir >= 0 && t.interaction!.boolean(ir, InteractionTable.inert)) return true;
    final ar = s.rowOf(a11y, index);
    if (ar >= 0 &&
        (a11y!.boolean(ar, AccessibilityTable.hidden) ||
            a11y!.boolean(ar, AccessibilityTable.untilFound))) {
      return true;
    }
    final vr = s.rowOf(t.visual, index);
    return vr >= 0 && t.visual!.enumValue(vr, VisualTable.visibility) == NvVisibility.hidden;
  }

  bool _hasHiddenInlineDescendant(int paraIndex) {
    _inlineScanVisited.clear();
    return _scanHiddenInline(paraIndex);
  }

  bool _scanHiddenInline(int parentIndex) {
    for (final rawId in s.children(parentIndex)) {
      final kid = s.indexOf(rawId);
      if (kid <= 0 || !_inlineScanVisited.add(kid)) continue;
      if (_isNodeHidden(kid) || _scanHiddenInline(kid)) return true;
    }
    return false;
  }

  int _findByDebugId(String targetId) {
    if (targetId.isEmpty || debugId == null) return -1;
    final cap = s.nodeCapacity;
    for (var i = 1; i < cap; i++) {
      final dr = s.rowOf(debugId, i);
      if (dr >= 0 && s.str(debugId!, dr, DebugIdTable.id) == targetId) return i;
    }
    return -1;
  }

  String _computeLabelledBy(int ar) {
    final res = t.resources;
    if (res == null || a11y == null) return '';
    final relId = a11y!.resource(ar, AccessibilityTable.relations);
    if (relId == 0) return '';
    final bytes = res.payload(relId, expectedKind: AccessibilityTable.relationsResourceKind);
    if (bytes == null || bytes.length < 20) return '';
    final bd = ByteData.sublistView(bytes);
    final nControls = bd.getUint32(0, Endian.little);
    final nLabelled = bd.getUint32(4, Endian.little);
    final start = 20 + nControls;
    if (nLabelled == 0 || start + nLabelled > bytes.length) return '';
    final idrefs = utf8.decode(bytes.sublist(start, start + nLabelled), allowMalformed: true).trim();
    if (idrefs.isEmpty) return '';
    _accVisited.clear();
    _accBuf.clear();
    for (final tok in idrefs.split(RegExp(r'\s+'))) {
      final target = _findByDebugId(tok);
      if (target > 0) {
        _collectAccNode(target, false, _isNodeHidden(target), true);
      }
    }
    return _accBuf.toString();
  }

  String _computeChildAccessibleName(int parentIndex, {bool stopAtList = false}) {
    _accVisited.clear();
    _accBuf.clear();
    _accVisited.add(parentIndex);
    _collectChildAccName(parentIndex, false, false, stopAtList: stopAtList);
    return _accBuf.toString();
  }

  void _appendAccSegment(String seg) {
    final trimmed = seg.trim();
    if (trimmed.isEmpty) return;
    if (_accBuf.isNotEmpty) _accBuf.write(' ');
    _accBuf.write(trimmed);
  }

  void _collectAccNode(int idx, bool parentVisHidden, bool allowHidden, bool isDirectRoot,
      {bool stopAtList = false}) {
    if (!_accVisited.add(idx)) return;
    if (!allowHidden && t.isDisplayNone(idx)) return;
    final kir = s.rowOf(t.interaction, idx);
    if ((!allowHidden || !isDirectRoot) && kir >= 0 && t.interaction!.boolean(kir, InteractionTable.inert)) return;
    final kar = s.rowOf(a11y, idx);
    if ((!allowHidden || !isDirectRoot) &&
        kar >= 0 &&
        (a11y!.boolean(kar, AccessibilityTable.hidden) ||
            a11y!.boolean(kar, AccessibilityTable.untilFound))) {
      return;
    }
    if (stopAtList && !isDirectRoot && kar >= 0) {
      final r = a11y!.optEnumValue(kar, AccessibilityTable.role);
      if (r == NvAriaRole.list || r == NvAriaRole.listItem) return;
    }
    final kvr = s.rowOf(t.visual, idx);
    final visHidden = allowHidden
        ? false
        : (kvr < 0
            ? parentVisHidden
            : switch (t.visual!.enumValue(kvr, VisualTable.visibility)) {
                NvVisibility.visible => false,
                NvVisibility.hidden => true,
                _ => parentVisHidden,
              });
    if (!visHidden) {
      if (kar >= 0) {
        final lbl = s.str(a11y!, kar, AccessibilityTable.label);
        if (lbl.trim().isNotEmpty) {
          _appendAccSegment(lbl);
          return;
        }
      }
      final pSlot = s.paragraphSlot(idx);
      if (pSlot >= 0 && !_hasHiddenInlineDescendant(idx)) {
        _appendAccSegment(s.paragraphFullText(pSlot));
        return;
      }
      final ktr = s.rowOf(text, idx);
      if (ktr >= 0) {
        _appendAccSegment(s.str(text!, ktr, TextTable.text));
      }
    }
    _collectChildAccName(idx, visHidden, allowHidden, stopAtList: stopAtList);
  }

  void _collectChildAccName(int parentIndex, bool parentVisHidden, bool allowHidden,
      {bool stopAtList = false}) {
    for (final rawId in s.children(parentIndex)) {
      final kid = s.indexOf(rawId);
      if (kid <= 0 || t.isTopLayerRoot(kid)) continue;
      _collectAccNode(kid, parentVisHidden, allowHidden, false, stopAtList: stopAtList);
    }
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
