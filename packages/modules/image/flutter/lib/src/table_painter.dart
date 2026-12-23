/// Opt-in [NvTablePainter] for `nv.image` ([ImageTable]) painting `nv.res.image_src`
/// payloads through [NvSceneImageCache] and shared [NvImagePlacement] / [resolveSamplingMode]
/// with zero `imageDestRectAt` `SceneFact` dependency.
library;

import 'dart:typed_data';

import 'package:flutter/foundation.dart' show Listenable;
import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_image_dart/nativeview_image_dart.dart';

import 'canvas_painter.dart';
import 'scene_image_cache.dart';

/// Paints `nv.image` nodes onto Flutter's [Canvas], firing [repaint] whenever an async `dart:ui`
/// image decode completes so `RenderNvCanvas` schedules a repaint automatically.
final class NvImageTablePainter extends NvTablePainter {
  NvImageTablePainter([NvSceneImageCache? imageCache])
      : imageCache = imageCache ?? NvSceneImageCache(),
        _ownsCache = imageCache == null;

  static const Key64 key = ImageTable.key;

  final NvSceneImageCache imageCache;
  final bool _ownsCache;
  final NvRepaintNotifier _repaint = NvRepaintNotifier();
  final ImageCanvasPainter _canvasPainter = ImageCanvasPainter();
  final Expando<ResourceVersions> _versionsByResources = Expando<ResourceVersions>('NvImageTablePainter.versions');
  bool _disposed = false;

  static String _inlineKey(int version) => 'nv-res:$version';

  ResourceVersions _versionsFor(NvSceneResources resources) =>
      _versionsByResources[resources] ??= ResourceVersions();

  @override
  Key64 get tableKey => ImageTable.key;

  @override
  Listenable get repaint => _repaint;

  @override
  void onFrame(NvSceneTree tree, NvSceneResources? resources) {
    if (resources == null) return;
    final s = tree.s;
    _versionsFor(resources).observe(
      s.sceneEpoch,
      s.frameId,
      s.dirtyResources,
      onRetired: (v) => imageCache.evict(_inlineKey(v)),
    );
  }

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final alt = scene.str(table, row, ImageTable.alt);
    return alt.isEmpty ? null : alt;
  }

  @override
  bool isSemanticImage(SceneReader scene, TableReader table, int row, int index) => true;

  void _notifyDecoded() {
    if (!_disposed) {
      _repaint.notifyRepaint();
    }
  }

  /// Maps shared `NvImageSampling` + scale geometry to Flutter [FilterQuality].
  static FilterQuality resolveFilterQuality(
    int sampling, {
    required double srcW,
    required double srcH,
    required double dstW,
    required double dstH,
  }) =>
      resolveImageFilterQuality(sampling, srcW: srcW, srcH: srcH, dstW: dstW, dstH: dstH);

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final resources = ctx.resources;
    if (resources == null || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final s = ctx.tree.s;
    final versions = _versionsFor(resources);
    versions.observe(
      s.sceneEpoch,
      s.frameId,
      s.dirtyResources,
      onRetired: (v) => imageCache.evict(_inlineKey(v)),
    );
    final decoded = ImageRow.decode(table, row);
    final id = decoded.src;
    final payload = resources.payload(id, expectedKind: ImageTable.srcResourceKind);
    final img = switch (payload == null ? null : decodeImageSource(payload)) {
      NvImageUrl(:final uri) => imageCache.resolveOrRequest(uri, onDecoded: _notifyDecoded),
      NvImageBytes(:final bytes) when bytes.isEmpty => null,
      NvImageBytes(:final bytes) => imageCache.resolveOrRequest(
          _inlineKey(versions.versionOf(id)),
          onDecoded: _notifyDecoded,
          decode: () => NvSceneImageCache.decodeEncodedBytes(Uint8List.fromList(bytes)),
        ),
      null => null,
    };
    if (img == null) {
      return;
    }
    final framing = NvFraming(
      decoded.fit,
      position: NvObjectPosition(decoded.positionX, decoded.positionY),
      viewBox: NvViewBox(decoded.viewX, decoded.viewY, decoded.viewW, decoded.viewH),
    );
    final tint = decoded.tint != null ? nvColor(decoded.tint!.packed) : null;
    _canvasPainter.paint(
      canvas: ctx.canvas,
      rect: rect,
      image: img,
      framing: framing,
      sampling: decoded.sampling,
      tint: tint,
      borderRadius: radius,
    );
  }

  @override
  void onMemoryPressure(NvMemoryPressureLevel level) {
    if (!_disposed) {
      imageCache.trimMemory(level);
    }
  }

  /// Releases the owned [NvSceneImageCache] (when not caller-supplied) and repaint notifier.
  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    if (_ownsCache) {
      imageCache.dispose();
    }
    _repaint.dispose();
  }
}
