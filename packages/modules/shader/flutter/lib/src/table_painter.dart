/// Opt-in [NvTablePainter] for `nv.shader` ([ShaderTable]) supporting an optional
/// `ui.FragmentProgram` custom shader hook plus built-in bounded-LRU `ui.Image` preset rendering
/// via [renderShaderPresetRgba], monotonic `ANIMATE`/`PAUSED` clocks, DPR scaling, and G2
/// continuous corner clipping.
library;

import 'dart:async' show Timer, scheduleMicrotask;
import 'dart:collection' show LinkedHashMap;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show Listenable, visibleForTesting;
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart' show SchedulerBinding;
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_shader_dart/nativeview_shader_dart.dart';

import 'cache.dart';
import 'fragment_binding.dart';

/// Optional hook returning a compiled Flutter [ui.FragmentProgram] for `(preset, source)`.
typedef NvFragmentProgramResolver = ui.FragmentProgram? Function(
  int preset,
  NvShaderSourceView? source,
);

/// Optional uniform binder invoked when painting with a [ui.FragmentShader] returned by
/// [NvFragmentProgramResolver].
typedef NvFragmentShaderBinder = void Function(
  ui.FragmentShader shader,
  Size size,
  double timeS,
  int preset,
  NvShaderUniformsView? uniforms,
  NvShaderSourceView? source,
);

final class _ShaderAnimClock {
  _ShaderAnimClock(this.baseTimeBits, this.baseTimeS, this.startedAtMicros);

  int baseTimeBits;
  double baseTimeS;
  double accumulatedS = 0.0;
  int? startedAtMicros;
}

/// Paints `nv.shader` (`packages/modules/shader`) rows onto Flutter's [Canvas]:
/// - Decodes `nv.res.shader_uniforms` and `nv.res.shader_source` resources (cached per version).
/// - When [fragmentProgramResolver] returns a [ui.FragmentProgram], paints via cached live
///   [ui.FragmentShader] instances (never disposed synchronously mid-frame) translated to
///   `(rect.left, rect.top)` so `FlutterFragCoord()` starts at `(0, 0)`.
/// - Otherwise rasterizes built-in presets via [renderShaderPresetRgba] into a bounded LRU
///   [NvShaderImageCache] keyed by `(preset, uniformVersion, quantizedTime, width, height)`,
///   notifying [repaint] when an async `ui.Image` decode finishes.
/// - Honors [NvShaderFlags.animate]/[NvShaderFlags.paused] via a monotonic clock and
///   [NvShaderFlags.clipToBounds] with circular or G2 continuous squircle corner clipping.
final class NvShaderTablePainter extends NvTablePainter {
  NvShaderTablePainter({
    NvShaderImageCache? imageCache,
    this.fragmentBinding,
    this.fragmentProgramResolver,
    this.fragmentShaderBinder,
    this.maxCacheEntries = 64,
    this.maxRasterDimension = NvShaderPolicy.maxShaderRasterDim,
    this.timeQuantizeHz = 60.0,
    this.devicePixelRatio,
    int Function()? nowMicros,
    this.liveTickerEnabled = true,
  })  : assert(maxCacheEntries > 0, 'maxCacheEntries must be positive'),
        assert(maxRasterDimension > 0, 'maxRasterDimension must be positive'),
        assert(timeQuantizeHz > 0.0, 'timeQuantizeHz must be positive'),
        imageCache = imageCache ?? NvShaderImageCache(maxEntries: maxCacheEntries),
        _ownsCache = imageCache == null,
        _nowMicros = nowMicros ?? _defaultNowMicros;

  static const Key64 key = ShaderTable.key;
  static const double _maxQuantizeBucket = 1e15;
  static const int _maxTrackedClocks = 256;
  static const Duration _frameTickInterval = Duration(milliseconds: 16);
  static final Stopwatch _monotonicClock = Stopwatch()..start();

  static int _defaultNowMicros() => _monotonicClock.elapsedMicroseconds;

  final NvShaderImageCache imageCache;
  final bool _ownsCache;
  final NvFragmentShaderBinding? fragmentBinding;
  final NvFragmentProgramResolver? fragmentProgramResolver;
  final NvFragmentShaderBinder? fragmentShaderBinder;
  final int maxCacheEntries;
  final int maxRasterDimension;
  final double timeQuantizeHz;
  final double? devicePixelRatio;
  final int Function() _nowMicros;
  final bool liveTickerEnabled;

  final NvRepaintNotifier _repaint = NvRepaintNotifier();
  final Paint _paint = Paint()
    ..isAntiAlias = true
    ..filterQuality = FilterQuality.low;
  final Expando<ResourceVersions> _versionsByResources =
      Expando<ResourceVersions>('NvShaderTablePainter.versions');
  final Map<(int, int), NvShaderUniformsView?> _uniformsCache = <(int, int), NvShaderUniformsView?>{};
  final Map<(int, int), NvShaderSourceView?> _sourceCache = <(int, int), NvShaderSourceView?>{};
  final LinkedHashMap<(ui.FragmentProgram, int), ui.FragmentShader> _fragmentShaders =
      LinkedHashMap<(ui.FragmentProgram, int), ui.FragmentShader>();
  final LinkedHashMap<int, _ShaderAnimClock> _nodeClocks = LinkedHashMap<int, _ShaderAnimClock>();
  final Set<int> _liveNodesInFrame = <int>{};
  Timer? _animTimer;
  bool _disposed = false;
  int _uniformDecodeCount = 0;

  @visibleForTesting
  int get uniformDecodeCount => _uniformDecodeCount;

  @visibleForTesting
  int get imageCacheLength => imageCache.length;

  @visibleForTesting
  int get cachedFragmentShaderCount => _fragmentShaders.length;

  @visibleForTesting
  int get trackedClockCount => _nodeClocks.length;

  @visibleForTesting
  bool get hasLiveAnimatedNodes => _liveNodesInFrame.isNotEmpty;

  @override
  Key64 get tableKey => ShaderTable.key;

  @override
  Listenable get repaint => _repaint;

  ResourceVersions _versionsFor(NvSceneResources resources) =>
      _versionsByResources[resources] ??= ResourceVersions();

  static void _deferDisposeShader(ui.FragmentShader shader) {
    try {
      SchedulerBinding.instance.addPostFrameCallback((_) => shader.dispose());
      return;
    } catch (_) {
      // Headless `dart:ui` tests run without `SchedulerBinding`.
    }
    scheduleMicrotask(shader.dispose);
  }

  void _evictVersion(int retiredVersion) {
    _uniformsCache.removeWhere((k, _) => k.$2 == retiredVersion);
    _sourceCache.removeWhere((k, _) => k.$2 == retiredVersion);
    imageCache.evictUniformVersion(retiredVersion);
  }

  void _notifyReady() {
    if (!_disposed) {
      _repaint.notifyRepaint();
    }
  }

  void _syncAnimTimer() {
    if (_disposed || !liveTickerEnabled || _liveNodesInFrame.isEmpty) {
      _animTimer?.cancel();
      _animTimer = null;
      return;
    }
    _animTimer ??= Timer(_frameTickInterval, () {
      _animTimer = null;
      if (!_disposed && _liveNodesInFrame.isNotEmpty) {
        _notifyReady();
        _syncAnimTimer();
      }
    });
  }

  @override
  void onFrame(NvSceneTree tree, NvSceneResources? resources) {
    if (resources != null) {
      _versionsFor(resources).observeScene(tree.s, onRetired: _evictVersion);
    }
    _liveNodesInFrame.clear();
    final table = tree.s.findTable(ShaderTable.key);
    if (table != null && table.rowCount > 0) {
      for (var r = 0; r < table.rowCount; r++) {
        final flags = table.u32(r, ShaderTable.shaderFlags);
        if (NvShaderFlags.isRunning(flags)) {
          _liveNodesInFrame.add(table.owner(r));
        }
      }
    }
    _syncAnimTimer();
  }

  NvShaderUniformsView? _decodeUniforms(
    NvSceneResources? resources,
    ResourceVersions? versions,
    int uniformsId,
  ) {
    if (uniformsId == 0 || resources == null || versions == null) {
      return null;
    }
    final key = (uniformsId, versions.versionOf(uniformsId));
    if (_uniformsCache.containsKey(key)) {
      final hit = _uniformsCache.remove(key);
      _uniformsCache[key] = hit;
      return hit;
    }
    _uniformDecodeCount++;
    final bytes = resources.payload(uniformsId, expectedKind: ShaderTable.uniformsResourceKind);
    final decoded = (bytes != null && bytes.isNotEmpty) ? NvShaderUniformsView.tryDecode(bytes) : null;
    if (_uniformsCache.length >= maxCacheEntries) {
      _uniformsCache.remove(_uniformsCache.keys.first);
    }
    _uniformsCache[key] = decoded;
    return decoded;
  }

  NvShaderSourceView? _decodeSource(
    NvSceneResources? resources,
    ResourceVersions? versions,
    int sourceId,
  ) {
    if (sourceId == 0 || resources == null || versions == null) {
      return null;
    }
    final key = (sourceId, versions.versionOf(sourceId));
    if (_sourceCache.containsKey(key)) {
      final hit = _sourceCache.remove(key);
      _sourceCache[key] = hit;
      return hit;
    }
    final bytes = resources.payload(sourceId, expectedKind: ShaderTable.sourceResourceKind);
    final decoded = (bytes != null && bytes.isNotEmpty) ? NvShaderSourceView.tryDecode(bytes) : null;
    if (_sourceCache.length >= maxCacheEntries) {
      _sourceCache.remove(_sourceCache.keys.first);
    }
    _sourceCache[key] = decoded;
    return decoded;
  }

  /// Overflow- and `dart2js`-53-bit-safe 60 Hz quantization matching `ShaderPaintState`.
  @visibleForTesting
  int quantizeTime(double timeS) {
    final t = sanitizeShaderF32(timeS);
    final scaled = (t * timeQuantizeHz).clamp(-_maxQuantizeBucket, _maxQuantizeBucket);
    return scaled.round();
  }

  @visibleForTesting
  double dequantizeTime(int bucket) => sanitizeShaderF32(bucket / timeQuantizeHz);

  /// Quantizes device pixel scale (`iScale`) into deterministic 1/1000th buckets matching C++ `quantize_scale`.
  @visibleForTesting
  int quantizeScale(double scale) {
    final s = (scale.isFinite && scale > 0.0) ? sanitizeShaderF32(scale) : 1.0;
    return (s * 1000.0).clamp(1.0, 1e9).round();
  }

  /// Computes DPR-scaled bounded integer raster dimensions `(w, h)` preserving aspect ratio in
  /// `double` before integer conversion.
  @visibleForTesting
  (int, int) resolveRasterDimensions(Rect rect, double dpr) {
    final lw = rect.width;
    final lh = rect.height;
    if (!lw.isFinite || !lh.isFinite || lw <= 0.0 || lh <= 0.0) {
      return (0, 0);
    }
    final s = (dpr.isFinite && dpr > 0.0) ? dpr.clamp(1.0, 4.0) : 1.0;
    final cap = maxRasterDimension.toDouble();
    var pw = (lw * s).ceilToDouble();
    var ph = (lh * s).ceilToDouble();
    if (!pw.isFinite || !ph.isFinite) {
      final maxL = lw > lh ? lw : lh;
      pw = ((lw / maxL) * cap).floorToDouble();
      ph = ((lh / maxL) * cap).floorToDouble();
    } else if (pw > cap || ph > cap) {
      final ratio = cap / (pw > ph ? pw : ph);
      pw = (pw * ratio).floorToDouble();
      ph = (ph * ratio).floorToDouble();
    }
    return (
      pw.clamp(1.0, cap).toInt(),
      ph.clamp(1.0, cap).toInt(),
    );
  }

  /// Resolves effective `iTime` for [nodeId] honoring `SHADER_FLAG_ANIMATE` and `SHADER_FLAG_PAUSED`.
  @visibleForTesting
  double resolveTimeS(int nodeId, double rowTimeS, int flags) {
    final base = sanitizeShaderF32(rowTimeS);
    if (!NvShaderFlags.isAnimate(flags)) {
      _nodeClocks.remove(nodeId);
      return base;
    }
    final now = _nowMicros();
    final baseBits = f32ToBits(base);
    final paused = NvShaderFlags.isPaused(flags);

    var clock = _nodeClocks.remove(nodeId);
    if (clock == null) {
      while (_nodeClocks.length >= _maxTrackedClocks) {
        _nodeClocks.remove(_nodeClocks.keys.first);
      }
      clock = _ShaderAnimClock(baseBits, base, paused ? null : now);
    } else if (clock.baseTimeBits != baseBits) {
      clock
        ..baseTimeBits = baseBits
        ..baseTimeS = base
        ..accumulatedS = 0.0
        ..startedAtMicros = paused ? null : now;
    }

    final double resolved;
    if (paused) {
      final started = clock.startedAtMicros;
      if (started != null) {
        if (now >= started) {
          clock.accumulatedS += (now - started) * 1e-6;
        }
        clock.startedAtMicros = null;
      }
      resolved = sanitizeShaderF32(clock.baseTimeS + clock.accumulatedS);
    } else {
      final started = clock.startedAtMicros ?? now;
      clock.startedAtMicros = started;
      final elapsed = clock.accumulatedS + (now >= started ? (now - started) * 1e-6 : 0.0);
      resolved = sanitizeShaderF32(clock.baseTimeS + elapsed);
    }
    _nodeClocks[nodeId] = clock;
    return resolved;
  }

  /// Resolves a `(program, bindingEntry)` pair once per paint so a program returned by
  /// [resolver] is never paired with an unrelated [binding] slot layout.
  @visibleForTesting
  static (P?, NvFlutterShaderProgram?) resolveFragmentTarget<P>({
    required int preset,
    required NvShaderSourceView? source,
    required P? Function(int preset, NvShaderSourceView? source)? resolver,
    required NvFragmentShaderBinding? binding,
    required P? Function(NvFlutterShaderProgram entry) programOf,
  }) {
    final fromResolver = resolver?.call(preset, source);
    if (fromResolver != null) {
      return (fromResolver, null);
    }
    final entry = binding?.resolveEntry(preset, source);
    if (entry != null) {
      final boundProgram = programOf(entry);
      if (boundProgram != null) {
        return (boundProgram, entry);
      }
    }
    return (null, null);
  }

  /// Dispatches uniform binding for a resolved `(program, bindingEntry)`:
  /// - When [bindingEntry] is non-null (program came from [fragmentBinding]), packs its exact
  ///   declared slot layout — including 0-uniform programs (zero `setFloat` calls).
  /// - Otherwise (program came from [fragmentProgramResolver] without [fragmentShaderBinder]),
  ///   writes the default `(width, height, timeS)` built-ins at slots `0..2`.
  @visibleForTesting
  static void bindResolvedFragmentUniforms(
    NvFloatUniformSetter setFloat, {
    required NvFlutterShaderProgram? bindingEntry,
    required Size size,
    required double timeS,
    required double scale,
    required NvShaderUniformsView? uniforms,
  }) {
    if (bindingEntry != null) {
      bindingEntry.packUniformFloats(
        setFloat,
        size: size,
        timeS: timeS,
        scale: scale,
        uniforms: uniforms,
      );
    } else {
      setFloat(0, size.width);
      setFloat(1, size.height);
      setFloat(2, timeS);
    }
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (_disposed || !rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final resources = ctx.resources;
    final versions = resources == null
        ? null
        : (_versionsFor(resources)..observeScene(ctx.tree.s, onRetired: _evictVersion));

    final nodeId = ctx.tree.s.nodeId(index);
    final preset = table.enumValue(row, ShaderTable.preset);
    final sourceId = table.resource(row, ShaderTable.source);
    final uniformsId = table.resource(row, ShaderTable.uniforms);
    final rawTimeS = sanitizeShaderF32(table.f32(row, ShaderTable.timeS));
    final flags = table.u32(row, ShaderTable.shaderFlags);
    final timeS = resolveTimeS(nodeId, rawTimeS, flags);
    if (NvShaderFlags.isRunning(flags)) {
      _liveNodesInFrame.add(nodeId);
      _syncAnimTimer();
    }

    final uniforms = _decodeUniforms(resources, versions, uniformsId);
    final source = _decodeSource(resources, versions, sourceId);
    final clipToBounds = NvShaderFlags.isClipToBounds(flags);

    final canvas = ctx.canvas;
    if (clipToBounds) {
      canvas.save();
      if (radius > 0.0) {
        final clampedRadius = radius.clamp(0.0, (rect.width < rect.height ? rect.width : rect.height) * 0.5);
        final visual = ctx.tree.s.findTable(VisualTable.key);
        final vr = visual == null ? -1 : ctx.tree.s.rowOf(visual, index);
        final continuous = vr >= 0 &&
            visual!.enumValue(vr, VisualTable.cornerCurve) == NvCornerCurve.continuous;
        if (continuous) {
          canvas.clipPath(nvBoxPath(rect, clampedRadius, true));
        } else {
          canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(clampedRadius)));
        }
      } else {
        canvas.clipRect(rect);
      }
    }

    try {
      final effectiveDpr = devicePixelRatio ?? ctx.devicePixelRatio;
      final (program, bindingEntry) = resolveFragmentTarget<ui.FragmentProgram>(
        preset: preset,
        source: source,
        resolver: fragmentProgramResolver,
        binding: fragmentBinding,
        programOf: (NvFlutterShaderProgram entry) => entry.program,
      );
      if (program != null) {
        _paintFragmentProgram(
          canvas,
          rect,
          nodeId,
          program,
          bindingEntry,
          preset,
          timeS,
          effectiveDpr,
          uniforms,
          source,
        );
        return;
      }

      final (w, h) = resolveRasterDimensions(rect, effectiveDpr);
      if (w <= 0 || h <= 0) return;
      final uniformVersion = (uniformsId == 0 || versions == null) ? 0 : versions.versionOf(uniformsId);
      final quantizedTime = quantizeTime(timeS);
      final renderTimeS = dequantizeTime(quantizedTime);
      final sourceHash = source?.contentHash ?? const Key64(0, 0);
      final quantizedScale = quantizeScale(effectiveDpr);
      final imgKey = (preset, uniformVersion, quantizedTime, w, h, sourceHash, quantizedScale);
      final img = imageCache.resolveOrRequest(
        imgKey,
        timeS: renderTimeS,
        uniforms: uniforms,
        onReady: _notifyReady,
      );
      if (img != null) {
        _paint
          ..shader = null
          ..color = const Color(0xFFFFFFFF);
        final srcRect = Rect.fromLTWH(0.0, 0.0, img.width.toDouble(), img.height.toDouble());
        canvas.drawImageRect(img, srcRect, rect, _paint);
      } else {
        // Immediate solid center-sample fallback while the async ui.Image decode settles.
        final px = evalShaderPresetRgba(preset, 0.5, 0.5, renderTimeS, uniforms);
        _paint
          ..shader = null
          ..color = Color.fromARGB(px.$4, px.$1, px.$2, px.$3);
        canvas.drawRect(rect, _paint);
      }
    } finally {
      if (clipToBounds) {
        canvas.restore();
      }
    }
  }

  ui.FragmentShader _acquireFragmentShader(ui.FragmentProgram program, int nodeId) {
    final key = (program, nodeId);
    final existing = _fragmentShaders.remove(key);
    if (existing != null) {
      _fragmentShaders[key] = existing;
      return existing;
    }
    while (_fragmentShaders.length >= maxCacheEntries) {
      final oldestKey = _fragmentShaders.keys.first;
      final evicted = _fragmentShaders.remove(oldestKey);
      if (evicted != null) {
        _deferDisposeShader(evicted);
      }
    }
    final created = program.fragmentShader();
    _fragmentShaders[key] = created;
    return created;
  }

  void _paintFragmentProgram(
    Canvas canvas,
    Rect rect,
    int nodeId,
    ui.FragmentProgram program,
    NvFlutterShaderProgram? bindingEntry,
    int preset,
    double timeS,
    double scale,
    NvShaderUniformsView? uniforms,
    NvShaderSourceView? source,
  ) {
    final shader = _acquireFragmentShader(program, nodeId);
    final binder = fragmentShaderBinder;
    if (binder != null) {
      binder(shader, rect.size, timeS, preset, uniforms, source);
    } else {
      bindResolvedFragmentUniforms(
        shader.setFloat,
        bindingEntry: bindingEntry,
        size: rect.size,
        timeS: timeS,
        scale: scale,
        uniforms: uniforms,
      );
    }
    // Translate to `(rect.left, rect.top)` and draw at `Offset.zero & rect.size` with white paint
    // color so `FlutterFragCoord()` starts at `(0, 0)` and no prior fallback tint modulates output.
    canvas.save();
    canvas.translate(rect.left, rect.top);
    _paint
      ..color = const Color(0xFFFFFFFF)
      ..shader = shader;
    try {
      canvas.drawRect(Offset.zero & rect.size, _paint);
    } finally {
      _paint.shader = null;
      canvas.restore();
    }
  }

  @override
  void onMemoryPressure(NvMemoryPressureLevel level) {
    if (_disposed) return;
    imageCache.trimMemory(level);
    if (level == NvMemoryPressureLevel.critical) {
      _uniformsCache.clear();
      _sourceCache.clear();
      for (final shader in _fragmentShaders.values) {
        _deferDisposeShader(shader);
      }
      _fragmentShaders.clear();
    }
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _animTimer?.cancel();
    _animTimer = null;
    _liveNodesInFrame.clear();
    _nodeClocks.clear();
    _uniformsCache.clear();
    _sourceCache.clear();
    for (final shader in _fragmentShaders.values) {
      _deferDisposeShader(shader);
    }
    _fragmentShaders.clear();
    if (_ownsCache) {
      imageCache.dispose();
    }
    _repaint.dispose();
  }
}
