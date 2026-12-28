import 'dart:typed_data';
import 'dart:ui' show PictureRecorder;

import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter/src/scene_text_keys.dart';
import 'package:nativeview_flutter/src/scene_text_measure.dart';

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

    test('placeholder runs reserve exact box dimensions and paragraph box children stay in paintOrder', () {
      const runs = [
        NvRunKey('Press ', color: 0xFF000000, size: 16),
        NvRunKey('\uFFFC', color: 0, size: 16, placeholder: true, placeholderWidth: 64, placeholderHeight: 24, placeholderAlign: 0),
        NvRunKey(' now', color: 0xFF000000, size: 16),
      ];
      final p = nvParagraphPainter(runs, align: TextAlign.start, textDirection: TextDirection.ltr, maxLines: null)..layout();
      expect(p.width, greaterThanOrEqualTo(64.0));
      expect(p.height, greaterThanOrEqualTo(24.0));
      expect(p.inlinePlaceholderBoxes, hasLength(1));
      expect(p.inlinePlaceholderBoxes!.first.right - p.inlinePlaceholderBoxes!.first.left, closeTo(64.0, 0.5));
      p.dispose();

      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 300, 60));
      final kbd = b.node(const Rect.fromLTWH(48, 4, 64, 24), parent: root);
      b.paragraph(
        root,
        'Press \uFFFC now',
        [
          const (textOff: 0, textLen: 6, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 16, fontWeight: 400, runFlags: 0),
          (textOff: 6, textLen: 3, nodeId: kbd, color: 0, background: 0, fontSize: 64, fontWeight: 400, runFlags: textRunFlagPlaceholder),
          const (textOff: 9, textLen: 4, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 16, fontWeight: 400, runFlags: 0),
        ],
      );
      final tree = NvSceneTree(b.build());
      expect(tree.paintOrder(tree.s.indexOf(root)), contains(tree.s.indexOf(kbd)),
          reason: 'inline embedded widget box child of a paragraph root must remain in paintOrder');
    });

    test('NvFlutterParagraphMeasurer layoutPlaceholders matches wrapped LTR/RTL holes and handles 0-width placeholder', () {
      final measurer = NvFlutterParagraphMeasurer(devicePixelRatio: () => 1.0);
      final text = Uint8List.fromList('Press \uFFFC to open command palette \uFFFC and \uFFFC end'.codeUnits);
      // UTF-8 byte offsets: "Press "=6, "\uFFFC"=3, " to open command palette "=25, "\uFFFC"=3, " and "=5, "\uFFFC"=3, " end"=4
      final utf8Text = Uint8List.fromList(<int>[
        ...'Press '.codeUnits, 0xEF, 0xBF, 0xBC,
        ...' to open command palette '.codeUnits, 0xEF, 0xBF, 0xBC,
        ...' and '.codeUnits, 0xEF, 0xBF, 0xBC,
        ...' end'.codeUnits,
      ]);
      expect(text.isNotEmpty, isTrue);
      final para = NvMeasuredParagraph(
        text: utf8Text,
        fontFamilies: Uint8List(0),
        fontSettings: Uint32List(0),
        runs: const [
          TextRun(textOff: 0, textLen: 6, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 16, letterSpacing: 0, lineHeight: 0, fontFamilyOff: 0, fontFamilyLen: 0, fontWeight: 400, lineHeightUnit: 2, fontStyle: 0, textDecoration: 0, runFlags: 0),
          TextRun(textOff: 6, textLen: 3, nodeId: 10, color: 0, background: 0, fontSize: 56, letterSpacing: 0, lineHeight: 22, fontFamilyOff: 0, fontFamilyLen: 0, fontWeight: 400, lineHeightUnit: 2, fontStyle: 0, textDecoration: 0, runFlags: textRunFlagPlaceholder),
          TextRun(textOff: 9, textLen: 25, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 16, letterSpacing: 0, lineHeight: 0, fontFamilyOff: 0, fontFamilyLen: 0, fontWeight: 400, lineHeightUnit: 2, fontStyle: 0, textDecoration: 0, runFlags: 0),
          TextRun(textOff: 34, textLen: 3, nodeId: 11, color: 0, background: 0, fontSize: 48, letterSpacing: 0, lineHeight: 20, fontFamilyOff: 0, fontFamilyLen: 0, fontWeight: 400, lineHeightUnit: 2, fontStyle: 0, textDecoration: 0, runFlags: textRunFlagPlaceholder),
          TextRun(textOff: 37, textLen: 5, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 16, letterSpacing: 0, lineHeight: 0, fontFamilyOff: 0, fontFamilyLen: 0, fontWeight: 400, lineHeightUnit: 2, fontStyle: 0, textDecoration: 0, runFlags: 0),
          // 0-width empty InlineBlock placeholder must NOT zero out the paragraph!
          TextRun(textOff: 42, textLen: 3, nodeId: 12, color: 0, background: 0, fontSize: 0, letterSpacing: 0, lineHeight: 16, fontFamilyOff: 0, fontFamilyLen: 0, fontWeight: 400, lineHeightUnit: 0, fontStyle: 0, textDecoration: 0, runFlags: textRunFlagPlaceholder),
          TextRun(textOff: 45, textLen: 4, nodeId: 1, color: 0xFF000000, background: 0, fontSize: 16, letterSpacing: 0, lineHeight: 0, fontFamilyOff: 0, fontFamilyLen: 0, fontWeight: 400, lineHeightUnit: 2, fontStyle: 0, textDecoration: 0, runFlags: 0),
        ],
        flags: paragraphFlagHasPlaceholders,
      );
      final measured = measurer.measure(para, 180.0);
      expect(measured, isNotNull);
      expect(measured!.width, greaterThan(60.0));
      expect(measured.height, greaterThan(30.0));

      final laid = measurer.layoutPlaceholders(para, 180.0);
      expect(laid, isNotNull);
      final (sz, boxes) = laid!;
      expect(sz.height, closeTo(measured.height, 0.5));
      expect(boxes, hasLength(3));
      expect(boxes[0].nodeId, 10);
      expect(boxes[1].nodeId, 11);
      expect(boxes[2].nodeId, 12);
      expect(boxes[0].width, closeTo(56.0, 0.5));
      expect(boxes[1].width, closeTo(48.0, 0.5));
      expect(boxes[2].width, closeTo(0.0, 0.5));
      expect(boxes[1].y, greaterThan(boxes[0].y), reason: 'second widget wraps onto lower line');
      measurer.trim();

      // Centered single-line placeholder must shift X across maxWidth while returning tight width.
      final centered = NvMeasuredParagraph(
        text: Uint8List.fromList(<int>[0xEF, 0xBF, 0xBC]),
        fontFamilies: Uint8List(0),
        fontSettings: Uint32List(0),
        runs: const [
          TextRun(textOff: 0, textLen: 3, nodeId: 20, color: 0, background: 0, fontSize: 40, letterSpacing: 0, lineHeight: 20, fontFamilyOff: 0, fontFamilyLen: 0, fontWeight: 400, lineHeightUnit: 2, fontStyle: 0, textDecoration: 0, runFlags: textRunFlagPlaceholder),
        ],
        textAlign: NvTextAlign.center,
        flags: paragraphFlagHasPlaceholders,
      );
      final centeredLaid = measurer.layoutPlaceholders(centered, 200.0);
      expect(centeredLaid, isNotNull);
      final (cSz, cBoxes) = centeredLaid!;
      expect(cSz.width, closeTo(40.0, 1.0), reason: 'tight width stays longest-line width');
      expect(cBoxes, hasLength(1));
      expect(cBoxes[0].x, closeTo(80.0, 1.0), reason: 'centered 40px widget inside 200px box starts at x=80');
      measurer.trim();
    });
  });
}
