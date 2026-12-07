import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_shader_flutter/nativeview_shader_flutter.dart';

final _shaderShape =
    TableShape(ShaderTable.key, ShaderTable.words, !ShaderTable.dense, ShaderTable.defaults);

NvSceneTree _shaderScene({
  required int preset,
  int sourceId = 0,
  int uniformsId = 0,
  double timeS = 0.0,
  int shaderFlags = NvShaderFlags.defaultFlags,
  double borderRadius = 0.0,
  int cornerCurve = NvCornerCurve.circular,
  Rect shaderRect = const Rect.fromLTWH(0, 0, 64, 48),
  Key64 frameId = const Key64(1, 0),
  List<int> dirtyResources = const <int>[],
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 64, 48));
  final node = b.node(shaderRect, parent: root);
  b
    ..pinSlot(_shaderShape, 29)
    ..bits(_shaderShape, node, ShaderTable.preset, preset)
    ..bits(_shaderShape, node, ShaderTable.source, sourceId)
    ..bits(_shaderShape, node, ShaderTable.uniforms, uniformsId)
    ..f32(_shaderShape, node, ShaderTable.timeS, timeS)
    ..bits(_shaderShape, node, ShaderTable.shaderFlags, shaderFlags)
    ..primarySlot(node, 29);
  if (borderRadius > 0.0 || cornerCurve != NvCornerCurve.circular) {
    b
      ..f32(visualShape, node, VisualTable.borderRadius, borderRadius)
      ..bits(visualShape, node, VisualTable.cornerCurve, cornerCurve);
  }
  return b.tree(frameId: frameId, dirtyResources: dirtyResources);
}

bool _pixelNear((int, int, int, int) a, (int, int, int, int) b, {int tol = 2}) =>
    (a.$1 - b.$1).abs() <= tol &&
    (a.$2 - b.$2).abs() <= tol &&
    (a.$3 - b.$3).abs() <= tol &&
    (a.$4 - b.$4).abs() <= tol;

void main() {
  test('renders all 5 built-in presets and custom fallback with cached ui.Image parity', () async {
    final shaderPainter = NvShaderTablePainter();
    var repaints = 0;
    shaderPainter.repaint.addListener(() => repaints++);
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[shaderPainter]);

    const presets = <int>[
      NvShaderPreset.meshGradient,
      NvShaderPreset.auroraGlow,
      NvShaderPreset.rippleWave,
      NvShaderPreset.noiseGrain,
      NvShaderPreset.chromaticGlass,
      NvShaderPreset.custom,
    ];

    for (final preset in presets) {
      // Frame 1 triggers async ui.Image render and fires repaint listener when ready.
      await rasterize(64, 48, (c) {
        final saves = c.getSaveCount();
        painter.paint(c, _shaderScene(preset: preset, timeS: 0.5), Offset.zero);
        expect(c.getSaveCount(), saves);
      });
      await shaderPainter.imageCache.drainPending();

      // Frame 2 hits the cached ui.Image synchronously and matches evalShaderPresetRgba!
      final px = await rasterize(64, 48, (c) {
        painter.paint(c, _shaderScene(preset: preset, timeS: 0.5), Offset.zero);
      });

      final sampleCoords = <(int, int)>[(4, 4), (32, 24), (58, 42)];
      for (final (x, y) in sampleCoords) {
        final got = pixelAt(px, 64, x, y);
        final expected = evalShaderPresetRgba(preset, (x + 0.5) / 64.0, (y + 0.5) / 48.0, 0.5);
        expect(
          _pixelNear(got, expected),
          isTrue,
          reason: 'preset=$preset at ($x,$y): got=$got expected=$expected',
        );
      }
    }

    expect(repaints, presets.length);
    expect(shaderPainter.imageCacheLength, presets.length);
    painter.dispose();
  });

  test('uniform resource overrides, warm-frame caching, and dirty resource invalidation', () async {
    final shaderPainter = NvShaderTablePainter();
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[shaderPainter]);

    final redUniforms = encodeShaderUniforms(<String, NvShaderUniformValue>{
      'uColorA': NvShaderColor.rgba(255, 0, 0),
      'uColorB': NvShaderColor.rgba(255, 0, 0),
      'uColorC': NvShaderColor.rgba(255, 0, 0),
      'uColorD': NvShaderColor.rgba(255, 0, 0),
    })!;
    final greenUniforms = encodeShaderUniforms(<String, NvShaderUniformValue>{
      'uColorA': NvShaderColor.rgba(0, 255, 0),
      'uColorB': NvShaderColor.rgba(0, 255, 0),
      'uColorC': NvShaderColor.rgba(0, 255, 0),
      'uColorD': NvShaderColor.rgba(0, 255, 0),
    })!;

    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      1: (ShaderTable.uniformsResourceKind, redUniforms),
    });

    await rasterize(64, 48, (c) {
      painter.paint(
        c,
        _shaderScene(preset: NvShaderPreset.meshGradient, uniformsId: 1, frameId: const Key64(1, 0)),
        Offset.zero,
        resources: resources,
      );
    });
    await shaderPainter.imageCache.drainPending();

    final redPx = await rasterize(64, 48, (c) {
      painter.paint(
        c,
        _shaderScene(preset: NvShaderPreset.meshGradient, uniformsId: 1, frameId: const Key64(2, 0)),
        Offset.zero,
        resources: resources,
      );
    });
    expect(shaderPainter.uniformDecodeCount, 1, reason: 'warm frame reuses decoded uniforms');
    expect(pixelAt(redPx, 64, 32, 24), (255, 0, 0, 255));

    // Mark uniform resource 1 dirty with green colors -> evicts old image & decodes once more.
    resources.map[1] = (ShaderTable.uniformsResourceKind, greenUniforms);
    await rasterize(64, 48, (c) {
      painter.paint(
        c,
        _shaderScene(
          preset: NvShaderPreset.meshGradient,
          uniformsId: 1,
          frameId: const Key64(3, 0),
          dirtyResources: const <int>[1],
        ),
        Offset.zero,
        resources: resources,
      );
    });
    await shaderPainter.imageCache.drainPending();

    final greenPx = await rasterize(64, 48, (c) {
      painter.paint(
        c,
        _shaderScene(preset: NvShaderPreset.meshGradient, uniformsId: 1, frameId: const Key64(4, 0)),
        Offset.zero,
        resources: resources,
      );
    });
    expect(shaderPainter.uniformDecodeCount, 2);
    expect(pixelAt(greenPx, 64, 32, 24), (0, 255, 0, 255));
    painter.dispose();
  });

  test('honors SHADER_FLAG_CLIP_TO_BOUNDS with rounded borderRadius and passes ShaderSource to FragmentProgram resolver',
      () async {
    NvShaderSourceView? seenSource;
    final shaderPainter = NvShaderTablePainter(
      fragmentProgramResolver: (int preset, NvShaderSourceView? source) {
        seenSource = source;
        return null;
      },
    );
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[shaderPainter]);

    final srcBytes = encodeShaderSource(sksl: 'half4 main(float2 p) { return half4(1.0); }')!;
    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      2: (ShaderTable.sourceResourceKind, srcBytes),
    });

    // Clipped with borderRadius 20 -> corner (1, 1) transparent, center opaque.
    await rasterize(64, 48, (c) {
      painter.paint(
        c,
        _shaderScene(
          preset: NvShaderPreset.custom,
          sourceId: 2,
          borderRadius: 20.0,
          shaderFlags: NvShaderFlags.clipToBounds,
        ),
        Offset.zero,
        resources: resources,
      );
    });
    await shaderPainter.imageCache.drainPending();
    expect(seenSource?.sksl, contains('main'));

    final clippedPx = await rasterize(64, 48, (c) {
      painter.paint(
        c,
        _shaderScene(
          preset: NvShaderPreset.custom,
          sourceId: 2,
          borderRadius: 20.0,
          shaderFlags: NvShaderFlags.clipToBounds,
        ),
        Offset.zero,
        resources: resources,
      );
    });
    expect(pixelAt(clippedPx, 64, 1, 1).$4, 0, reason: 'corner clipped when clipToBounds is set');
    expect(pixelAt(clippedPx, 64, 32, 24), (15, 23, 42, 255));

    // Unclipped (shaderFlags = 0) -> corner (1, 1) painted even when borderRadius is set on visual.
    final unclippedPx = await rasterize(64, 48, (c) {
      painter.paint(
        c,
        _shaderScene(
          preset: NvShaderPreset.custom,
          sourceId: 2,
          borderRadius: 20.0,
          shaderFlags: 0,
        ),
        Offset.zero,
        resources: resources,
      );
    });
    expect(pixelAt(unclippedPx, 64, 1, 1), (15, 23, 42, 255), reason: 'corner unclipped when clipToBounds is cleared');
    painter.dispose();
  });

  test('bounded LRU cache evicts oldest entries and trims cleanly on onMemoryPressure & dispose', () async {
    final shaderPainter = NvShaderTablePainter(maxCacheEntries: 4);
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[shaderPainter]);

    for (var i = 0; i < 6; i++) {
      await rasterize(64, 48, (c) {
        painter.paint(
          c,
          _shaderScene(preset: NvShaderPreset.meshGradient, timeS: i.toDouble()),
          Offset.zero,
        );
      });
      await shaderPainter.imageCache.drainPending();
    }
    expect(shaderPainter.imageCacheLength, 4, reason: 'LRU cache bounded at maxCacheEntries=4');

    // Moderate pressure trims to maxCacheEntries ~/ 2 = 2.
    painter.trimMemory(NvMemoryPressureLevel.moderate);
    expect(shaderPainter.imageCacheLength, 2);

    // Background pressure trims to maxCacheEntries ~/ 4 = 1.
    painter.trimMemory(NvMemoryPressureLevel.background);
    expect(shaderPainter.imageCacheLength, 1);

    // Critical pressure clears completely.
    painter.trimMemory(NvMemoryPressureLevel.critical);
    expect(shaderPainter.imageCacheLength, 0);

    // Dispose marks cache disposed and keeps subsequent paint calls safe no-ops.
    painter.dispose();
    expect(shaderPainter.imageCache.isDisposed, isTrue);
    final ui.PictureRecorder rec = ui.PictureRecorder();
    final canvas = Canvas(rec);
    shaderPainter.onMemoryPressure(NvMemoryPressureLevel.critical);
    rec.endRecording().dispose();
    expect(canvas, isNotNull);
  });

  test('in-flight onReady fanout, overflow-safe quantizeTime, DPR raster dims, continuous corners, and ANIMATE/PAUSED clock',
      () async {
    // P1 #17: Second caller joining an already in-flight decode MUST receive its `onReady` callback!
    final cache = NvShaderImageCache();
    var readyA = 0;
    var readyB = 0;
    const key = (NvShaderPreset.meshGradient, 0, 0, 16, 16);
    expect(cache.resolveOrRequest(key, timeS: 0.0, onReady: () => readyA++), isNull);
    expect(cache.inFlightCount, 1);
    expect(cache.resolveOrRequest(key, timeS: 0.0, onReady: () => readyB++), isNull);
    await cache.drainPending();
    expect(readyA, 1);
    expect(readyB, 1, reason: 'second caller sharing an in-flight decode must be notified');
    cache.dispose();

    // P1 #19 & #20: DPR scaling, huge finite rect aspect clamp, and overflow-safe quantizeTime(1e30).
    var fakeMicros = 1000000; // 1.0s
    final shaderPainter = NvShaderTablePainter(
      nowMicros: () => fakeMicros,
      liveTickerEnabled: false,
    );
    expect(shaderPainter.quantizeTime(1.25), 75);
    expect(shaderPainter.dequantizeTime(75), 1.25);
    expect(shaderPainter.quantizeTime(1e30), 1000000000000000);
    expect(shaderPainter.quantizeTime(-1e30), -1000000000000000);
    expect(shaderPainter.quantizeTime(double.nan), 0);

    expect(shaderPainter.resolveRasterDimensions(const Rect.fromLTWH(0, 0, 64, 48), 2.0), (128, 96));
    expect(shaderPainter.resolveRasterDimensions(const Rect.fromLTWH(0, 0, 1e20, 5e19), 2.0), (2048, 1024));

    // P1 #8: Monotonic ANIMATE / PAUSED / resume / base time reset.
    const animFlags = NvShaderFlags.clipToBounds | NvShaderFlags.animate;
    const pausedFlags = animFlags | NvShaderFlags.paused;
    expect(shaderPainter.resolveTimeS(1, 1.0, animFlags), closeTo(1.0, 1e-4));
    fakeMicros = 1500000;
    expect(shaderPainter.resolveTimeS(1, 1.0, animFlags), closeTo(1.5, 1e-4));
    fakeMicros = 2250000;
    expect(shaderPainter.resolveTimeS(1, 1.0, pausedFlags), closeTo(2.25, 1e-4));
    fakeMicros = 9000000;
    expect(shaderPainter.resolveTimeS(1, 1.0, pausedFlags), closeTo(2.25, 1e-4));
    expect(shaderPainter.resolveTimeS(1, 1.0, animFlags), closeTo(2.25, 1e-4));
    fakeMicros = 9500000;
    expect(shaderPainter.resolveTimeS(1, 1.0, animFlags), closeTo(2.75, 1e-4));
    expect(shaderPainter.resolveTimeS(1, 5.0, animFlags), closeTo(5.0, 1e-4));

    // P1 #9: Continuous corner curve clipping + DPR 2.0 raster sizing in live scene paint.
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[shaderPainter]);
    final scene = _shaderScene(
      preset: NvShaderPreset.custom,
      borderRadius: 20.0,
      cornerCurve: NvCornerCurve.continuous,
      shaderFlags: animFlags,
    );
    await rasterize(64, 48, (c) {
      painter.paint(c, scene, Offset.zero, devicePixelRatio: 2.0);
    });
    expect(shaderPainter.hasLiveAnimatedNodes, isTrue);
    await shaderPainter.imageCache.drainPending();
    final px = await rasterize(64, 48, (c) {
      painter.paint(c, scene, Offset.zero, devicePixelRatio: 2.0);
    });
    expect(pixelAt(px, 64, 1, 1).$4, 0, reason: 'continuous corner clips corner pixel');
    expect(pixelAt(px, 64, 32, 24), (15, 23, 42, 255));
    painter.dispose();
  });
}
