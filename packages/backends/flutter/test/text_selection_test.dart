import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/support.dart';

Uint8List _encodeHighlights(List<NvTextHighlightSpan> spans) {
  final words = Uint32List(1 + spans.length * 4);
  words[0] = spans.length;
  for (var i = 0; i < spans.length; i++) {
    final s = spans[i];
    final base = 1 + i * 4;
    words[base + 0] = s.startByte;
    words[base + 1] = s.endByte;
    words[base + 2] = (s.kind & 0xFF) | ((s.flags & 0xFF) << 8);
    words[base + 3] = s.color;
  }
  return words.buffer.asUint8List();
}

void main() {
  test('text highlight flat wire round-trip and validation', () {
    final spans = <NvTextHighlightSpan>[
      const NvTextHighlightSpan(
        startByte: 0,
        endByte: 5,
        kind: nvTextHighlightKindSelection,
        flags: nvTextHighlightFlagStartHandle | nvTextHighlightFlagEndHandle,
      ),
      const NvTextHighlightSpan(
        startByte: 6,
        endByte: 11,
        kind: nvTextHighlightKindFindPassive,
      ),
      const NvTextHighlightSpan(
        startByte: 12,
        endByte: 18,
        kind: nvTextHighlightKindFindActive,
        flags: nvTextHighlightFlagDarkScheme,
      ),
    ];
    final bytes = _encodeHighlights(spans);
    final decoded = nvDecodeTextHighlights(bytes);
    expect(decoded.length, 3);
    expect(decoded[0].startByte, 0);
    expect(decoded[0].endByte, 5);
    expect(decoded[0].showStartHandle, isTrue);
    expect(decoded[0].showEndHandle, isTrue);
    expect(decoded[1].kind, nvTextHighlightKindFindPassive);
    expect(decoded[2].kind, nvTextHighlightKindFindActive);
    expect(decoded[2].isDark, isTrue);

    // Truncated or corrupted kind rejects cleanly.
    expect(nvDecodeTextHighlights(bytes.sublist(0, 6)), isEmpty);
    final bad = Uint8List.fromList(bytes);
    bad[12] = 99;
    expect(nvDecodeTextHighlights(bad), isEmpty);
  });

  test('selection handle geometry matches canonical LTR and RTL placement', () {
    final ltr = nvComputeSelectionHandles(
      const <NvHighlightRect>[
        (x: 10, y: 20, width: 80, height: 18),
        (x: 10, y: 38, width: 42, height: 18),
      ],
      startRtl: false,
      endRtl: false,
      showStart: true,
      showEnd: true,
    );
    expect(ltr.start!.x, 10);
    expect(ltr.start!.knobCy, 20 - nvSelectionHandleKnobRadius);
    expect(ltr.end!.x, 52);
    expect(ltr.end!.knobCy, 56 + nvSelectionHandleKnobRadius);

    final rtl = nvComputeSelectionHandles(
      const <NvHighlightRect>[(x: 40, y: 0, width: 60, height: 20)],
      startRtl: true,
      endRtl: true,
      showStart: true,
      showEnd: true,
    );
    expect(rtl.start!.x, 100);
    expect(rtl.end!.x, 40);
  });

  test('NvCanvasTextSelection handles multi-node drag, user_select islands, word/paragraph, Shift+Arrow', () {
    final nodes = <NvSelectableTextNode>[
      const NvSelectableTextNode(nodeId: 2, text: 'Hello world', userSelect: NvUserSelect.text),
      const NvSelectableTextNode(nodeId: 3, text: 'UI Badge', userSelect: NvUserSelect.none),
      const NvSelectableTextNode(nodeId: 4, text: 'TOKEN-42', userSelect: NvUserSelect.all),
      const NvSelectableTextNode(nodeId: 5, text: 'Final line', userSelect: NvUserSelect.text),
    ];
    final sel = NvCanvasTextSelection();

    // Pressing on user_select: none selects nothing.
    sel.beginPress(nodes, 1, 2, timestampUs: 1000, x: 10, y: 10, isTouch: false);
    expect(sel.isActive, isFalse);

    // Pressing on user_select: all selects atomically.
    sel.beginPress(nodes, 2, 3, timestampUs: 2000, x: 10, y: 30, isTouch: false);
    sel.endDrag();
    expect(sel.selectedText(nodes), 'TOKEN-42');

    // Drag across node 0 -> node 3 skips user_select: none node 1.
    sel.beginPress(nodes, 0, 6, timestampUs: 1_000_000, x: 50, y: 5, isTouch: true);
    sel.updateDrag(nodes, 3, 5);
    sel.endDrag();
    expect(sel.selectedText(nodes), 'world\nTOKEN-42\nFinal');
    expect(sel.spanForNode(nodes, 3, dark: false), isNull);
    final firstSpan = sel.spanForNode(nodes, 2, dark: false)!;
    final lastSpan = sel.spanForNode(nodes, 5, dark: false)!;
    expect(firstSpan.showStartHandle, isTrue);
    expect(firstSpan.showEndHandle, isFalse);
    expect(lastSpan.showStartHandle, isFalse);
    expect(lastSpan.showEndHandle, isTrue);

    // Double-click word & triple-click paragraph.
    sel.beginPress(nodes, 0, 1, timestampUs: 2_000_000, x: 5, y: 5, isTouch: false);
    sel.beginPress(nodes, 0, 1, timestampUs: 2_100_000, x: 5, y: 5, isTouch: false);
    expect(sel.selectedText(nodes), 'Hello');
    sel.beginPress(nodes, 0, 1, timestampUs: 2_200_000, x: 5, y: 5, isTouch: false);
    expect(sel.selectedText(nodes), 'Hello world');

    // Select all skips user_select: none.
    expect(sel.selectAll(nodes), isTrue);
    expect(sel.selectedText(nodes), 'Hello world\nTOKEN-42\nFinal line');

    // Shift+ArrowLeft shrinks from end.
    expect(sel.extendShiftKey(nodes, 'ArrowLeft'), isTrue);
    expect(sel.selectedText(nodes), 'Hello world\nTOKEN-42\nFinal lin');

    // Shift+ArrowUp / ArrowDown step across paragraphs cleanly.
    expect(sel.extendShiftKey(nodes, 'ArrowUp'), isTrue);
    expect(sel.selectedText(nodes), 'Hello world\nTOKEN-42');

    // Removing a node by nodeId never triggers out-of-bounds indexing.
    final shrunk = <NvSelectableTextNode>[nodes[0], nodes[2]];
    expect(sel.selectedText(shrunk), 'Hello world\nTOKEN-42');

    // Surrogate-pair emoji & regional-indicator flag pairs never split mid-cluster.
    final emojiNodes = <NvSelectableTextNode>[
      const NvSelectableTextNode(nodeId: 9, text: 'A😀🇩🇪B', userSelect: NvUserSelect.text),
    ];
    final emojiSel = NvCanvasTextSelection();
    emojiSel.beginPress(emojiNodes, 0, 0, timestampUs: 10, x: 0, y: 0, isTouch: false);
    emojiSel.endDrag();
    expect(emojiSel.hasAnchor, isTrue);
    expect(emojiSel.extendShiftKey(emojiNodes, 'ArrowRight'), isTrue);
    expect(emojiSel.selectedText(emojiNodes), 'A');
    expect(emojiSel.extendShiftKey(emojiNodes, 'ArrowRight'), isTrue);
    expect(emojiSel.selectedText(emojiNodes), 'A😀');
    expect(emojiSel.extendShiftKey(emojiNodes, 'ArrowRight'), isTrue);
    expect(emojiSel.selectedText(emojiNodes), 'A😀🇩🇪');
    expect(emojiSel.extendShiftKey(emojiNodes, 'ArrowRight'), isTrue);
    expect(emojiSel.selectedText(emojiNodes), 'A😀🇩🇪B');

    // Touch handle dragging supports crossing inversion cleanly.
    expect(emojiSel.beginHandleDrag(emojiNodes, isStart: true), isTrue);
    expect(emojiSel.updateDrag(emojiNodes, 0, 1), isTrue);
    emojiSel.endDrag();
    expect(emojiSel.selectedText(emojiNodes), '😀🇩🇪B');

    // Hebrew U+05BE MAQAF punctuation is NOT merged as a combining mark into 'א'.
    expect(nvStepGraphemeRight('א־ב', 0), 1);
    expect(nvStepGraphemeRight('א־ב', 1), 2);
    expect(nvStepGraphemeRight('א־ב', 2), 3);
    expect(nvStepGraphemeLeft('א־ב', 3), 2);
    expect(nvStepGraphemeLeft('א־ב', 2), 1);
  });

  testWidgets('NvScenePainter paints text selection highlights and touch handles on canvas', (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 240, 100));
    final label = b.node(const Rect.fromLTWH(16, 20, 200, 60), parent: root);
    b
      ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
      ..str(textShape, label, TextTable.text, 'Hello Flutter\nCanvas selection');
    final painter = NvScenePainter();
    painter.liveSelectionResolver = (nodeId, dark) => nodeId == label
        ? const NvTextHighlightSpan(
            startByte: 0,
            endByte: 19,
            kind: nvTextHighlightKindSelection,
            flags: nvTextHighlightFlagStartHandle | nvTextHighlightFlagEndHandle,
          )
        : null;

    final rgba = (await tester.runAsync(
      () => rasterize(240, 100, (canvas) => painter.paint(canvas, b.tree(), Offset.zero, devicePixelRatio: 1.0)),
    ))!;

    var bluePixels = 0;
    for (var i = 0; i < rgba.length; i += 4) {
      final r = rgba[i];
      final bl = rgba[i + 2];
      final a = rgba[i + 3];
      if (a > 0 && bl > 180 && bl > r + 40) {
        bluePixels++;
      }
    }
    expect(bluePixels, greaterThan(40));
    painter.dispose();
  });

  testWidgets('NvCanvasView pointer drag selection + repaint never re-enters withScene and switches SelectionArea scope on unchanged frame', (tester) async {
    const debugIdShape = TableShape(DebugIdTable.key, DebugIdTable.words, !DebugIdTable.dense, DebugIdTable.defaults);
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 240, 160));
    final areaA = b.node(const Rect.fromLTWH(0, 0, 240, 75), parent: root);
    final labelA = b.node(const Rect.fromLTWH(16, 16, 200, 44), parent: areaA);
    final areaB = b.node(const Rect.fromLTWH(0, 80, 240, 75), parent: root);
    final labelB = b.node(const Rect.fromLTWH(16, 96, 200, 44), parent: areaB);
    b
      ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
      ..str(debugIdShape, areaA, DebugIdTable.slot, 'selection-area')
      ..bits(typographyShape, labelA, TypographyTable.userSelect, NvUserSelect.text)
      ..explicit(typographyShape, labelA, [TypographyTable.userSelect])
      ..str(textShape, labelA, TextTable.text, 'First area selectable')
      ..str(debugIdShape, areaB, DebugIdTable.slot, 'selection-area')
      ..bits(typographyShape, labelB, TypographyTable.userSelect, NvUserSelect.text)
      ..explicit(typographyShape, labelB, [TypographyTable.userSelect])
      ..str(textShape, labelB, TextTable.text, 'Second area isolated');

    final ctrl = _NonReentrantCanvasController(b.build());
    addTearDown(ctrl.dispose);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: Align(alignment: Alignment.topLeft, child: SizedBox(width: 240, height: 160, child: NvCanvasView(controller: ctrl))),
    ));

    // Drag inside Area A -> active selection span on labelA only, zero withScene re-entry on repaint.
    final g1 = await tester.startGesture(const Offset(24, 30));
    await tester.pump();
    await g1.moveTo(const Offset(140, 30));
    await tester.pump();
    await g1.up();
    await tester.pump();
    expect(tester.takeException(), isNull);
    expect(ctrl.canvasSelection.isActive, isTrue);
    expect(ctrl.liveSelectionSpanFor(labelA, false), isNotNull);
    expect(ctrl.liveSelectionSpanFor(labelB, false), isNull);

    // Without publishing another scene frame, drag inside Area B -> scope switches cleanly to Area B.
    final g2 = await tester.startGesture(const Offset(24, 110));
    await tester.pump();
    await g2.moveTo(const Offset(150, 110));
    await tester.pump();
    await g2.up();
    await tester.pump();
    expect(tester.takeException(), isNull);
    expect(ctrl.liveSelectionSpanFor(labelA, false), isNull);
    expect(ctrl.liveSelectionSpanFor(labelB, false), isNotNull);

    // Cmd/Ctrl+A selects only Area B, never leaking back into Area A.
    expect(ctrl.handleSelectionKey('a', nvEventFlagModCtrl), isTrue);
    expect(ctrl.liveSelectionSpanFor(labelA, false), isNull);
    final fullB = ctrl.liveSelectionSpanFor(labelB, false)!;
    expect(fullB.startByte, 0);
    expect(fullB.endByte, 'Second area isolated'.length);
  });
}

final class _NonReentrantCanvasController extends NvSceneCanvasController {
  _NonReentrantCanvasController(SceneReader scene)
      : super(scene: scene, resources: InMemorySceneResources(const <int, (Key64, Uint8List)>{}));
  bool _inTree = false;

  @override
  T withTree<T>(T Function(NvSceneTree tree) read) {
    if (_inTree) {
      throw StateError('withScene is not re-entrant');
    }
    _inTree = true;
    try {
      return super.withTree(read);
    } finally {
      _inTree = false;
    }
  }
}
