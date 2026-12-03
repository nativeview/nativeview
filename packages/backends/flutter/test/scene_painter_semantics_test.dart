import 'dart:typed_data';
import 'dart:ui' as ui;
import 'dart:ui' show Tristate;

import 'package:flutter/foundation.dart' show Listenable;
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';

import 'src/test_support.dart';

const _white = (255, 255, 255, 255);
const _red = (255, 0, 0, 255);
const _blue = (0, 0, 255, 255);
const _green = (0, 255, 0, 255);

void _fill(SceneBuilder b, int node, int color) => b.bits(visualShape, node, VisualTable.background, color);

Future<Uint8List> _paint(SceneBuilder b, {NveScenePainter? painter, Offset origin = Offset.zero}) {
  final p = painter ?? NveScenePainter();
  return rasterize(100, 100, (canvas) => p.paint(canvas, b.tree(), origin));
}

void main() {
  group('NveScenePainter', () {
    test('fills, scroll shift, overflow clip, z-order, display none, and surface origin', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final scroller = b.node(const Rect.fromLTWH(50, 0, 50, 50), parent: root);
      final content = b.node(const Rect.fromLTWH(50, 40, 50, 20), parent: scroller);
      final low = b.node(const Rect.fromLTWH(0, 60, 40, 40), parent: root);
      final high = b.node(const Rect.fromLTWH(0, 60, 40, 40), parent: root);
      final gone = b.node(const Rect.fromLTWH(0, 0, 20, 20), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, content, packRgba(0, 0, 255));
      _fill(b, low, packRgba(0, 255, 0));
      _fill(b, high, packRgba(255, 0, 0));
      _fill(b, gone, packRgba(255, 0, 0));
      b
        ..bits(visualShape, scroller, VisualTable.overflowY, NveOverflow.hidden)
        ..scrollOffset(scroller, 0, 30)
        ..optBits(visualShape, low, VisualTable.zIndex, 1)
        ..boxKind(gone, nveBoxKindNone);
      final px = await _paint(b);
      expect(pixelAt(px, 100, 75, 15), _blue, reason: 'content painted at y - scroll (40 - 30)');
      expect(pixelAt(px, 100, 75, 35), _white, reason: 'content no longer at 30..40');
      expect(pixelAt(px, 100, 75, 55), _white, reason: 'pre-scroll position stays empty');
      expect(pixelAt(px, 100, 20, 80), _green, reason: 'z-index 1 paints over later siblings');
      expect(pixelAt(px, 100, 10, 10), _white, reason: 'display:none is skipped');

      // Without overflow clip and scroll, the content would spill to y = 40..60.
      final shifted = await _paint(b, origin: const Offset(-50, 0));
      expect(pixelAt(shifted, 100, 25, 15), _blue, reason: 'surface origin offsets the whole scene');
    });

    test('opacity, visibility inheritance, border, and transform', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final faded = b.node(const Rect.fromLTWH(0, 0, 20, 20), parent: root);
      final hiddenParent = b.node(const Rect.fromLTWH(20, 0, 20, 20), parent: root);
      final hiddenChild = b.node(const Rect.fromLTWH(20, 0, 20, 20), parent: hiddenParent);
      final shownChild = b.node(const Rect.fromLTWH(40, 0, 20, 20), parent: hiddenParent);
      final bordered = b.node(const Rect.fromLTWH(0, 40, 40, 40), parent: root);
      final moved = b.node(const Rect.fromLTWH(0, 0, 10, 10), parent: root);
      final invisible = b.node(const Rect.fromLTWH(60, 0, 20, 20), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, faded, packRgba(0, 0, 0));
      _fill(b, hiddenParent, packRgba(255, 0, 0));
      _fill(b, hiddenChild, packRgba(255, 0, 0));
      _fill(b, shownChild, packRgba(0, 255, 0));
      _fill(b, moved, packRgba(0, 0, 255));
      _fill(b, invisible, packRgba(255, 0, 0));
      b
        ..f32(visualShape, faded, VisualTable.opacity, 0.5)
        ..bits(visualShape, hiddenParent, VisualTable.visibility, NveVisibility.hidden)
        ..bits(visualShape, shownChild, VisualTable.visibility, NveVisibility.visible)
        ..f32(visualShape, bordered, VisualTable.borderWidth, 4)
        ..bits(visualShape, bordered, VisualTable.borderColor, packRgba(255, 0, 0))
        ..f32(transformShape, moved, TransformTable.translateX, 80)
        ..f32(transformShape, moved, TransformTable.translateY, 80)
        ..f32(visualShape, invisible, VisualTable.opacity, 0);
      final px = await _paint(b);
      final (r, g, bl, _) = pixelAt(px, 100, 10, 10);
      expect([r, g, bl].every((c) => c > 100 && c < 155), isTrue, reason: '50% black over white ($r,$g,$bl)');
      expect(pixelAt(px, 100, 30, 10), _white, reason: 'hidden parent and inheriting child');
      expect(pixelAt(px, 100, 50, 10), _green, reason: 'visible child of a hidden parent');
      expect(pixelAt(px, 100, 1, 60), _red, reason: 'border stroke');
      expect(pixelAt(px, 100, 20, 60), _white, reason: 'border interior');
      expect(pixelAt(px, 100, 85, 85), _blue, reason: 'translated');
      expect(pixelAt(px, 100, 5, 5), isNot(_blue), reason: 'not at its layout origin');
      expect(pixelAt(px, 100, 70, 10), _white, reason: 'opacity 0 skips the subtree');
    });

    testWidgets('text and text-input placeholder use inherited typography', (tester) async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final label = b.node(const Rect.fromLTWH(0, 0, 100, 20), parent: root);
      final input = b.node(const Rect.fromLTWH(0, 50, 100, 40), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      b
        ..explicit(typographyShape, root, [TypographyTable.color, TypographyTable.fontSize])
        ..bits(typographyShape, root, TypographyTable.color, packRgba(255, 0, 0))
        ..f32(typographyShape, root, TypographyTable.fontSize, 10)
        ..str(textShape, label, TextTable.text, 'MM')
        ..str(textInputShape, input, TextInputTable.placeholder, 'Search');
      final px = (await tester.runAsync(() => _paint(b)))!;
      expect(pixelAt(px, 100, 3, 5), _red, reason: 'Ahem glyph box in the inherited color');
      expect(pixelAt(px, 100, 40, 5), _white, reason: 'two 10pt glyphs end at x = 20');
      // Vertically centered: top = (40 - 10 * 1.35) / 2 = 13.25 → glyph rows 63..73.
      expect(pixelAt(px, 100, 3, 58), _white);
      final (r, g, bl, _) = pixelAt(px, 100, 3, 68);
      expect((r, g, bl) != (255, 255, 255) && bl > r, isTrue, reason: 'placeholder slate color ($r,$g,$bl)');
    });

    testWidgets('multi-run paragraph paints per-run colors and skips inline children as boxes', (tester) async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final para = b.node(const Rect.fromLTWH(0, 0, 100, 20), parent: root);
      // Inline child carries a solid green background that must NOT be painted as a separate box.
      final childRed = b.node(const Rect.fromLTWH(0, 50, 100, 50), parent: para, inline: true);
      final childBlue = b.node(const Rect.fromLTWH(0, 50, 100, 50), parent: para, inline: true);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, childRed, packRgba(0, 255, 0));
      b.paragraph(para, 'MMNN', [
        (textOff: 0, textLen: 2, nodeId: childRed, color: packRgba(255, 0, 0), background: 0, fontSize: 10.0, fontWeight: 400, runFlags: 0),
        (textOff: 2, textLen: 2, nodeId: childBlue, color: packRgba(0, 0, 255), background: 0, fontSize: 10.0, fontWeight: 400, runFlags: 0),
      ]);
      final tree = b.tree();
      expect(tree.paintOrder(para), isEmpty, reason: 'paragraph root skips inline box children');
      final px = (await tester.runAsync(() => _paint(b)))!;
      expect(pixelAt(px, 100, 5, 5), _red, reason: 'first run painted red');
      expect(pixelAt(px, 100, 25, 5), _blue, reason: 'second run painted blue');
      expect(pixelAt(px, 100, 50, 75), _white, reason: 'inline descendant box not painted separately');
      final sem = NveCanvasSemanticsAssembler().build(tree, const Rect.fromLTWH(0, 0, 100, 100), (_, __) {});
      expect(sem.map((n) => n.label), contains('MMNN'));
    });

    test('128-slot table painter dispatch handles plain nodes, primary_slot fast path, all 4 mask words, multi-plugin order, and epoch rebinding', () async {
      final log = <String>[];
      final slotSpecs = <(int, _RecordingPainter)>[
        (0, _RecordingPainter('s0', log, fill: packRgba(255, 0, 0))),
        (31, _RecordingPainter('s31', log)),
        (32, _RecordingPainter('s32', log)),
        (63, _RecordingPainter('s63', log)),
        (64, _RecordingPainter('s64', log)),
        (95, _RecordingPainter('s95', log)),
        (96, _RecordingPainter('s96', log)),
        (127, _RecordingPainter('s127', log, fill: packRgba(0, 0, 255))),
      ];
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final plain = b.node(const Rect.fromLTWH(0, 0, 10, 10), parent: root);
      final primaryNode = b.node(const Rect.fromLTWH(10, 10, 20, 20), parent: root);
      final nonPrimarySingle = b.node(const Rect.fromLTWH(40, 10, 20, 20), parent: root);
      final multiNode = b.node(const Rect.fromLTWH(10, 40, 20, 20), parent: root);
      for (final (slot, p) in slotSpecs) {
        b.pinSlot(TableShape(p.tableKey, 1, true, const [0]), slot);
      }
      _fill(b, plain, packRgba(255, 255, 255));
      for (final (slot, p) in slotSpecs) {
        final shape = TableShape(p.tableKey, 1, true, const [0]);
        if (slot == 0) {
          b
            ..bits(shape, primaryNode, _RecordingPainter.tagField, 10)
            ..primarySlot(primaryNode, 0);
        }
        if (slot == 127) {
          b.bits(shape, nonPrimarySingle, _RecordingPainter.tagField, 20);
        }
        b.bits(shape, multiNode, _RecordingPainter.tagField, slot + 100);
      }

      final painter = NveScenePainter(tablePainters: [for (final (_, p) in slotSpecs) p]);
      final px = await rasterize(100, 100, (c) => painter.paint(c, b.tree(sceneEpoch: 1), Offset.zero));
      expect(pixelAt(px, 100, 20, 20), _red, reason: 'primary_slot fast path painted slot 0');
      expect(pixelAt(px, 100, 50, 20), _blue, reason: 'single-bit slot 127 (word 3 bit 31) painted');
      expect(pixelAt(px, 100, 20, 50), _blue, reason: 'multi-plugin node painted in registration order (s127 last)');
      expect(log, [
        's0@$primaryNode:10',
        's127@$nonPrimarySingle:20',
        's0@$multiNode:100',
        's31@$multiNode:131',
        's32@$multiNode:132',
        's63@$multiNode:163',
        's64@$multiNode:164',
        's95@$multiNode:195',
        's96@$multiNode:196',
        's127@$multiNode:227',
      ]);

      // Warm frame (same epoch & layout) reuses resolved slots without re-scanning.
      log.clear();
      await rasterize(100, 100, (c) => painter.paint(c, b.tree(frameId: const Key64(2, 0), sceneEpoch: 1), Offset.zero));
      expect(log, hasLength(10));

      // New epoch reassigning slot 0 -> slot 99 re-resolves cleanly.
      final b2 = SceneBuilder();
      final root2 = b2.node(const Rect.fromLTWH(0, 0, 100, 100));
      final movedNode = b2.node(const Rect.fromLTWH(0, 0, 20, 20), parent: root2);
      final movedShape = TableShape(slotSpecs.first.$2.tableKey, 1, true, const [0]);
      b2
        ..pinSlot(movedShape, 99)
        ..bits(movedShape, movedNode, _RecordingPainter.tagField, 77)
        ..primarySlot(movedNode, 99);
      log.clear();
      await rasterize(100, 100, (c) => painter.paint(c, b2.tree(frameId: const Key64(3, 0), sceneEpoch: 2), Offset.zero));
      expect(log, ['s0@$movedNode:77']);
      painter.dispose();
    });

    test('128-slot dispatch: duplicate keys rejected, non-monotonic registration order, same-epoch layoutHash rebind, primary_slot + second plugin, and single-bit words 0..3', () async {
      final log = <String>[];
      final dupA = _RecordingPainter('dup', log);
      final dupB = _RecordingPainter('dup', log);
      expect(() => NveScenePainter(tablePainters: [dupA, dupB]), throwsArgumentError);

      final layerDupA = _RecordingLayerPainter('ldup', log);
      final layerDupB = _RecordingLayerPainter('ldup', log);
      expect(() => NveScenePainter(layerPainters: [layerDupA, layerDupB]), throwsArgumentError);

      // Non-monotonic slot registration: slot 96 registered BEFORE slot 2, plus slots 31, 63, 95, 127.
      final p96 = _RecordingPainter('s96', log);
      final p2 = _RecordingPainter('s2', log);
      final p31 = _RecordingPainter('s31', log);
      final p63 = _RecordingPainter('s63', log);
      final p95 = _RecordingPainter('s95', log);
      final p127 = _RecordingPainter('s127', log);

      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final nonMonoNode = b.node(const Rect.fromLTWH(0, 0, 10, 10), parent: root);
      final primaryPlusSecond = b.node(const Rect.fromLTWH(10, 0, 10, 10), parent: root);
      final word0Single = b.node(const Rect.fromLTWH(20, 0, 10, 10), parent: root);
      final word1Single = b.node(const Rect.fromLTWH(30, 0, 10, 10), parent: root);
      final word2Single = b.node(const Rect.fromLTWH(40, 0, 10, 10), parent: root);
      final word3Single = b.node(const Rect.fromLTWH(50, 0, 10, 10), parent: root);

      final sh96 = TableShape(p96.tableKey, 1, true, const [0]);
      final sh2 = TableShape(p2.tableKey, 1, true, const [0]);
      final sh31 = TableShape(p31.tableKey, 1, true, const [0]);
      final sh63 = TableShape(p63.tableKey, 1, true, const [0]);
      final sh95 = TableShape(p95.tableKey, 1, true, const [0]);
      final sh127 = TableShape(p127.tableKey, 1, true, const [0]);
      b
        ..pinSlot(sh96, 96)
        ..pinSlot(sh2, 2)
        ..pinSlot(sh31, 31)
        ..pinSlot(sh63, 63)
        ..pinSlot(sh95, 95)
        ..pinSlot(sh127, 127)
        // Non-monotonic: both slot 2 and slot 96 attached; p96 registered before p2 so s96 fires first.
        ..bits(sh2, nonMonoNode, _RecordingPainter.tagField, 1)
        ..bits(sh96, nonMonoNode, _RecordingPainter.tagField, 2)
        // primary_slot points at registered slot 2, alongside second registered plugin slot 96.
        ..bits(sh2, primaryPlusSecond, _RecordingPainter.tagField, 3)
        ..bits(sh96, primaryPlusSecond, _RecordingPainter.tagField, 4)
        ..primarySlot(primaryPlusSecond, 2)
        // Individual single-bit extraction across all 4 words (slots 31, 63, 95, 127; primary_slot unset).
        ..bits(sh31, word0Single, _RecordingPainter.tagField, 31)
        ..bits(sh63, word1Single, _RecordingPainter.tagField, 63)
        ..bits(sh95, word2Single, _RecordingPainter.tagField, 95)
        ..bits(sh127, word3Single, _RecordingPainter.tagField, 127);

      final painter = NveScenePainter(tablePainters: [p96, p2, p31, p63, p95, p127]);
      // updatePainters rejects duplicates atomically without corrupting registered painters.
      expect(() => painter.updatePainters(tablePainters: [dupA, dupB]), throwsArgumentError);

      await rasterize(100, 100, (c) => painter.paint(c, b.tree(sceneEpoch: 5), Offset.zero));
      expect(log, [
        's96@$nonMonoNode:2',
        's2@$nonMonoNode:1',
        's96@$primaryPlusSecond:4',
        's2@$primaryPlusSecond:3',
        's31@$word0Single:31',
        's63@$word1Single:63',
        's95@$word2Single:95',
        's127@$word3Single:127',
      ]);

      // Same-epoch tableLayoutHash change (sceneEpoch stays 5, p96 moves from slot 96 to slot 7).
      final bSameEpoch = SceneBuilder();
      final root2 = bSameEpoch.node(const Rect.fromLTWH(0, 0, 100, 100));
      final moved = bSameEpoch.node(const Rect.fromLTWH(0, 0, 10, 10), parent: root2);
      bSameEpoch
        ..pinSlot(sh96, 7)
        ..bits(sh96, moved, _RecordingPainter.tagField, 88)
        ..primarySlot(moved, 7);
      log.clear();
      await rasterize(100, 100, (c) => painter.paint(c, bSameEpoch.tree(frameId: const Key64(2, 0), sceneEpoch: 5), Offset.zero));
      expect(log, ['s96@$moved:88']);
      painter.dispose();
    });

    test('NveSlotDispatch rebinds NveTableLayerPainter on same-epoch tableLayoutHash and epoch changes', () {
      final log = <String>[];
      final lHigh = _RecordingLayerPainter('high', log);
      final lLow = _RecordingLayerPainter('low', log);
      final shHigh = TableShape(lHigh.tableKey, 1, true, const [0]);
      final shLow = TableShape(lLow.tableKey, 1, true, const [0]);
      final painter = NveScenePainter(layerPainters: [lHigh, lLow]);

      void runFrame(SceneBuilder sb, int frame, int epoch) {
        final layer = OffsetLayer();
        final pc = _TestPaintingContext(layer, const Rect.fromLTWH(0, 0, 100, 100));
        painter.paintWithContext(pc, sb.tree(frameId: Key64(frame, 0), sceneEpoch: epoch), Offset.zero);
        pc.finish();
      }

      // Frame 1 (epoch 1): lHigh at slot 100, lLow at slot 5 -> registration order (high before low).
      final b1 = SceneBuilder();
      final r1 = b1.node(const Rect.fromLTWH(0, 0, 100, 100));
      final n1 = b1.node(const Rect.fromLTWH(0, 0, 20, 20), parent: r1);
      b1
        ..pinSlot(shHigh, 100)
        ..pinSlot(shLow, 5)
        ..bits(shLow, n1, _RecordingLayerPainter.tagField, 1)
        ..bits(shHigh, n1, _RecordingLayerPainter.tagField, 2);
      runFrame(b1, 1, 1);
      expect(log, ['L:high@$n1:2', 'L:low@$n1:1']);

      // Frame 2 (same epoch 1, layoutHash changed): lHigh moved to slot 40.
      final b2 = SceneBuilder();
      final r2 = b2.node(const Rect.fromLTWH(0, 0, 100, 100));
      final n2 = b2.node(const Rect.fromLTWH(0, 0, 20, 20), parent: r2);
      b2
        ..pinSlot(shHigh, 40)
        ..bits(shHigh, n2, _RecordingLayerPainter.tagField, 9)
        ..primarySlot(n2, 40);
      log.clear();
      runFrame(b2, 2, 1);
      expect(log, ['L:high@$n2:9']);

      // Frame 3 (new epoch 2): lLow moved to slot 120.
      final b3 = SceneBuilder();
      final r3 = b3.node(const Rect.fromLTWH(0, 0, 100, 100));
      final n3 = b3.node(const Rect.fromLTWH(0, 0, 20, 20), parent: r3);
      b3
        ..pinSlot(shLow, 120)
        ..bits(shLow, n3, _RecordingLayerPainter.tagField, 15);
      log.clear();
      runFrame(b3, 3, 2);
      expect(log, ['L:low@$n3:15']);
      painter.dispose();
    });

    testWidgets('inline encoded image bytes (ImageSrc::EncodedBytes) decode and paint', (tester) async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final img = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
      final imageShape = TableShape(ImageTable.key, ImageTable.words, !ImageTable.dense, ImageTable.defaults);
      b
        ..bits(imageShape, img, ImageTable.src, 9)
        ..bits(imageShape, img, ImageTable.fit, NveImageFit.fill);
      final png = makeSolidPngBytes(0, 0, 255, width: 4, height: 4);
      final resources = _Resources({9: (imageSrcResourceKind, _imageSrcBytes(1, png))});
      final painter = NveScenePainter();
      var decoded = 0;
      await tester.runAsync(() async {
        final first = await rasterize(100, 100,
            (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: resources, onImageLoaded: () => decoded++));
        expect(pixelAt(first, 100, 20, 20).$4, 0, reason: 'decode pending on the first paint');
        for (var i = 0; i < 50 && decoded == 0; i++) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(decoded, 1);
        final second = await rasterize(100, 100,
            (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: resources, onImageLoaded: () => decoded++));
        expect(pixelAt(second, 100, 20, 20), _blue);
        expect(painter.imageCache.length, 1);
      });
      expect(decoded, 1, reason: 'one decode, one callback across paints');
      painter.dispose();
    });

    testWidgets('a resource id rewritten with equal-length bytes re-decodes; failures do not stick', (tester) async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final img = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
      final imageShape = TableShape(ImageTable.key, ImageTable.words, !ImageTable.dense, ImageTable.defaults);
      b
        ..bits(imageShape, img, ImageTable.src, 9)
        ..bits(imageShape, img, ImageTable.fit, NveImageFit.fill);
      Uint8List payload(Uint8List encoded) => _imageSrcBytes(1, encoded);
      final blue = makeSolidPngBytes(0, 0, 255, width: 4, height: 4);
      final green = makeSolidPngBytes(0, 255, 0, width: 4, height: 4);
      expect(green.length, blue.length, reason: 'same byte length: an (id, length) key would collide');
      final resources = _Resources({9: (imageSrcResourceKind, payload(Uint8List.fromList(List<int>.filled(blue.length, 7))))});
      final painter = NveScenePainter();
      var decoded = 0;
      await tester.runAsync(() async {
        Future<(int, int, int, int)> paintFrame(int frame, List<int> dirty, {int epoch = 0}) async {
          final tree = b.tree(frameId: Key64(frame, 0), dirtyResources: dirty, sceneEpoch: epoch);
          final before = decoded;
          await rasterize(100, 100,
              (canvas) => painter.paint(canvas, tree, Offset.zero, resources: resources, onImageLoaded: () => decoded++));
          // Settle the decode the first paint may have started (a failing one never calls back).
          for (var j = 0; j < 30 && decoded == before; j++) {
            await Future<void>.delayed(const Duration(milliseconds: 10));
          }
          final px = await rasterize(100, 100,
              (canvas) => painter.paint(canvas, tree, Offset.zero, resources: resources, onImageLoaded: () => decoded++));
          return pixelAt(px, 100, 20, 20);
        }

        expect((await paintFrame(1, [])).$4, 0, reason: 'garbage bytes fail to decode');
        resources.map[9] = (imageSrcResourceKind, payload(blue));
        expect(await paintFrame(2, [9]), _blue, reason: 'rewritten id decodes despite the earlier failure');
        resources.map[9] = (imageSrcResourceKind, payload(green));
        expect(await paintFrame(3, [9]), _green, reason: 'equal-length rewrite re-decodes');
        expect(painter.imageCache.length, 1, reason: 'the superseded decode was evicted on invalidation');
        expect(await paintFrame(4, []), _green, reason: 'clean frame keeps the decode');
        resources.map[9] = (imageSrcResourceKind, payload(blue));
        expect(await paintFrame(6, []), _blue, reason: 'frame gap (missed dirty list) re-decodes');
        resources.map[9] = (imageSrcResourceKind, payload(green));
        expect(await paintFrame(7, [], epoch: 1), _green, reason: 'new scene epoch re-decodes');
      });
      painter.dispose();
    });

    testWidgets('a painter shared by two sessions never aliases their resource ids', (tester) async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final img = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
      final imageShape = TableShape(ImageTable.key, ImageTable.words, !ImageTable.dense, ImageTable.defaults);
      b
        ..bits(imageShape, img, ImageTable.src, 9)
        ..bits(imageShape, img, ImageTable.fit, NveImageFit.fill);
      Uint8List payload(Uint8List encoded) => _imageSrcBytes(1, encoded);
      // Same resource id, same epoch, consecutive frame ids: only the source tells them apart.
      final a = _Resources({9: (imageSrcResourceKind, payload(makeSolidPngBytes(0, 0, 255, width: 4, height: 4)))});
      final other = _Resources({9: (imageSrcResourceKind, payload(makeSolidPngBytes(0, 255, 0, width: 4, height: 4)))});
      final painter = NveScenePainter();
      await tester.runAsync(() async {
        Future<(int, int, int, int)> paintWith(_Resources r, int frame) async {
          final tree = b.tree(frameId: Key64(frame, 0));
          var done = false;
          await rasterize(100, 100, (c) => painter.paint(c, tree, Offset.zero, resources: r, onImageLoaded: () => done = true));
          for (var j = 0; j < 30 && !done; j++) {
            await Future<void>.delayed(const Duration(milliseconds: 10));
          }
          return pixelAt(await rasterize(100, 100, (c) => painter.paint(c, tree, Offset.zero, resources: r)), 100, 20, 20);
        }

        expect(await paintWith(a, 1), _blue);
        expect(await paintWith(other, 2), _green, reason: 'a following frame of another source is not a follow-up');
        expect(await paintWith(a, 3), _blue);
      });
      painter.dispose();
    });

    test('a throwing table painter leaves the canvas balanced', () {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 10, 10));
      final kid = b.node(const Rect.fromLTWH(0, 0, 10, 10), parent: root);
      b
        ..f32(visualShape, root, VisualTable.opacity, 0.5)
        ..bits(visualShape, root, VisualTable.overflowX, NveOverflow.hidden)
        ..bits(TableShape(_Throwing.key, 1, true, const [0]), kid, FieldSpec(0, FieldKind.u32), 1);
      final recorder = ui.PictureRecorder();
      final canvas = Canvas(recorder);
      final painter = NveScenePainter(tablePainters: [_Throwing()]);
      expect(() => painter.paint(canvas, b.tree(), Offset.zero), throwsStateError);
      expect(canvas.getSaveCount(), 1);
      recorder.endRecording().dispose();
    });

    test('image source payloads decode', () {
      expect((decodeImageSource(_imageSrcBytes(0, 'https://x/a.png'.codeUnits)) as NveImageUrl).uri, 'https://x/a.png');
      expect((decodeImageSource(_imageSrcBytes(0, [])) as NveImageUrl).uri, '', reason: 'empty URL is valid');
      expect((decodeImageSource(_imageSrcBytes(1, [1, 2, 3])) as NveImageBytes).bytes, [1, 2, 3]);
      expect((decodeImageSource(_imageSrcBytes(1, [])) as NveImageBytes).bytes, isEmpty,
          reason: 'empty EncodedBytes [1, 0] decodes as valid empty NveImageBytes');
      expect(decodeImageSource(_imageSrcBytes(2, [1])), isNull, reason: 'unknown tag');
      expect(decodeImageSource(_imageSrcBytes(0, [0xC3])), isNull, reason: 'invalid UTF-8');
      final badPadBytes = Uint8List.fromList(_imageSrcBytes(1, [1, 2, 3]))..[11] = 1;
      expect(decodeImageSource(badPadBytes), isNull, reason: 'non-zero pad byte (EncodedBytes)');
      final badPadUrl = Uint8List.fromList(_imageSrcBytes(0, [0x61]))..[10] = 1;
      expect(decodeImageSource(badPadUrl), isNull, reason: 'non-zero pad byte (Url)');
      expect(decodeImageSource(Uint8List.fromList([0, 0, 0, 0, 9, 0, 0, 0, 1, 0, 0, 0])), isNull, reason: 'truncated');
      expect(decodeImageSource(Uint8List.fromList([..._imageSrcBytes(0, [0x61]), 0, 0, 0, 0])), isNull,
          reason: 'trailing bytes');
      expect(decodeImageSource(Uint8List.fromList([0, 1, 0, 0, 0, 0x61])), isNull, reason: 'legacy 5-byte layout');
      expect(decodeImageSource(Uint8List(0)), isNull);
    });

    test('FlatResource kind validation rejects mismatched kinds and skips empty EncodedBytes', () async {
      final foreignKind = constId('nve.res.foreign_test');
      final colliding = Uint8List.fromList([1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
      final bluePngSrc = _imageSrcBytes(1, makeSolidPngBytes(0, 0, 255, width: 4, height: 4));
      final resources = _Resources({
        1: (foreignKind, colliding),
        2: (imageSrcResourceKind, colliding),
        4: (foreignKind, bluePngSrc),
        5: (imageSrcResourceKind, _imageSrcBytes(1, [])),
      });
      expect(resources.payload(1, expectedKind: imageSrcResourceKind), isNull,
          reason: 'foreign payload rejected by ImageSrc lookup');
      expect(resources.payload(2, expectedKind: foreignKind), isNull,
          reason: 'ImageSrc payload rejected by foreign lookup');

      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final badImage = b.node(const Rect.fromLTWH(50, 0, 50, 50), parent: root);
      final emptyImage = b.node(const Rect.fromLTWH(0, 50, 50, 50), parent: root);
      final imageShape = TableShape(ImageTable.key, ImageTable.words, !ImageTable.dense, ImageTable.defaults);
      b
        ..bits(imageShape, badImage, ImageTable.src, 4)
        ..bits(imageShape, emptyImage, ImageTable.src, 5);
      final painter = NveScenePainter();
      final px = await rasterize(100, 100, (c) => painter.paint(c, b.tree(), Offset.zero, resources: resources));
      expect(pixelAt(px, 100, 75, 25).$4, 0, reason: 'ImageSrc bytes tagged with foreign kind must not paint image');
      expect(pixelAt(px, 100, 25, 75).$4, 0, reason: 'empty EncodedBytes skips decoding cleanly');
      expect(painter.imageCache.length, 0);
      painter.dispose();
    });
  });

  group('NveCanvasSemanticsAssembler', () {
    test('roles, labels, states, clipping, hidden subtrees, and tap routing', () {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 200, 200));
      final button = b.node(const Rect.fromLTWH(0, 0, 100, 40), parent: root);
      final heading = b.node(const Rect.fromLTWH(0, 40, 100, 40), parent: root);
      final password = b.node(const Rect.fromLTWH(0, 80, 100, 40), parent: root);
      final hidden = b.node(const Rect.fromLTWH(100, 0, 100, 40), parent: root);
      final hiddenKid = b.node(const Rect.fromLTWH(100, 0, 100, 40), parent: hidden);
      final clipper = b.node(const Rect.fromLTWH(100, 100, 50, 50), parent: root);
      final outside = b.node(const Rect.fromLTWH(100, 160, 50, 20), parent: clipper);
      final toggle = b.node(const Rect.fromLTWH(100, 40, 50, 20), parent: root);
      final decorative = b.node(const Rect.fromLTWH(150, 40, 50, 20), parent: root);
      final transparent = b.node(const Rect.fromLTWH(0, 120, 50, 20), parent: root);
      final invisibleParent = b.node(const Rect.fromLTWH(0, 140, 100, 40), parent: root);
      final shown = b.node(const Rect.fromLTWH(0, 160, 50, 20), parent: invisibleParent);
      b
        ..events(interactionShape, button, InteractionTable.eventsWord, NveInteractionEventSet.press)
        ..str(textShape, button, TextTable.text, 'Save')
        ..optBits(a11yShape, heading, AccessibilityTable.role, NveAriaRole.heading)
        ..optBits(a11yShape, heading, AccessibilityTable.live, NveAriaLive.off)
        ..str(textShape, heading, TextTable.text, 'Settings')
        ..str(textInputShape, password, TextInputTable.value, 'héllo')
        ..bits(textInputShape, password, TextInputTable.secure, 1)
        ..str(textInputShape, password, TextInputTable.placeholder, 'Password')
        ..bits(a11yShape, hidden, AccessibilityTable.hidden, 1)
        ..str(textShape, hiddenKid, TextTable.text, 'secret')
        ..bits(visualShape, clipper, VisualTable.overflowX, NveOverflow.hidden)
        ..str(textShape, outside, TextTable.text, 'clipped')
        ..optBits(a11yShape, toggle, AccessibilityTable.role, NveAriaRole.switchValue)
        ..optBits(a11yShape, toggle, AccessibilityTable.checked, NveAriaTriState.trueValue)
        ..optBits(a11yShape, toggle, AccessibilityTable.live, NveAriaLive.polite)
        ..str(a11yShape, toggle, AccessibilityTable.label, 'Wi-Fi')
        ..optBits(a11yShape, decorative, AccessibilityTable.role, NveAriaRole.presentation)
        ..str(textShape, decorative, TextTable.text, 'ornament')
        ..f32(visualShape, transparent, VisualTable.opacity, 0)
        ..str(textShape, transparent, TextTable.text, 'faded out')
        ..bits(visualShape, invisibleParent, VisualTable.visibility, NveVisibility.hidden)
        ..str(textShape, invisibleParent, TextTable.text, 'invisible')
        ..bits(visualShape, shown, VisualTable.visibility, NveVisibility.visible)
        ..str(textShape, shown, TextTable.text, 'visible again');
      final taps = <(int, Offset)>[];
      final asm = NveCanvasSemanticsAssembler();
      final nodes = asm.build(b.tree(), const Rect.fromLTWH(0, 0, 200, 200), (id, c) => taps.add((id, c)));
      final data = {for (final n in nodes) n.getSemanticsData().label: n.getSemanticsData()};
      expect(data.keys, ['Save', 'Settings', 'Password', 'Wi-Fi', 'visible again'],
          reason: 'aria-hidden, presentation, clipped, opacity 0, and visibility:hidden are not exposed');
      expect(data['Save']!.flagsCollection.isButton, isTrue);
      expect(data['Save']!.rect, const Rect.fromLTWH(0, 0, 100, 40));
      expect(data['Settings']!.flagsCollection.isHeader, isTrue);
      expect(data['Settings']!.flagsCollection.isLiveRegion, isFalse);
      expect(data['Settings']!.hasAction(SemanticsAction.tap), isFalse);
      expect(data['Password']!.flagsCollection.isTextField, isTrue);
      expect(data['Password']!.value, '•••••', reason: 'secure value masked per code point');
      expect(data['Wi-Fi']!.flagsCollection.isToggled, Tristate.isTrue);
      expect(data['Wi-Fi']!.flagsCollection.isLiveRegion, isTrue);
      final saveNode = nodes.first;
      expect(saveNode.getSemanticsData().hasAction(SemanticsAction.tap), isTrue);
      asm.build(b.tree(), const Rect.fromLTWH(0, 0, 200, 200), (id, c) => taps.add((id, c)));
      final again = asm.build(b.tree(), const Rect.fromLTWH(0, 0, 200, 200), (id, c) => taps.add((id, c)));
      expect(identical(again.first, saveNode), isTrue, reason: 'stable SemanticsNode per NodeId');
      expect(taps, isEmpty);
      expect(asm.build(NveSceneTree(SceneBuilder().build()), Rect.zero, (_, __) {}), isEmpty);
    });
  });
}

final class _RecordingPainter implements NveTablePainter {
  _RecordingPainter(this.label, this.log, {this.fill}) : tableKey = constId('test.slot.$label');

  static final FieldSpec tagField = FieldSpec(0, FieldKind.u32);

  final String label;
  final List<String> log;
  final int? fill;

  @override
  final Key64 tableKey;

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    log.add('$label@$index:${table.u32(row, tagField)}');
    if (fill case final c?) {
      ctx.canvas.drawRect(rect, Paint()..color = nveColor(c));
    }
  }
}

final class _RecordingLayerPainter implements NveTableLayerPainter {
  _RecordingLayerPainter(this.label, this.log) : tableKey = constId('test.layer.$label');

  static final FieldSpec tagField = FieldSpec(0, FieldKind.u32);

  final String label;
  final List<String> log;

  @override
  final Key64 tableKey;

  @override
  Listenable? get repaint => null;

  @override
  void paintLayer(PaintingContext context, NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    log.add('L:$label@$index:${table.u32(row, tagField)}');
  }
}

final class _TestPaintingContext extends PaintingContext {
  _TestPaintingContext(super.containerLayer, super.estimatedBounds);

  void finish() => stopRecordingIfNeeded();
}

final class _Throwing implements NveTablePainter {
  static final Key64 key = constId('test.throwing');

  @override
  Key64 get tableKey => key;

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) =>
      throw StateError('table painter failure');
}

typedef _Resources = InMemorySceneResources;

Uint8List _imageSrcBytes(int tag, List<int> bytes) {
  final hdr = ByteData(8)
    ..setUint32(0, tag, Endian.little)
    ..setUint32(4, bytes.length, Endian.little);
  final pad = (4 - (bytes.length & 3)) & 3;
  return Uint8List.fromList([
    ...hdr.buffer.asUint8List(),
    ...bytes,
    ...List<int>.filled(pad, 0),
  ]);
}
