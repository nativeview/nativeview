import 'dart:typed_data';
import 'dart:ui' show PictureRecorder;

import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter/src/scene_text_keys.dart';

import 'src/support.dart';

void main() {
  group('NvParagraphKey & per-run fontVariations', () {
    test('NvParagraphKey distinguishes two different resource IDs that share version == 1', () {
      const NvRunKey runA = ('Hello', 0xFF000000, 0, 16.0, 400, false, null, 0.0, 0.0, 0, 0, false, 10, 1);
      const NvRunKey runB = ('Hello', 0xFF000000, 0, 16.0, 400, false, null, 0.0, 0.0, 0, 0, false, 20, 1);
      const NvRunKey runPlain = ('Hello', 0xFF000000, 0, 16.0, 400, false, null, 0.0, 0.0, 0, 0, false, 0, 0);

      final kResA = NvParagraphKey([runPlain], TextAlign.start, TextDirection.ltr, null, 200.0, 10, 1);
      final kResB = NvParagraphKey([runPlain], TextAlign.start, TextDirection.ltr, null, 200.0, 20, 1);
      expect(kResA == kResB, isFalse, reason: 'distinct paragraph fontVariationsResId at version == 1 must not collide');
      expect(kResA.hashCode == kResB.hashCode, isFalse);

      final kRunA = NvParagraphKey([runA], TextAlign.start, TextDirection.ltr, null, 200.0, 10, 1);
      final kRunB = NvParagraphKey([runB], TextAlign.start, TextDirection.ltr, null, 200.0, 10, 1);
      expect(kRunA == kRunB, isFalse, reason: 'distinct per-run fontVariationsResId at version == 1 must not collide');
    });

    test('NvRunKey.toSpan decodes per-run fontVariations and honors explicit 0 resets', () {
      final res = InMemorySceneResources(<int, (Key64, Uint8List)>{
        10: (TypographyTable.fontVariationsResourceKind, encodeFontVariations(const [('wght', 300.0)])),
        20: (TypographyTable.fontVariationsResourceKind, encodeFontVariations(const [('wght', 800.0), ('wdth', 125.0)])),
      });
      const NvRunKey rInherit = ('Base ', 0xFF000000, 0, 16.0, 400, false, null, 0.0, 0.0, 0, 0, false, 10, 1);
      const NvRunKey rOverride = ('Bold ', 0xFF000000, 0, 16.0, 400, false, null, 0.0, 0.0, 0, 0, false, 20, 1);
      const NvRunKey rReset = ('Plain', 0xFF000000, 0, 16.0, 400, false, null, 0.0, 0.0, 0, 0, false, 0, 0);

      expect(rInherit.toSpan(nvDecodeFontVariations(rInherit.$13, res)).style?.fontVariations, const [FontVariation('wght', 300.0)]);
      expect(
        rOverride.toSpan(nvDecodeFontVariations(rOverride.$13, res)).style?.fontVariations,
        const [FontVariation('wdth', 125.0), FontVariation('wght', 800.0)],
      );
      expect(rReset.toSpan(nvDecodeFontVariations(rReset.$13, res)).style?.fontVariations, isNull, reason: 'explicit 0 resets inline span to normal');
    });

    test('NvScenePainter paints multi-run paragraph with per-run variations and switches resource IDs at version 1', () {
      final res = InMemorySceneResources(<int, (Key64, Uint8List)>{
        10: (TypographyTable.fontVariationsResourceKind, encodeFontVariations(const [('wght', 300.0)])),
        20: (TypographyTable.fontVariationsResourceKind, encodeFontVariations(const [('wght', 850.0)])),
      });
      NvSceneTree buildTree(int rootRes, List<int> runFvs) {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 300, 60));
        b
          ..explicit(typographyShape, root, [TypographyTable.fontSize, TypographyTable.fontVariations])
          ..f32(typographyShape, root, TypographyTable.fontSize, 16)
          ..bits(typographyShape, root, TypographyTable.fontVariations, rootRes)
          ..paragraph(
            root,
            'Base Bold Plain',
            const [
              (textOff: 0, textLen: 5, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 16, fontWeight: 400, runFlags: 0),
              (textOff: 5, textLen: 5, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 16, fontWeight: 400, runFlags: 0),
              (textOff: 10, textLen: 5, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 16, fontWeight: 400, runFlags: 0),
            ],
            runFontVariations: runFvs,
          );
        return NvSceneTree(b.build(), resources: res);
      }

      final painter = NvScenePainter();
      for (final tree in [buildTree(10, const [10, 20, 0]), buildTree(20, const [20, 10, 0])]) {
        final rec = PictureRecorder();
        painter.paint(Canvas(rec), tree, Offset.zero);
        rec.endRecording().dispose();
      }
      painter.dispose();
    });
  });
}
