import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter_test_support/nve_flutter_test_support.dart';
import 'package:nve_standard_flutter/nve_standard_flutter.dart';

final _canvasShape = TableShape(CanvasTable.key, CanvasTable.words, !CanvasTable.dense, CanvasTable.defaults);
final _svgShape = TableShape(SvgTable.key, SvgTable.words, !SvgTable.dense, SvgTable.defaults);

Uint8List _solidRedDrawList() {
  final words = <int>[
    1, // opCount
    NveDrawOpcode.fillRect,
    (ByteData(4)..setFloat32(0, 0, Endian.little)).getUint32(0, Endian.little),
    (ByteData(4)..setFloat32(0, 0, Endian.little)).getUint32(0, Endian.little),
    (ByteData(4)..setFloat32(0, 50, Endian.little)).getUint32(0, Endian.little),
    (ByteData(4)..setFloat32(0, 50, Endian.little)).getUint32(0, Endian.little),
    0xFF0000FF, // RGBA red
  ];
  final out = Uint8List(words.length * 4);
  final view = ByteData.sublistView(out);
  for (var i = 0; i < words.length; i++) {
    view.setUint32(i * 4, words[i], Endian.little);
  }
  return out;
}

NveSceneTree _canvasAndSvgScene() {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 200, 100));
  final canvasNode = b.node(const Rect.fromLTWH(0, 0, 50, 50), parent: root);
  final svgNode = b.node(const Rect.fromLTWH(100, 0, 100, 100), parent: root);
  b
    ..pinSlot(_canvasShape, 21)
    ..pinSlot(_svgShape, 22)
    ..bits(_canvasShape, canvasNode, CanvasTable.drawList, 1)
    ..primarySlot(canvasNode, 21)
    ..bits(_svgShape, svgNode, SvgTable.picture, 2)
    ..primarySlot(svgNode, 22);
  return b.tree();
}

void main() {
  test('registerStandardFlutterPainters, standardFlutterTablePainters, & createStandardFlutterScenePainter paint canvas and svg', () async {
    final painters = <NveTablePainter>[];
    registerStandardFlutterPainters(painters);
    expect(painters.map((p) => p.tableKey), [CanvasTable.key, SvgTable.key]);
    expect(standardFlutterTablePainters().map((p) => p.tableKey), [CanvasTable.key, SvgTable.key]);

    final svgBytes = File('../../modules/svg/tests/fixtures/native_paint.svgpic').readAsBytesSync();
    final resources = InMemorySceneResources({
      1: (CanvasTable.drawListResourceKind, _solidRedDrawList()),
      2: (SvgTable.pictureResourceKind, svgBytes),
    });

    final standard = createStandardFlutterScenePainter();
    final px = await rasterize(200, 100, (c) => standard.paint(c, _canvasAndSvgScene(), Offset.zero, resources: resources));
    expect(pixelAt(px, 200, 25, 25), (255, 0, 0, 255), reason: 'canvas node painted via standard pack');
    // Fixture draws opaque green/shapes inside the 100x100 svg rect at x=100..200.
    expect(pixelAt(px, 200, 115, 15).$4, greaterThan(0), reason: 'svg node painted via standard pack');

    // Unregistered backend painter paints neither capability.
    final bare = NveScenePainter();
    final emptyPx = await rasterize(200, 100, (c) => bare.paint(c, _canvasAndSvgScene(), Offset.zero, resources: resources));
    expect(pixelAt(emptyPx, 200, 25, 25).$4, 0);
    expect(pixelAt(emptyPx, 200, 115, 15).$4, 0);
    standard.dispose();
    bare.dispose();
  });
}
