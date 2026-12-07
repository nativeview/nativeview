/// Opt-in [NvTablePainter] for `nv.shader` ([ShaderTable]) supporting an optional
/// `ui.FragmentProgram` custom shader hook plus built-in bounded-LRU `ui.Image` preset rendering
/// via [renderShaderPresetRgba].
library;

import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show ChangeNotifier, Listenable, visibleForTesting;
import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_shader_dart/nativeview_shader_dart.dart';

import 'cache.dart';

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

/// Paints `nv.shader` (`packages/modules/shader`) rows onto Flutter's [Canvas]:
/// - Decodes `nv.res.shader_uniforms` and `nv.res.shader_source` resources (cached per version).
/// - When [fragmentProgramResolver] returns a [ui.FragmentProgram], paints via [ui.FragmentShader].
/// - Otherwise rasterizes built-in presets via [renderShaderPresetRgba] into a bounded LRU
///   [NvShaderImageCache] keyed by `(preset, uniformVersion, quantizedTime, width, height)`,
///   notifying [repaint] when an async `ui.Image` decode finishes.
/// - Honors [NvShaderFlags.clipToBounds] with rounded border-radius clipping.
final class NvShaderTablePainter extends NvTablePainter {
  NvShaderTablePainter({
    NvShaderImageCache? imageCache,
    this.fragmentProgramResolver,
    this.fragmentShaderBinder,
    this.maxCacheEntries = 64,
    this.maxRasterDimension = 512,
    this.timeQuantizeHz = 60.0,
  })  : assert(maxCacheEntries > 0, 'maxCacheEntries must be positive'),
        assert(maxRasterDimension > 0, 'maxRasterDimension must be positive'),
        assert(timeQuantizeHz > 0.0, 'timeQuantizeHz must be positive'),
        imageCache = imageCache ?? NvShaderImageCache(maxEntries: maxCacheEntries),
        _ownsCache = imageCache == null;

  static const Key64 key = ShaderTable.key;

  final NvShaderImageCache imageCache;
  final bool _ownsCache;
  final NvFragmentProgramResolver? fragmentProgramResolver;
  final NvFragmentShaderBinder? fragmentShaderBinder;
  final int maxCacheEntries;
  final int maxRasterDimension;
  final double timeQuantizeHz;

  final ChangeNotifier _repaint = ChangeNotifier();
  final Paint _paint = Paint()
    ..isAntiAlias = true
    ..filterQuality = FilterQuality.low;
  final Expando<ResourceVersions> _versionsByResources =
      Expando<ResourceVersions>('NvShaderTablePainter.versions');
  final Map<(int, int), NvShaderUniformsView?> _uniformsCache = <(int, int), NvShaderUniformsView?>{};
  final Map<(int, int), NvShaderSourceView?> _sourceCache = <(int, int), NvShaderSourceView?>{};
  bool _disposed = false;
  int _uniformDecodeCount = 0;

  @visibleForTesting
  int get uniformDecodeCount => _uniformDecodeCount;

  @visibleForTesting
  int get imageCacheLength => imageCache.length;

  @override
  Key64 get tableKey => ShaderTable.key;

  @override
  Listenable get repaint => _repaint;

  ResourceVersions _versionsFor(NvSceneResources resources) =>
      _versionsByResources[resources] ??= ResourceVersions();

  void _evictVersion(int retiredVersion) {
    _uniformsCache.removeWhere((k, _) => k.$2 == retiredVersion);
    _sourceCache.removeWhere((k, _) => k.$2 == retiredVersion);
    imageCache.evictUniformVersion(retiredVersion);
  }

  void _notifyReady() {
    if (!_disposed) {
      // ignore: invalid_use_of_protected_member, invalid_use_of_visible_for_testing_member
      _repaint.notifyListeners();
    }
  }

  @override
  void onFrame(NvSceneTree tree, NvSceneResources? resources) {
    if (resources != null) {
      _versionsFor(resources).observeScene(tree.s, onRetired: _evictVersion);
    }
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

  int _quantizeTime(double timeS) => (timeS * timeQuantizeHz).round();

  (int, int) _rasterDimensions(Rect rect) {
    final w = rect.width.ceil();
    final h = rect.height.ceil();
    if (w <= 0 || h <= 0) return (0, 0);
    if (w <= maxRasterDimension && h <= maxRasterDimension) {
      return (w, h);
    }
    final scale = maxRasterDimension / (w > h ? w : h);
    return (
      (w * scale).round().clamp(1, maxRasterDimension),
      (h * scale).round().clamp(1, maxRasterDimension),
    );
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (_disposed || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final resources = ctx.resources;
    final versions = resources == null
        ? null
        : (_versionsFor(resources)..observeScene(ctx.tree.s, onRetired: _evictVersion));

    final preset = table.enumValue(row, ShaderTable.preset);
    final sourceId = table.resource(row, ShaderTable.source);
    final uniformsId = table.resource(row, ShaderTable.uniforms);
    final timeS = sanitizeShaderF32(table.f32(row, ShaderTable.timeS));
    final flags = table.u32(row, ShaderTable.shaderFlags);

    final uniforms = _decodeUniforms(resources, versions, uniformsId);
    final source = _decodeSource(resources, versions, sourceId);
    final clipToBounds = NvShaderFlags.isClipToBounds(flags);

    final canvas = ctx.canvas;
    if (clipToBounds) {
      canvas.save();
      if (radius > 0.0) {
        final clampedRadius = radius.clamp(0.0, (rect.width < rect.height ? rect.width : rect.height) * 0.5);
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(clampedRadius)));
      } else {
        canvas.clipRect(rect);
      }
    }

    try {
      final program = fragmentProgramResolver?.call(preset, source);
      if (program != null) {
        _paintFragmentProgram(canvas, rect, program, preset, timeS, uniforms, source);
        return;
      }

      final (w, h) = _rasterDimensions(rect);
      if (w <= 0 || h <= 0) return;
      final uniformVersion = (uniformsId == 0 || versions == null) ? 0 : versions.versionOf(uniformsId);
      final quantizedTime = _quantizeTime(timeS);
      final imgKey = (preset, uniformVersion, quantizedTime, w, h);
      final img = imageCache.resolveOrRequest(
        imgKey,
        timeS: timeS,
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
        final px = evalShaderPresetRgba(preset, 0.5, 0.5, timeS, uniforms);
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

  void _paintFragmentProgram(
    Canvas canvas,
    Rect rect,
    ui.FragmentProgram program,
    int preset,
    double timeS,
    NvShaderUniformsView? uniforms,
    NvShaderSourceView? source,
  ) {
    final shader = program.fragmentShader();
    try {
      final binder = fragmentShaderBinder;
      if (binder != null) {
        binder(shader, rect.size, timeS, preset, uniforms, source);
      } else {
        shader
          ..setFloat(0, rect.width)
          ..setFloat(1, rect.height)
          ..setFloat(2, timeS);
      }
      _paint.shader = shader;
      canvas.drawRect(rect, _paint);
      _paint.shader = null;
    } finally {
      shader.dispose();
    }
  }

  @override
  void onMemoryPressure(NvMemoryPressureLevel level) {
    if (_disposed) return;
    imageCache.trimMemory(level);
    if (level == NvMemoryPressureLevel.critical) {
      _uniformsCache.clear();
      _sourceCache.clear();
    }
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _uniformsCache.clear();
    _sourceCache.clear();
    if (_ownsCache) {
      imageCache.dispose();
    }
    _repaint.dispose();
  }
}
