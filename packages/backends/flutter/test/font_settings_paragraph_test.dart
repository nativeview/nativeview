import 'dart:typed_data';
import 'dart:ui' show PictureRecorder;

import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter/src/scene_text_keys.dart';

import 'src/support.dart';

const int _wght = 0x77676874;
const int _wdth = 0x77647468;
const int _tnum = 0x746E756D;

void main() {
  group('NvRunKey & per-run font settings', () {
    test('run keys compare settings by content and paragraph keys by layer', () {
      const plain = NvRunKey('Hello', color: 0xFF000000, size: 16);
      const light = NvRunKey('Hello', color: 0xFF000000, size: 16, variations: [(_wght, 300.0)]);
      const tabular = NvRunKey('Hello', color: 0xFF000000, size: 16, features: [(_tnum, 1.0)]);
      const raised = NvRunKey('Hello', color: 0xFF000000, size: 16, baselineShift: 4.8);
      final keys = [plain, light, tabular, raised];
      for (var i = 0; i < keys.length; i++) {
        for (var j = 0; j < keys.length; j++) {
          expect(keys[i] == keys[j], i == j, reason: 'run key $i vs $j');
        }
      }
      expect(const NvRunKey('Hello', color: 0xFF000000, size: 16, variations: [(_wght, 300.0)]), light);
      expect(const NvRunKey('Hello', color: 0xFF000000, size: 16, variations: [(_wght, 300.0)]).hashCode, light.hashCode);
      final base = NvParagraphKey([raised], TextAlign.start, TextDirection.ltr, null, 200.0);
      final layer = NvParagraphKey([raised], TextAlign.start, TextDirection.ltr, null, 200.0, layer: 0);
      expect(base == layer, isFalse, reason: 'shifted-run layers cache separately');
    });

    test('toSpan maps axes to FontVariation, features to FontFeature, and hides other layers', () {
      const run = NvRunKey('£32', color: 0xFF112233, size: 20, variations: [(_wdth, 125.0), (_wght, 800.0)],
          features: [(_tnum, 1.0)]);
      final style = run.toSpan().style!;
      expect(style.fontVariations, const [FontVariation('wdth', 125.0), FontVariation('wght', 800.0)]);
      expect(style.fontFeatures, const [FontFeature('tnum', 1)]);
      expect(run.toSpan(visible: false).style!.color, const Color(0x00000000));
      expect(const NvRunKey('x', color: 0xFF000000, size: 16).toSpan().style!.fontFeatures, isNull);
    });

    test('nvDecodeFontSettings decodes either kind and rejects mismatched or fractional features', () {
      final res = InMemorySceneResources(<int, (Key64, Uint8List)>{
        10: (TypographyTable.fontVariationsResourceKind, encodeFontSettings(const [('wght', 300.0)])),
        11: (TypographyTable.fontFeaturesResourceKind, encodeFontSettings(const [('tnum', 1.0), ('ss01', 1.0)])),
        12: (TypographyTable.fontFeaturesResourceKind, encodeFontSettings(const [('tnum', 1.5)])),
      });
      expect(nvDecodeFontSettings(10, res), const [(_wght, 300.0)]);
      expect(nvDecodeFontSettings(11, res, features: true), const [(0x73733031, 1.0), (_tnum, 1.0)]);
      expect(nvDecodeFontSettings(11, res), isEmpty, reason: 'a features resource is not a variations resource');
      expect(nvDecodeFontSettings(12, res, features: true), isEmpty, reason: 'fractional feature values are malformed');
      expect(nvDecodeFontSettings(0, res), isEmpty);
    });

    test('tabular figures give every digit the same advance in the measurer and painter', () {
      double width(String text, {bool tabular = false}) {
        final painter = nvParagraphPainter(
          [NvRunKey(text, color: 0xFF000000, size: 40, features: tabular ? const [(_tnum, 1.0)] : const [])],
          align: TextAlign.start,
          textDirection: TextDirection.ltr,
          maxLines: null,
        )..layout();
        final w = painter.width;
        painter.dispose();
        return w;
      }

      expect(width('1111111111', tabular: true), closeTo(width('0000000000', tabular: true), 0.01));
    });

    test('NvScenePainter paints per-run settings and superscript layers', () {
      final res = InMemorySceneResources(<int, (Key64, Uint8List)>{
        10: (TypographyTable.fontVariationsResourceKind, encodeFontSettings(const [('wght', 300.0)])),
        20: (TypographyTable.fontFeaturesResourceKind, encodeFontSettings(const [('tnum', 1.0)])),
      });
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 300, 60));
      b
        ..explicit(typographyShape, root, [TypographyTable.fontSize])
        ..f32(typographyShape, root, TypographyTable.fontSize, 32)
        ..paragraph(
          root,
          '£32.50',
          const [
            (textOff: 0, textLen: 4, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 32, fontWeight: 400, runFlags: 0),
            (textOff: 4, textLen: 3, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 19.2, fontWeight: 400, runFlags: 0),
          ],
          runFontVariations: const [10, 0],
          runFontFeatures: const [20, 20],
          runBaselineShifts: const [0, 9.6],
        );
      final tree = NvSceneTree(b.build(), resources: res);
      final painter = NvScenePainter();
      for (var frame = 0; frame < 2; frame++) {
        final rec = PictureRecorder();
        painter.paint(Canvas(rec), tree, Offset.zero);
        rec.endRecording().dispose();
      }
      painter.dispose();
    });
  });
}
