import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

List<SemanticsNode> _childrenOf(SemanticsNode node) {
  final out = <SemanticsNode>[];
  node.visitChildren((child) {
    out.add(child);
    return true;
  });
  return out;
}

void main() {
  group('NvCanvasSemanticsAssembler lists', () {
    test('exposes SemanticsRole, scrollChildCount, indexInParent, and inverse paint order excluding display:none', () {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 200, 200));
      final list = b.node(const Rect.fromLTWH(0, 10, 200, 120), parent: root);
      final a = b.node(const Rect.fromLTWH(0, 10, 200, 30), parent: list);
      final aTxt = b.node(const Rect.fromLTWH(20, 10, 180, 30), parent: a);
      final hidden = b.node(const Rect.fromLTWH(0, 40, 200, 30), parent: list);
      final c = b.node(const Rect.fromLTWH(0, 70, 200, 30), parent: list);
      final cTxt = b.node(const Rect.fromLTWH(20, 70, 180, 30), parent: c);
      b
        ..optBits(a11yShape, list, AccessibilityTable.role, NvAriaRole.list)
        ..str(a11yShape, list, AccessibilityTable.label, 'Steps')
        ..optBits(a11yShape, a, AccessibilityTable.role, NvAriaRole.listItem)
        ..str(textShape, aTxt, TextTable.text, 'Alpha')
        ..optBits(a11yShape, hidden, AccessibilityTable.role, NvAriaRole.listItem)
        ..str(a11yShape, hidden, AccessibilityTable.label, 'Beta')
        ..optBits(a11yShape, c, AccessibilityTable.role, NvAriaRole.listItem)
        ..str(textShape, cTxt, TextTable.text, 'Gamma')
        ..boxKind(hidden, nvBoxKindNone);

      final asm = NvCanvasSemanticsAssembler();
      final topNodes = asm.build(b.tree(), const Rect.fromLTWH(0, 0, 200, 200), (_, __) {});
      expect(topNodes.length, 1);
      final listNode = topNodes.single;
      final listData = listNode.getSemanticsData();
      expect(listData.role, SemanticsRole.list);
      expect(listData.scrollChildCount, 2);

      // `childrenInInversePaintOrder` places last-painted child (`Gamma`) first.
      final items = _childrenOf(listNode);
      expect(items.length, 2, reason: 'plain text children must not be duplicated alongside ListItems');
      final cData = items[0].getSemanticsData();
      final aData = items[1].getSemanticsData();
      expect(cData.label, 'Gamma');
      expect(cData.role, SemanticsRole.listItem);
      expect(items[0].indexInParent, 1);
      expect(cData.scrollIndex, 1);
      expect(cData.rect, const Rect.fromLTWH(0, 60, 200, 30));
      expect(_childrenOf(items[0]), isEmpty, reason: 'plain text already folded into ListItem label');
      expect(aData.label, 'Alpha');
      expect(aData.role, SemanticsRole.listItem);
      expect(items[1].indexInParent, 0);
      expect(aData.scrollIndex, 0);
      expect(aData.rect, const Rect.fromLTWH(0, 0, 200, 30));
      expect(_childrenOf(items[1]), isEmpty, reason: 'plain text already folded into ListItem label');
    });

    test('nested lists and interactive descendants stay nested under ListItem with item-relative rects and clean labels', () {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 300, 240));
      final outerList = b.node(const Rect.fromLTWH(0, 10, 300, 200), parent: root);
      final outerLi = b.node(const Rect.fromLTWH(0, 10, 300, 140), parent: outerList);
      final outerTxt = b.node(const Rect.fromLTWH(10, 10, 160, 30), parent: outerLi);
      final actionBtn = b.node(const Rect.fromLTWH(180, 15, 80, 24), parent: outerLi);
      final innerList = b.node(const Rect.fromLTWH(20, 50, 260, 80), parent: outerLi);
      final innerLi = b.node(const Rect.fromLTWH(20, 50, 260, 30), parent: innerList);
      final innerTxt = b.node(const Rect.fromLTWH(30, 50, 240, 30), parent: innerLi);
      b
        ..optBits(a11yShape, outerList, AccessibilityTable.role, NvAriaRole.list)
        ..optBits(a11yShape, outerLi, AccessibilityTable.role, NvAriaRole.listItem)
        ..str(textShape, outerTxt, TextTable.text, 'Outer')
        ..optBits(a11yShape, actionBtn, AccessibilityTable.role, NvAriaRole.button)
        ..str(a11yShape, actionBtn, AccessibilityTable.label, 'Edit')
        ..optBits(a11yShape, innerList, AccessibilityTable.role, NvAriaRole.list)
        ..optBits(a11yShape, innerLi, AccessibilityTable.role, NvAriaRole.listItem)
        ..str(textShape, innerTxt, TextTable.text, 'Inner');

      final asm = NvCanvasSemanticsAssembler();
      final top = asm.build(b.tree(), const Rect.fromLTWH(0, 0, 300, 240), (_, __) {});
      expect(top.length, 1);
      final outerItems = _childrenOf(top.single);
      expect(outerItems.length, 1);
      final liData = outerItems.single.getSemanticsData();
      expect(liData.label, isNot(contains('Inner')), reason: 'outer ListItem stops name collection at nested list');
      expect(liData.label, contains('Outer'));

      // Children of `outerLi` in inverse paint order: `innerList` (painted after `actionBtn`), then `actionBtn`.
      final liChildren = _childrenOf(outerItems.single);
      expect(liChildren.length, 2, reason: 'plain outerTxt skipped; interactive button and nested list preserved');
      final nestedListNode = liChildren[0];
      final btnNode = liChildren[1];
      expect(nestedListNode.getSemanticsData().role, SemanticsRole.list);
      expect(nestedListNode.getSemanticsData().scrollChildCount, 1);
      expect(nestedListNode.rect, const Rect.fromLTWH(20, 40, 260, 80), reason: 'rect relative to outerLi (0, 10)');
      expect(btnNode.getSemanticsData().label, 'Edit');
      expect(btnNode.rect, const Rect.fromLTWH(180, 5, 80, 24), reason: 'rect relative to outerLi (0, 10)');

      final innerItems = _childrenOf(nestedListNode);
      expect(innerItems.length, 1);
      expect(innerItems.single.getSemanticsData().label, 'Inner');
      expect(innerItems.single.getSemanticsData().role, SemanticsRole.listItem);
      expect(innerItems.single.rect, const Rect.fromLTWH(0, 0, 260, 30));
    });

    test('cached SemanticsNode clears stale children when node stops being a List', () {
      final asm = NvCanvasSemanticsAssembler();

      final b1 = SceneBuilder();
      final r1 = b1.node(const Rect.fromLTWH(0, 0, 200, 100));
      final container1 = b1.node(const Rect.fromLTWH(0, 0, 200, 80), parent: r1);
      final item1 = b1.node(const Rect.fromLTWH(0, 0, 200, 30), parent: container1);
      b1
        ..optBits(a11yShape, container1, AccessibilityTable.role, NvAriaRole.list)
        ..str(a11yShape, container1, AccessibilityTable.label, 'Box')
        ..optBits(a11yShape, item1, AccessibilityTable.role, NvAriaRole.listItem)
        ..str(a11yShape, item1, AccessibilityTable.label, 'One');
      final f1 = asm.build(b1.tree(frameId: const Key64(1, 0)), const Rect.fromLTWH(0, 0, 200, 100), (_, __) {});
      expect(_childrenOf(f1.single), hasLength(1));

      // Frame 2: same NodeId (`container1`) becomes a plain Group with no children.
      final b2 = SceneBuilder();
      final r2 = b2.node(const Rect.fromLTWH(0, 0, 200, 100));
      final container2 = b2.node(const Rect.fromLTWH(0, 0, 200, 80), parent: r2);
      b2
        ..optBits(a11yShape, container2, AccessibilityTable.role, NvAriaRole.group)
        ..str(a11yShape, container2, AccessibilityTable.label, 'Box');
      final f2 = asm.build(b2.tree(frameId: const Key64(2, 0)), const Rect.fromLTWH(0, 0, 200, 100), (_, __) {});
      expect(identical(f2.single, f1.single), isTrue, reason: 'same NodeId reuses cached SemanticsNode');
      expect(_childrenOf(f2.single), isEmpty, reason: 'stale List children must be cleared on role change');
    });
  });
}
