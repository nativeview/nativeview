import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_standard_flutter/nve_standard_flutter.dart';

Future<Uint8List> _rasterize(int width, int height, void Function(Canvas canvas) draw) async {
  final recorder = ui.PictureRecorder();
  draw(Canvas(recorder, Rect.fromLTWH(0, 0, width.toDouble(), height.toDouble())));
  final picture = recorder.endRecording();
  final img = await picture.toImage(width, height);
  final bytes = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
  img.dispose();
  picture.dispose();
  return bytes!.buffer.asUint8List();
}

(int, int, int, int) _pixelAt(Uint8List rgba, int width, int x, int y) {
  final off = (y * width + x) * 4;
  return (rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]);
}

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
  const schema = Key64(0x1234, 0x5678);
  const cap = 4; // 0: null, 1: root, 2: canvas, 3: svg
  const canvasSlot = 21;
  const svgSlot = 22;
  final rows = Uint32List(cap * nodeRowWords);
  rows[1 * nodeRowWords + 5] = 0;
  rows[1 * nodeRowWords + 6] = 2;
  rows[1 * nodeRowWords + 7] = (primarySlotNone << 8) | (1 << 24);
  rows[2 * nodeRowWords + (canvasSlot >>> 5)] |= 1 << (canvasSlot & 31);
  rows[2 * nodeRowWords + 4] = 1;
  rows[2 * nodeRowWords + 7] = (canvasSlot << 8) | (1 << 24);
  rows[3 * nodeRowWords + (svgSlot >>> 5)] |= 1 << (svgSlot & 31);
  rows[3 * nodeRowWords + 4] = 1;
  rows[3 * nodeRowWords + 7] = (svgSlot << 8) | (1 << 24);

  final rects = Float32List(cap * layoutRectFloats)
    ..setAll(1 * layoutRectFloats, [0, 0, 200, 100])
    ..setAll(2 * layoutRectFloats, [0, 0, 50, 50])
    ..setAll(3 * layoutRectFloats, [100, 0, 100, 100]);

  final canvasRow = Uint32List.fromList(CanvasTable.defaults)..[CanvasTable.drawList.word] = 1;
  final svgRow = Uint32List.fromList(SvgTable.defaults)..[SvgTable.picture.word] = 2;

  return NveSceneTree(SceneReader(
    expectedSchema: schema,
    schemaHash: schema,
    frameId: const Key64(1, 0),
    nodeCapacity: cap,
    rows: rows,
    rects: rects,
    textSlab: Uint8List(0),
    childrenSlab: Uint32List.fromList([2, 3]),
    dirtyIndices: Uint32List(0),
    removedIds: Uint32List(0),
    tables: [
      TableReader.sparse(
        key: CanvasTable.key,
        slot: canvasSlot,
        words: CanvasTable.words,
        rows: ByteData.sublistView(canvasRow),
        owners: const [2],
      ),
      TableReader.sparse(
        key: SvgTable.key,
        slot: svgSlot,
        words: SvgTable.words,
        rows: ByteData.sublistView(svgRow),
        owners: const [3],
      ),
    ],
    facts: sceneFactEntries(topLayerStates: Uint8List(cap), boxKinds: Uint8List(cap)),
  ));
}

void main() {
  test('registerStandardFlutterPainters & createStandardFlutterScenePainter paint canvas and svg', () async {
    final painters = <NveTablePainter>[];
    registerStandardFlutterPainters(painters);
    expect(painters.map((p) => p.tableKey), [CanvasTable.key, SvgTable.key]);

    final svgBytes = File('../../modules/svg/tests/fixtures/native_paint.svgpic').readAsBytesSync();
    final resources = _Resources({
      1: (CanvasTable.drawListResourceKind, _solidRedDrawList()),
      2: (SvgTable.pictureResourceKind, svgBytes),
    });

    final standard = createStandardFlutterScenePainter();
    final px = await _rasterize(200, 100, (c) => standard.paint(c, _canvasAndSvgScene(), Offset.zero, resources: resources));
    expect(_pixelAt(px, 200, 25, 25), (255, 0, 0, 255), reason: 'canvas node painted via standard pack');
    // Fixture draws opaque green/shapes inside the 100x100 svg rect at x=100..200.
    expect(_pixelAt(px, 200, 115, 15).$4, greaterThan(0), reason: 'svg node painted via standard pack');

    // Unregistered backend painter paints neither capability.
    final bare = NveScenePainter();
    final emptyPx = await _rasterize(200, 100, (c) => bare.paint(c, _canvasAndSvgScene(), Offset.zero, resources: resources));
    expect(_pixelAt(emptyPx, 200, 25, 25).$4, 0);
    expect(_pixelAt(emptyPx, 200, 115, 15).$4, 0);
    standard.dispose();
    bare.dispose();
  });
}

final class _Resources implements NveSceneResources {
  _Resources(this.map);

  final Map<int, (Key64, Uint8List)> map;

  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = map[resourceId];
    return entry != null && entry.$1 == expectedKind ? entry.$2 : null;
  }
}
