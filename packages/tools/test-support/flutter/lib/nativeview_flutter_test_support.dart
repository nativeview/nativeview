/// Shared dev-only test helpers for Flutter backend, module, and pack tests: a fake
/// [NvCanvasController], rasterization / PNG helpers (`rasterize`, `pixelAt`, `packRgba`,
/// `makeSolidPngBytes`), leaf measurer inputs (`leafMeasureInput`), and a re-export of the
/// in-memory scene authoring API (`SceneBuilder`, `TableShape`, `InMemorySceneResources`) that
/// showcase apps share with tests.
library;

import 'dart:convert';
import 'dart:io' show ZLibCodec;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

export 'package:nativeview_flutter/web.dart'
    show
        InMemorySceneResources,
        NvSceneBuilderGeometry,
        SceneBuilder,
        TableShape,
        a11yShape,
        interactionShape,
        layoutShape,
        overlayShape,
        scrollShape,
        textShape,
        transformShape,
        typographyShape,
        visualShape;
export 'src/leaf_input.dart';

/// [NvSceneCanvasController] for Flutter overlay and painter widget tests: serves [payloads] as
/// its resources and records every dispatched event.
final class FakeNvCanvasController extends NvSceneCanvasController {
  FakeNvCanvasController(SceneReader scene) : this._(scene, <int, (Key64, Uint8List)>{});

  FakeNvCanvasController._(SceneReader scene, this.payloads)
      : super(scene: scene, resources: InMemorySceneResources(payloads));

  final Map<int, (Key64, Uint8List)> payloads;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];

  @override
  void handleEvents(List<RuntimeEvent> events) => dispatched.addAll(events);

  @override
  int dispatchPointer(RuntimeEvent sample) {
    dispatched.add(sample);
    return super.dispatchPointer(sample);
  }
}

/// Packed `r | g << 8 | b << 16 | a << 24`.
int packRgba(int r, int g, int b, [int a = 255]) => r | (g << 8) | (b << 16) | (a << 24);

/// A [PaintingContext] that a test can end: its layers are complete after [finish].
final class TestPaintingContext extends PaintingContext {
  TestPaintingContext(super.containerLayer, super.estimatedBounds);

  void finish() => stopRecordingIfNeeded();
}

/// Rasterizes composited [PaintingContext] output (including [BackdropFilterLayer],
/// [ClipRRectLayer], [OpacityLayer], and [PictureLayer]s) into a `width × height` RGBA buffer.
Future<Uint8List> rasterizeWithContext(
  int width,
  int height,
  void Function(PaintingContext context) draw,
) async {
  final bounds = Rect.fromLTWH(0, 0, width.toDouble(), height.toDouble());
  final root = OffsetLayer();
  final pc = TestPaintingContext(root, bounds);
  try {
    draw(pc);
    pc.finish();
    final img = await root.toImage(bounds);
    try {
      final bytes = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
      return bytes!.buffer.asUint8List();
    } finally {
      img.dispose();
    }
  } finally {
    root.dispose();
  }
}

/// Rasterizes [draw] into a `width × height` RGBA buffer.
Future<Uint8List> rasterize(int width, int height, void Function(Canvas canvas) draw) async {
  final recorder = ui.PictureRecorder();
  draw(Canvas(recorder, Rect.fromLTWH(0, 0, width.toDouble(), height.toDouble())));
  final picture = recorder.endRecording();
  final img = await picture.toImage(width, height);
  final bytes = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
  img.dispose();
  picture.dispose();
  return bytes!.buffer.asUint8List();
}

(int, int, int, int) pixelAt(Uint8List rgba, int width, int x, int y) {
  final off = (y * width + x) * 4;
  return (rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]);
}

/// Solid-color uncompressed PNG (`zlib`-wrapped stored IDAT) of `width × height`.
Uint8List makeSolidPngBytes(int r, int g, int b, {int width = 2, int height = 2}) {
  final raw = BytesBuilder(copy: false);
  for (var y = 0; y < height; y++) {
    raw.addByte(0); // filter type None
    for (var x = 0; x < width; x++) {
      raw.addByte(r & 0xFF);
      raw.addByte(g & 0xFF);
      raw.addByte(b & 0xFF);
      raw.addByte(255);
    }
  }
  final idatPayload = Uint8List.fromList(ZLibCodec(level: 0).encode(raw.toBytes()));

  int crc32(List<int> tag, List<int> data) {
    var crc = 0xFFFFFFFF;
    for (final byte in <int>[...tag, ...data]) {
      crc ^= byte & 0xFF;
      for (var k = 0; k < 8; k++) {
        crc = (crc & 1) != 0 ? (0xEDB88320 ^ (crc >>> 1)) : (crc >>> 1);
      }
    }
    return (~crc) & 0xFFFFFFFF;
  }

  final out = BytesBuilder(copy: false);
  out.add(<int>[137, 80, 78, 71, 13, 10, 26, 10]);

  void writeChunk(String name, Uint8List payload) {
    final tag = ascii.encode(name);
    final lenBd = ByteData(4)..setUint32(0, payload.length, Endian.big);
    out.add(lenBd.buffer.asUint8List());
    out.add(tag);
    out.add(payload);
    final crcBd = ByteData(4)..setUint32(0, crc32(tag, payload), Endian.big);
    out.add(crcBd.buffer.asUint8List());
  }

  final ihdr = ByteData(13)
    ..setUint32(0, width, Endian.big)
    ..setUint32(4, height, Endian.big)
    ..setUint8(8, 8) // 8-bit depth
    ..setUint8(9, 6) // RGBA
    ..setUint8(10, 0)
    ..setUint8(11, 0)
    ..setUint8(12, 0);
  writeChunk('IHDR', ihdr.buffer.asUint8List());
  writeChunk('IDAT', idatPayload);
  writeChunk('IEND', Uint8List(0));
  return out.toBytes();
}
