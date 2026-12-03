import 'dart:convert';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_canvas_flutter/nve_canvas_flutter.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_flutter_test_support/nve_flutter_test_support.dart';

Uint8List _wordsToBytes(List<int> words) {
  final out = Uint8List(words.length * 4);
  final view = ByteData.sublistView(out);
  for (var i = 0; i < words.length; i++) {
    view.setUint32(i * 4, words[i], Endian.little);
  }
  return out;
}

int _f32Bits(double v) => (ByteData(4)..setFloat32(0, v, Endian.little)).getUint32(0, Endian.little);

final _canvasShape = TableShape(CanvasTable.key, CanvasTable.words, !CanvasTable.dense, CanvasTable.defaults);

class _DrawListEncoder {
  _DrawListEncoder() {
    _u32(0);
  }

  final BytesBuilder _bytes = BytesBuilder(copy: false);
  int _opCount = 0;

  void _u32(int v) => _bytes.add((ByteData(4)..setUint32(0, v, Endian.little)).buffer.asUint8List());
  void _f32(double v) => _bytes.add((ByteData(4)..setFloat32(0, v, Endian.little)).buffer.asUint8List());

  void clear(int rgba) {
    _u32(NveDrawOpcode.clear);
    _u32(rgba);
    _opCount++;
  }

  void fillRect(double x, double y, double w, double h, int rgba) {
    _u32(NveDrawOpcode.fillRect);
    _f32(x); _f32(y); _f32(w); _f32(h);
    _u32(rgba);
    _opCount++;
  }

  void fillRoundedRect(double x, double y, double w, double h, double radius, int rgba) {
    _u32(NveDrawOpcode.fillRoundedRect);
    _f32(x); _f32(y); _f32(w); _f32(h); _f32(radius);
    _u32(rgba);
    _opCount++;
  }

  void fillCircle(double cx, double cy, double radius, int rgba) {
    _u32(NveDrawOpcode.fillCircle);
    _f32(cx); _f32(cy); _f32(radius);
    _u32(rgba);
    _opCount++;
  }

  void strokeLine(double x0, double y0, double x1, double y1, double width, int rgba) {
    _u32(NveDrawOpcode.strokeLine);
    _f32(x0); _f32(y0); _f32(x1); _f32(y1); _f32(width);
    _u32(rgba);
    _opCount++;
  }

  void strokePolyline(List<(double, double)> points, double width, int rgba) {
    _u32(NveDrawOpcode.strokePolyline);
    _f32(width);
    _u32(rgba);
    _u32(points.length);
    for (final (px, py) in points) {
      _f32(px); _f32(py);
    }
    _opCount++;
  }

  void clipRect(double x, double y, double w, double h) {
    _u32(NveDrawOpcode.clipRect);
    _f32(x); _f32(y); _f32(w); _f32(h);
    _opCount++;
  }

  void restoreClip() {
    _u32(NveDrawOpcode.restoreClip);
    _opCount++;
  }

  Uint8List finish() {
    final out = _bytes.toBytes();
    ByteData.sublistView(out).setUint32(0, _opCount, Endian.little);
    return out;
  }
}

NveSceneTree _canvasScene({required int resourceId, int slot = 18, bool setPrimary = true}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
  final canvasNode = b.node(const Rect.fromLTWH(10, 10, 50, 50), parent: root);
  b
    ..pinSlot(_canvasShape, slot)
    ..bits(_canvasShape, canvasNode, CanvasTable.drawList, resourceId);
  if (setPrimary) {
    b.primarySlot(canvasNode, slot);
  }
  return b.tree();
}

void main() {
  group('NveDrawListPainter & NveCanvasTablePainter', () {
    test('paints all 8 opcodes accurately onto Flutter Canvas from flat word payloads', () async {
      final enc = _DrawListEncoder()
        ..clear(packRgba(10, 20, 30, 255))
        ..fillRect(4, 4, 24, 24, packRgba(220, 38, 38, 255))
        ..fillRoundedRect(34, 4, 24, 24, 6, packRgba(16, 185, 129, 255))
        ..fillCircle(76, 16, 10, packRgba(37, 99, 235, 255))
        ..strokeLine(4, 42, 92, 42, 4, packRgba(245, 158, 11, 255))
        ..strokePolyline(const <(double, double)>[(6, 62), (48, 52), (90, 62)], 4, packRgba(236, 72, 153, 255))
        ..clipRect(10, 70, 30, 20)
        ..fillRect(0, 70, 96, 20, packRgba(255, 255, 255, 255))
        ..restoreClip()
        ..fillRect(70, 74, 16, 12, packRgba(56, 189, 248, 255));

      final bytes = enc.finish();
      expect(bytes.length, 56 * 4);
      final painter = NveDrawListPainter();

      final validation = NveDrawListPainter.validate(bytes);
      expect(validation.isOk, isTrue);
      expect(validation.opCount, 10);

      final rgba = await rasterize(96, 96, (Canvas canvas) {
        final res = painter.paint(canvas, const Rect.fromLTWH(0, 0, 96, 96), bytes);
        expect(res.isOk, isTrue);
        expect(res.opCount, 10);
      });

      expect(pixelAt(rgba, 96, 2, 2), (10, 20, 30, 255));
      expect(pixelAt(rgba, 96, 16, 16), (220, 38, 38, 255));
      expect(pixelAt(rgba, 96, 46, 16), (16, 185, 129, 255));
      expect(pixelAt(rgba, 96, 76, 16), (37, 99, 235, 255));
      expect(pixelAt(rgba, 96, 48, 42), (245, 158, 11, 255));
      final (pr, _, pb, pa) = pixelAt(rgba, 96, 48, 52);
      expect(pr, greaterThan(200));
      expect(pb, greaterThan(120));
      expect(pa, 255);
      expect(pixelAt(rgba, 96, 25, 80), (255, 255, 255, 255));
      expect(pixelAt(rgba, 96, 55, 80), (10, 20, 30, 255));
      expect(pixelAt(rgba, 96, 78, 80), (56, 189, 248, 255));

      final retiredAttrBytes = Uint8List.fromList(utf8.encode('nve-draw1;b64,${base64.encode(bytes)}'));
      expect(NveDrawListPainter.validate(retiredAttrBytes).isOk, isFalse);

      final padded = Uint8List(bytes.length + 6)..setRange(3, 3 + bytes.length, bytes);
      final sliced = Uint8List.sublistView(padded, 3, 3 + bytes.length);
      expect(NveDrawListPainter.validate(sliced).opCount, 10);
      final rgbaSliced = await rasterize(96, 96, (Canvas canvas) {
        expect(painter.paint(canvas, const Rect.fromLTWH(0, 0, 96, 96), sliced).isOk, isTrue);
      });
      expect(rgbaSliced, equals(rgba));
    });

    test('matches packages/modules/canvas/src/flat.rs wire word layout byte-for-byte', () {
      final red = packRgba(255, 0, 0, 255);
      final blue = packRgba(0, 0, 255, 255);
      final green = packRgba(0, 255, 0, 255);
      final encoded = (_DrawListEncoder()
            ..clear(red)
            ..fillRect(1.5, 2.5, 10.0, 20.0, blue)
            ..strokePolyline(const [(3.0, 4.0)], 2.0, green)
            ..restoreClip())
          .finish();

      final expected = _wordsToBytes(<int>[
        4,
        NveDrawOpcode.clear, red,
        NveDrawOpcode.fillRect, _f32Bits(1.5), _f32Bits(2.5), _f32Bits(10.0), _f32Bits(20.0), blue,
        NveDrawOpcode.strokePolyline, _f32Bits(2.0), green, 1, _f32Bits(3.0), _f32Bits(4.0),
        NveDrawOpcode.restoreClip,
      ]);
      expect(encoded, equals(expected));

      final empty = _DrawListEncoder().finish();
      expect(empty, equals(Uint8List(4)));
      expect(NveDrawListPainter.validate(empty).isOk, isTrue);
      expect(NveDrawListPainter.validate((_DrawListEncoder()..strokePolyline(const [], 2.0, red)).finish()).isOk, isTrue);
    });

    test('rejects truncated, unaligned, legacy, non-finite, negative, oversized, and trailing buffers', () {
      for (var n = 0; n < 4; n++) {
        expect(NveDrawListPainter.validate(Uint8List(n)).errorCode, NveDrawListErrorCode.truncated);
      }
      final legacy = Uint8List.fromList(<int>[...ascii.encode('NVE_DRAW1'), 1, 0, 0, 0, 0, 0]);
      expect(NveDrawListPainter.validate(legacy).errorCode, NveDrawListErrorCode.opCountExceedsLimit);
      expect(NveDrawListPainter.validate(_wordsToBytes(<int>[nveDrawMaxOps + 1])).errorCode, NveDrawListErrorCode.opCountExceedsLimit);
      expect(NveDrawListPainter.validate(_wordsToBytes(<int>[100])).errorCode, NveDrawListErrorCode.truncated);
      expect(NveDrawListPainter.validate(Uint8List.fromList(<int>[1, 0, 0, 0, 8, 0])).errorCode, NveDrawListErrorCode.truncated);

      for (final badOp in <int>[0, 9, 99, 0x00010001]) {
        expect(NveDrawListPainter.validate(_wordsToBytes(<int>[1, badOp])).errorCode, NveDrawListErrorCode.unknownOpcode);
      }
      expect(NveDrawListPainter.validate(_wordsToBytes(<int>[1, NveDrawOpcode.clear])).errorCode, NveDrawListErrorCode.truncated);
      expect(NveDrawListPainter.validate((_DrawListEncoder()..fillRect(double.nan, 0, 10, 10, packRgba(255, 0, 0))).finish()).errorCode,
          NveDrawListErrorCode.nonFiniteFloat);
      expect(NveDrawListPainter.validate((_DrawListEncoder()..fillRoundedRect(0, 0, 10, 10, double.infinity, packRgba(255, 0, 0))).finish()).errorCode,
          NveDrawListErrorCode.nonFiniteFloat);
      expect(NveDrawListPainter.validate((_DrawListEncoder()..fillCircle(0, double.negativeInfinity, 5, packRgba(255, 0, 0))).finish()).errorCode,
          NveDrawListErrorCode.nonFiniteFloat);
      expect(NveDrawListPainter.validate((_DrawListEncoder()..fillCircle(0, 0, -1.0, packRgba(255, 0, 0))).finish()).errorCode,
          NveDrawListErrorCode.negativeFloat);
      expect(NveDrawListPainter.validate((_DrawListEncoder()..fillCircle(0, 0, -0.0, packRgba(255, 0, 0))).finish()).isOk, isTrue);

      final badPoly = _wordsToBytes(<int>[1, NveDrawOpcode.strokePolyline, _f32Bits(2.0), packRgba(255, 255, 255), nveDrawMaxPolylinePoints + 1]);
      expect(NveDrawListPainter.validate(badPoly).errorCode, NveDrawListErrorCode.polylinePointCountExceedsLimit);

      final valid = (_DrawListEncoder()..clear(packRgba(0, 0, 0))).finish();
      expect(NveDrawListPainter.validate(Uint8List.fromList(<int>[...valid, 0xAA, 0xBB])).errorCode, NveDrawListErrorCode.trailingBytes);

      final painter = NveDrawListPainter();
      final recorder = ui.PictureRecorder();
      final canvas = Canvas(recorder);
      final unbalancedEnc = _DrawListEncoder()..restoreClip();
      for (var i = 0; i < nveDrawMaxClipDepth + 5; i++) {
        unbalancedEnc.clipRect(0, 0, 10, 10);
      }
      final beforeCount = canvas.getSaveCount();
      expect(painter.paint(canvas, const Rect.fromLTWH(0, 0, 32, 32), unbalancedEnc.finish()).isOk, isTrue);
      expect(canvas.getSaveCount(), beforeCount);
      recorder.endRecording().dispose();
    });

    test('tracks overflowClipDepth past 64 nested clips', () async {
      final enc = _DrawListEncoder()..clear(packRgba(0, 0, 0, 255));
      for (var i = 0; i < nveDrawMaxClipDepth - 1; i++) {
        enc.clipRect(0, 0, 96, 96);
      }
      enc
        ..clipRect(0, 0, 20, 20)
        ..clipRect(0, 0, 10, 10)
        ..clipRect(0, 0, 5, 5)
        ..restoreClip()
        ..restoreClip()
        ..fillRect(0, 0, 96, 96, packRgba(255, 0, 0, 255))
        ..restoreClip()
        ..fillRect(30, 30, 20, 20, packRgba(0, 0, 255, 255));

      final painter = NveDrawListPainter();
      final rgba = await rasterize(96, 96, (Canvas canvas) {
        final before = canvas.getSaveCount();
        expect(painter.paint(canvas, const Rect.fromLTWH(0, 0, 96, 96), enc.finish()).isOk, isTrue);
        expect(canvas.getSaveCount(), before);
      });
      expect(pixelAt(rgba, 96, 10, 10), (255, 0, 0, 255));
      expect(pixelAt(rgba, 96, 70, 70), (0, 0, 0, 255));
      expect(pixelAt(rgba, 96, 40, 40), (0, 0, 255, 255));
    });

    test('NveCanvasTablePainter draws the draw-list payload through NveScenePainter', () async {
      final payload = (_DrawListEncoder()..fillRect(0, 0, 50, 50, packRgba(255, 0, 0))).finish();
      final scenePainter = NveScenePainter(tablePainters: <NveTablePainter>[NveCanvasTablePainter()]);
      final resources = InMemorySceneResources({7: (CanvasTable.drawListResourceKind, payload)});

      final px = await rasterize(
        100,
        100,
        (c) => scenePainter.paint(c, _canvasScene(resourceId: 7), Offset.zero, resources: resources),
      );
      expect(pixelAt(px, 100, 30, 30), (255, 0, 0, 255));
      expect(pixelAt(px, 100, 70, 70).$4, 0, reason: 'outside the canvas node');

      final none = await rasterize(100, 100, (c) => scenePainter.paint(c, _canvasScene(resourceId: 7), Offset.zero));
      expect(pixelAt(none, 100, 30, 30).$4, 0, reason: 'no resource view: nothing painted');

      final foreign = InMemorySceneResources({7: (imageSrcResourceKind, payload)});
      final rejected = await rasterize(
        100,
        100,
        (c) => scenePainter.paint(c, _canvasScene(resourceId: 7), Offset.zero, resources: foreign),
      );
      expect(pixelAt(rejected, 100, 30, 30).$4, 0, reason: 'DrawList tagged ImageSrc must not paint canvas');

      final bare = await rasterize(
        100,
        100,
        (c) => NveScenePainter().paint(c, _canvasScene(resourceId: 7), Offset.zero, resources: resources),
      );
      expect(pixelAt(bare, 100, 30, 30).$4, 0, reason: 'bare NveScenePainter has zero built-in canvas knowledge');
      scenePainter.dispose();
    });
  });
}
