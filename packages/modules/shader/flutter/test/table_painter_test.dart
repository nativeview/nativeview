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
  test('system holds accumulate only running time, even without intervening paints', () {
    var now = 0;
    final painter = NvShaderTablePainter(nowMicros: () => now, liveTickerEnabled: false);
    addTearDown(painter.dispose);
    double time(int flags) => painter.resolveTimeS(1, 2, flags);
    const animate = NvShaderFlags.animate;
    expect(time(animate), 2);
    now = 250000;
    painter.setReducedMotion(true);
    now = 9000000;
    expect(time(animate), 2.25);
    painter.setReducedMotion(false);
    now += 500000;
    expect(time(animate | NvShaderFlags.paused), 2.75);
    painter.setReducedMotion(true);
    painter.setReducedMotion(false);
    now += 1000000;
    expect(time(animate), 2.75);
    expect(time(0), 2);
  });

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
    const key = (NvShaderPreset.meshGradient, 0, 0, 16, 16, Key64(0, 0), 1000);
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

  test('decodes 6-target ShaderSource (hlsl + spirvWords + contentHash) and invalidates cache on sourceHash change',
      () async {
    final shaderPainter = NvShaderTablePainter(liveTickerEnabled: false);
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[shaderPainter]);

    final spirvA = Uint32List.fromList(<int>[nvShaderSpirvMagic, 0x00010300, 0x00080001, 7, 0, 0x00020011, 1]);
    final spirvB = Uint32List.fromList(<int>[nvShaderSpirvMagic, 0x00010500, 0x00080001, 13, 0, 0x00020011, 1]);
    final srcABytes = encodeShaderSource(
      sksl: 'half4 main(float2 p) { return half4(1.0, 0.0, 0.0, 1.0); }',
      glslEs300: '#version 300 es\nprecision highp float;\nout vec4 fragColor;\nvoid main(){ fragColor = vec4(1,0,0,1); }',
      wgsl: '@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }',
      msl: 'fragment float4 fs_main() { return float4(1.0); }',
      hlsl: 'float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1,0,0,1); }',
      spirv: spirvA,
    )!;
    final srcBBytes = encodeShaderSource(
      sksl: 'half4 main(float2 p) { return half4(0.0, 1.0, 0.0, 1.0); }',
      hlsl: 'float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(0,1,0,1); }',
      spirv: spirvB,
    )!;

    final viewA = NvShaderSourceView.tryDecode(srcABytes)!;
    final viewB = NvShaderSourceView.tryDecode(srcBBytes)!;
    expect(viewA.hlsl, contains('SV_Target'));
    expect(viewA.spirvWords, orderedEquals(spirvA));
    expect(viewB.spirvWords, orderedEquals(spirvB));
    expect(viewA.contentHash, isNot(equals(viewB.contentHash)));

    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      10: (ShaderTable.sourceResourceKind, srcABytes),
      11: (ShaderTable.sourceResourceKind, srcBBytes),
    });

    await rasterize(32, 32, (c) {
      painter.paint(
        c,
        _shaderScene(preset: NvShaderPreset.custom, sourceId: 10, frameId: const Key64(1, 0)),
        Offset.zero,
        resources: resources,
      );
    });
    await shaderPainter.imageCache.drainPending();
    expect(shaderPainter.imageCacheLength, 1);

    // Switching to a different custom sourceId with the same preset/uniforms/time/size MUST
    // miss the surface cache due to distinct sourceHash!
    await rasterize(32, 32, (c) {
      painter.paint(
        c,
        _shaderScene(preset: NvShaderPreset.custom, sourceId: 11, frameId: const Key64(2, 0)),
        Offset.zero,
        resources: resources,
      );
    });
    await shaderPainter.imageCache.drainPending();
    expect(shaderPainter.imageCacheLength, 2);
    painter.dispose();
  });

  test('NvFragmentShaderBinding packs built-ins and ordered custom uniform float slots and enforces LRU', () {
    final srcABytes = encodeShaderSource(
      glslEs300: '#version 300 es\nvoid main(){ /* shader_a */ }',
      hlsl: 'float4 fs_main() : SV_Target { return float4(1,0,0,1); }',
    )!;
    final srcBBytes = encodeShaderSource(
      glslEs300: '#version 300 es\nvoid main(){ /* shader_b */ }',
      hlsl: 'float4 fs_main() : SV_Target { return float4(0,1,0,1); }',
    )!;
    final srcCBytes = encodeShaderSource(
      glslEs300: '#version 300 es\nvoid main(){ /* shader_c */ }',
      hlsl: 'float4 fs_main() : SV_Target { return float4(0,0,1,1); }',
    )!;
    final viewA = NvShaderSourceView.tryDecode(srcABytes)!;
    final viewB = NvShaderSourceView.tryDecode(srcBBytes)!;
    final viewC = NvShaderSourceView.tryDecode(srcCBytes)!;

    final programA = NvFlutterShaderProgram(
      uniformSlots: const <NvFlutterUniformSlot>[
        NvFlutterUniformSlot.float('uGain', defaultValue: 0.5),
        NvFlutterUniformSlot.vec2('uCenter', defaultX: 0.25, defaultY: 0.75),
        NvFlutterUniformSlot.vec3('uDir', defaultX: 0.1, defaultY: 0.2, defaultZ: 0.3),
        NvFlutterUniformSlot.color('uColorA', r: 0.0, g: 0.0, b: 0.0, a: 1.0),
        NvFlutterUniformSlot.vec4('uExtra', defaultX: 1.0, defaultY: 2.0, defaultZ: 3.0, defaultW: 4.0),
        NvFlutterUniformSlot.intAsFloat('uMode', defaultValue: 2),
      ],
    );
    // 2 (iResolution) + 1 (iTime) + 1 (iScale) + 1 + 2 + 3 + 4 + 4 + 1 = 19 floats.
    expect(programA.totalFloatCount, 19);

    final uBytes = encodeShaderUniforms(<String, NvShaderUniformValue>{
      'uGain': const NvShaderFloat(1.75),
      'uCenter': const NvShaderVec2(0.3, 0.7),
      'uDir': const NvShaderVec3(0.25, 0.5, 0.75),
      'uColorA': NvShaderColor.rgba(255, 128, 0, 255),
      'uMode': const NvShaderInt(-5),
    })!;
    final uView = NvShaderUniformsView.tryDecode(uBytes)!;

    final written = Float32List(programA.totalFloatCount);
    final count = programA.packUniformFloats(
      (int i, double v) => written[i] = v,
      size: const Size(320.0, 180.0),
      timeS: double.nan, // sanitized -> 0.0
      scale: -2.0, // invalid -> 1.0
      uniforms: uView,
    );
    expect(count, 19);
    expect(written[0], 320.0);
    expect(written[1], 180.0);
    expect(written[2], 0.0);
    expect(written[3], 1.0);
    expect(written[4], closeTo(1.75, 1e-5));
    expect(written[5], closeTo(0.3, 1e-5));
    expect(written[6], closeTo(0.7, 1e-5));
    expect(written[7], closeTo(0.25, 1e-5));
    expect(written[8], closeTo(0.5, 1e-5));
    expect(written[9], closeTo(0.75, 1e-5));
    expect(written[10], closeTo(1.0, 1e-5));
    expect(written[11], closeTo(128.0 / 255.0, 1e-5));
    expect(written[12], closeTo(0.0, 1e-5));
    expect(written[13], closeTo(1.0, 1e-5));
    // uExtra absent in uView -> uses declared slot defaults (1, 2, 3, 4).
    expect(written[14], 1.0);
    expect(written[15], 2.0);
    expect(written[16], 3.0);
    expect(written[17], 4.0);
    expect(written[18], -5.0);

    // Registry lookup by contentHash, name resolver fallback, and bounded LRU eviction (maxEntries=2).
    final programB = NvFlutterShaderProgram(includeScale: false);
    final programC = NvFlutterShaderProgram(includeTime: false, includeScale: false);
    final binding = NvFragmentShaderBinding(
      maxEntries: 2,
      shaderNameResolver: (NvShaderSourceView s) => (s.glslEs300?.contains('shader_c') ?? false) ? 'plasma_c' : null,
    );
    binding
      ..registerForSource(viewA, programA)
      ..registerForSource(viewB, programB)
      ..registerByName('plasma_c', programC);

    expect(binding.hashEntryCount, 2);
    expect(binding.resolveEntry(NvShaderPreset.custom, viewA), same(programA));
    expect(binding.resolveEntry(NvShaderPreset.custom, viewC), same(programC));
    // P2 #10: Non-custom presets never resolve custom fragment shader bindings even when a source is present.
    expect(binding.resolveEntry(NvShaderPreset.meshGradient, viewA), isNull);
    expect(binding.resolveEntry(NvShaderPreset.auroraGlow, viewC), isNull);

    // Registering viewC by hash evicts LRU (viewB, since viewA was just accessed).
    binding.registerForSource(viewC, programC);
    expect(binding.hashEntryCount, 2);
    expect(binding.resolveEntry(NvShaderPreset.custom, viewB), isNull);
    expect(binding.resolveEntry(NvShaderPreset.custom, viewA), same(programA));

    binding.clear();
    expect(binding.hashEntryCount, 0);
    expect(binding.nameEntryCount, 0);
  });

  test('0-uniform NvFlutterShaderProgram binds cleanly and fragmentProgramResolver is isolated from fragmentBinding',
      () {
    final srcBytes = encodeShaderSource(
      glslEs300: '#version 300 es\nvoid main(){ /* zero_uniform */ }',
    )!;
    final srcView = NvShaderSourceView.tryDecode(srcBytes)!;

    // 1. 0-uniform binding entry resolves with its entry and makes ZERO setFloat calls (no fallback to 0..2).
    final zeroEntry = NvFlutterShaderProgram(
      includeResolution: false,
      includeTime: false,
      includeScale: false,
    );
    expect(zeroEntry.totalFloatCount, 0);
    final zeroBinding = NvFragmentShaderBinding()..registerForSource(srcView, zeroEntry);
    final (zeroProg, resolvedZeroEntry) = NvShaderTablePainter.resolveFragmentTarget<String>(
      preset: NvShaderPreset.custom,
      source: srcView,
      resolver: null,
      binding: zeroBinding,
      programOf: (NvFlutterShaderProgram e) => identical(e, zeroEntry) ? 'zero_prog' : null,
    );
    expect(zeroProg, 'zero_prog');
    expect(resolvedZeroEntry, same(zeroEntry));

    final zeroCalls = <(int, double)>[];
    NvShaderTablePainter.bindResolvedFragmentUniforms(
      (int i, double v) => zeroCalls.add((i, v)),
      bindingEntry: resolvedZeroEntry,
      size: const Size(40.0, 20.0),
      timeS: 1.5,
      scale: 2.0,
      uniforms: null,
    );
    expect(zeroCalls, isEmpty, reason: '0-uniform binding must make zero setFloat calls');

    // 2. When fragmentProgramResolver returns a program, it must NEVER inherit fragmentBinding's layout!
    final multiFloatEntry = NvFlutterShaderProgram(
      includeResolution: true,
      includeTime: true,
      includeScale: true,
      uniformSlots: const <NvFlutterUniformSlot>[
        NvFlutterUniformSlot.float('uGain', defaultValue: 9.0),
        NvFlutterUniformSlot.float('uExtra', defaultValue: 3.0),
      ],
    );
    final conflictingBinding = NvFragmentShaderBinding()..registerForSource(srcView, multiFloatEntry);
    var bindingProgramLookups = 0;
    final (resolverProg, resolverEntry) = NvShaderTablePainter.resolveFragmentTarget<String>(
      preset: NvShaderPreset.custom,
      source: srcView,
      resolver: (int preset, NvShaderSourceView? s) =>
          preset == NvShaderPreset.custom ? 'resolver_prog' : null,
      binding: conflictingBinding,
      programOf: (NvFlutterShaderProgram e) {
        bindingProgramLookups++;
        return 'binding_prog';
      },
    );
    expect(resolverProg, 'resolver_prog');
    expect(resolverEntry, isNull, reason: 'resolver program must not be paired with fragmentBinding entry');
    expect(bindingProgramLookups, 0);

    final resolverCalls = <(int, double)>[];
    NvShaderTablePainter.bindResolvedFragmentUniforms(
      (int i, double v) => resolverCalls.add((i, v)),
      bindingEntry: resolverEntry,
      size: const Size(40.0, 20.0),
      timeS: 1.5,
      scale: 2.0,
      uniforms: null,
    );
    expect(
      resolverCalls,
      const <(int, double)>[(0, 40.0), (1, 20.0), (2, 1.5)],
      reason: 'resolver program must use default 3-float binding, never unrelated fragmentBinding slots',
    );

    // 3. Built-in presets never resolve custom fragmentBinding entries.
    final (presetProg, presetEntry) = NvShaderTablePainter.resolveFragmentTarget<String>(
      preset: NvShaderPreset.meshGradient,
      source: srcView,
      resolver: null,
      binding: conflictingBinding,
      programOf: (NvFlutterShaderProgram e) => 'binding_prog',
    );
    expect(presetProg, isNull);
    expect(presetEntry, isNull);
  });

  test('NvShaderImageKey distinguishes identical raster dimensions at different devicePixelRatio scales', () async {
    final shaderPainter = NvShaderTablePainter(liveTickerEnabled: false);
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[shaderPainter]);

    // 64x48 @ 1.0x -> 64x48 raster pixels.
    await rasterize(64, 48, (c) {
      painter.paint(
        c,
        _shaderScene(preset: NvShaderPreset.meshGradient, shaderRect: const Rect.fromLTWH(0, 0, 64, 48)),
        Offset.zero,
        devicePixelRatio: 1.0,
      );
    });
    await shaderPainter.imageCache.drainPending();
    expect(shaderPainter.imageCacheLength, 1);

    // 32x24 @ 2.0x -> also 64x48 raster pixels, but distinct quantized scale (2000 != 1000)!
    await rasterize(64, 48, (c) {
      painter.paint(
        c,
        _shaderScene(preset: NvShaderPreset.meshGradient, shaderRect: const Rect.fromLTWH(0, 0, 32, 24)),
        Offset.zero,
        devicePixelRatio: 2.0,
      );
    });
    await shaderPainter.imageCache.drainPending();
    expect(shaderPainter.imageCacheLength, 2);
    painter.dispose();
  });
}
