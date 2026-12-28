import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter/src/scene_effects.dart';

import 'src/support.dart';

final class _TestPaintingContext extends PaintingContext {
  _TestPaintingContext(super.containerLayer, super.estimatedBounds);
  void finish() => stopRecordingIfNeeded();
}

/// Encodes a `nv.res.filter_list` payload with lowered stages only.
Uint8List _encodeStages(List<({int kind, List<double> f, int color})> stages) {
  final words = 4 + stages.length * 22;
  final bd = ByteData(words * 4);
  bd.setUint32(0, 0, Endian.little); // function_count
  bd.setUint32(4, stages.length, Endian.little);
  bd.setUint32(8, 4, Endian.little); // stage_offset
  bd.setUint32(12, 0, Endian.little); // material_hint
  var off = 16;
  for (final s in stages) {
    bd.setUint32(off, s.kind, Endian.little);
    off += 4;
    for (var k = 0; k < 20; k++) {
      bd.setFloat32(off, k < s.f.length ? s.f[k] : 0.0, Endian.little);
      off += 4;
    }
    bd.setUint32(off, s.color, Endian.little);
    off += 4;
  }
  return bd.buffer.asUint8List();
}

Future<({int r, int g, int b, int a})> _pixelAt(ui.Image img, int x, int y) async {
  final bd = (await img.toByteData(format: ui.ImageByteFormat.rawRgba))!;
  final i = (y * img.width + x) * 4;
  return (r: bd.getUint8(i), g: bd.getUint8(i + 1), b: bd.getUint8(i + 2), a: bd.getUint8(i + 3));
}

Future<ui.Image> _renderChainToImage(NvFilterChain chain, {int size = 120}) async {
  final rec = ui.PictureRecorder();
  final canvas = Canvas(rec, Rect.fromLTWH(0, 0, size.toDouble(), size.toDouble()));
  canvas.drawRect(Rect.fromLTWH(0, 0, size.toDouble(), size.toDouble()), Paint()..color = const Color(0xFFFFFFFF));
  final filterPaint = Paint();
  nvPaintFilterChainCanvas(canvas, filterPaint, chain, () {
    canvas.drawRect(const Rect.fromLTWH(40, 40, 40, 40), Paint()..color = const Color(0xFFFF0000));
  });
  final pic = rec.endRecording();
  final img = await pic.toImage(size, size);
  pic.dispose();
  return img;
}

void main() {
  test('Flutter drop shadow renders offset silhouette under foreground with spread and blur', () async {
    // 1) Offset drop shadow (+14, +10), zero blur, zero spread, opaque blue.
    final chain = NvFilterChain(
      segments: [
        (
          filter: null,
          shadow: const NvDropShadowStage(
            dx: 14,
            dy: 10,
            sigma: 0,
            spread: 0,
            color: Color(0xFF0000FF),
          ),
        ),
      ],
    );
    final img = await _renderChainToImage(chain);
    final fg = await _pixelAt(img, 60, 60);
    final shadow = await _pixelAt(img, 86, 60); // x in [54..94], y in [50..90] outside red [40..80]
    final bg = await _pixelAt(img, 10, 10);
    expect(fg.r, greaterThan(230));
    expect(fg.b, lessThan(20));
    expect(shadow.b, greaterThan(220));
    expect(shadow.r, lessThan(20));
    expect(bg.r, greaterThan(240));
    expect(bg.g, greaterThan(240));
    expect(bg.b, greaterThan(240));
    img.dispose();
  });

  test('Flutter drop shadow positive spread expands halo around box on all sides', () async {
    final chain = NvFilterChain(
      segments: [
        (
          filter: null,
          shadow: const NvDropShadowStage(
            dx: 0,
            dy: 0,
            sigma: 0,
            spread: 8,
            color: Color(0xFF00AA00),
          ),
        ),
      ],
    );
    final img = await _renderChainToImage(chain);
    final fg = await _pixelAt(img, 60, 60);
    final leftHalo = await _pixelAt(img, 35, 60); // 5px left of box (within 8px spread)
    final outside = await _pixelAt(img, 20, 60);  // 20px left of box (outside spread)
    expect(fg.r, greaterThan(230));
    expect(leftHalo.g, greaterThan(140));
    expect(leftHalo.r, lessThan(30));
    expect(outside.r, greaterThan(240));
    expect(outside.b, greaterThan(240));
    img.dispose();
  });

  test('Flutter drop shadow chains with subsequent color matrix filter', () async {
    // Invert matrix turns red foreground -> cyan and green shadow -> magenta.
    final invert = ui.ColorFilter.matrix(const <double>[
      -1, 0, 0, 0, 255,
      0, -1, 0, 0, 255,
      0, 0, -1, 0, 255,
      0, 0, 0, 1, 0,
    ]);
    final chain = NvFilterChain(
      segments: [
        (
          filter: null,
          shadow: const NvDropShadowStage(
            dx: 16,
            dy: 0,
            sigma: 0,
            spread: 0,
            color: Color(0xFF00FF00),
          ),
        ),
        (filter: invert, shadow: null),
      ],
    );
    final img = await _renderChainToImage(chain);
    final fg = await _pixelAt(img, 60, 60);
    final sh = await _pixelAt(img, 88, 60);
    // Inverted red = cyan (0, 255, 255)
    expect(fg.r, lessThan(30));
    expect(fg.g, greaterThan(220));
    expect(fg.b, greaterThan(220));
    // Inverted green = magenta (255, 0, 255)
    expect(sh.r, greaterThan(220));
    expect(sh.g, lessThan(30));
    expect(sh.b, greaterThan(220));
    img.dispose();
  });

  test('NvFilterListView decodes drop-shadow stages cleanly', () {
    final bytes = _encodeStages([
      (kind: nvFilterStageDropShadow, f: [4.0, 6.0, 2.0, 3.0], color: 0xFF112233),
    ]);
    final view = NvFilterListView.tryDecode(bytes);
    expect(view, isNotNull);
    expect(view!.stageCount, 1);
    expect(view.stageKind(0), nvFilterStageDropShadow);
    expect(view.stageF(0, 0), closeTo(4.0, 1e-4));
    expect(view.stageF(0, 3), closeTo(3.0, 1e-4));
    final sh = NvDropShadowStage(dx: 4.0, dy: 6.0, sigma: 2.0, spread: 3.0, color: const Color(0xFF112233));
    expect(nvBuildDropShadowImageFilter(sh, ui.ImageFilter.blur(sigmaX: 1.0, sigmaY: 1.0)), isNotNull);
  });

  test('nvPaintBackdropFilter pushes per-segment BackdropFilterLayers', () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    Future<List<BackdropFilterLayer>> paintBackdrop(List<({int kind, List<double> f, int color})> stages) async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 120, 120));
      final red = b.node(const Rect.fromLTWH(20, 40, 40, 40), parent: root);
      final glass = b.node(const Rect.fromLTWH(40, 40, 40, 40), parent: root);
      b.bits(visualShape, red, VisualTable.background, packRgba(255, 0, 0));
      b.bits(visualShape, glass, VisualTable.backdropFilter, 7);
      final res = InMemorySceneResources({7: (VisualTable.filterResourceKind, _encodeStages(stages))});
      final rootLayer = OffsetLayer();
      final ctx = _TestPaintingContext(rootLayer, const Rect.fromLTWH(0, 0, 120, 120));
      NvScenePainter().paintWithContext(ctx, b.tree(resources: res), Offset.zero, resources: res);
      ctx.finish();
      final layers = <BackdropFilterLayer>[];
      void visit(Layer? node) {
        for (var cur = node; cur != null; cur = cur.nextSibling) {
          if (cur is BackdropFilterLayer) layers.add(cur);
          if (cur is ContainerLayer) visit(cur.firstChild);
        }
      }
      visit(rootLayer.firstChild);
      return layers;
    }

    const shadow = (kind: nvFilterStageDropShadow, f: <double>[16, 0, 0, 0], color: 0xFF0000FF);
    const invert = (kind: nvFilterStageMatrix, f: <double>[-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0], color: 0);
    final onlyShadow = await paintBackdrop([shadow]);
    expect(onlyShadow, hasLength(1));
    expect(onlyShadow.single.blendMode, BlendMode.dstOver);

    final invertThenShadow = await paintBackdrop([invert, shadow]);
    expect(invertThenShadow, hasLength(2));
    expect(invertThenShadow[0].blendMode, BlendMode.srcOver);
    expect(invertThenShadow[1].blendMode, BlendMode.dstOver);

    final shadowThenInvert = await paintBackdrop([shadow, invert]);
    expect(shadowThenInvert, hasLength(2));
    expect(shadowThenInvert[0].blendMode, BlendMode.dstOver);
    expect(shadowThenInvert[1].blendMode, BlendMode.srcOver);
  });
}
