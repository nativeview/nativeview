/// Opt-in [NveTablePainter] for `nve.image` ([ImageTable]) painting `nve.res.image_src`
/// payloads through [NveSceneImageCache] and shared [NveImagePlacement] / [resolveSamplingMode]
/// with zero `imageDestRectAt` `SceneFact` dependency.
library;

import 'dart:typed_data';

import 'package:flutter/foundation.dart' show ChangeNotifier, Listenable;
import 'package:flutter/rendering.dart';
import 'package:nve_flutter/nve_flutter.dart' hide ImageTable, NveImageFit, NveImageSampling;
import 'package:nve_image_dart/nve_image_dart.dart';

import 'scene_image_cache.dart';

/// Paints `nve.image` nodes onto Flutter's [Canvas], firing [repaint] whenever an async `dart:ui`
/// image decode completes so `RenderNveCanvas` schedules a repaint automatically.
final class NveImageTablePainter extends NveTablePainter {
  NveImageTablePainter([NveSceneImageCache? imageCache])
      : imageCache = imageCache ?? NveSceneImageCache(),
        _ownsCache = imageCache == null;

  static const Key64 key = ImageTable.key;

  final NveSceneImageCache imageCache;
  final bool _ownsCache;
  final ChangeNotifier _repaint = ChangeNotifier();
  final Paint _paint = Paint()..isAntiAlias = true;
  final Expando<ResourceVersions> _versionsByResources = Expando<ResourceVersions>('NveImageTablePainter.versions');
  bool _disposed = false;

  static String _inlineKey(int version) => 'nve-res:$version';

  ResourceVersions _versionsFor(NveSceneResources resources) =>
      _versionsByResources[resources] ??= ResourceVersions();

  @override
  Key64 get tableKey => ImageTable.key;

  @override
  Listenable get repaint => _repaint;

  @override
  void onFrame(NveSceneTree tree, NveSceneResources? resources) {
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
      // ignore: invalid_use_of_protected_member, invalid_use_of_visible_for_testing_member
      _repaint.notifyListeners();
    }
  }

  /// Maps shared `NveImageSampling` + scale geometry to Flutter [FilterQuality].
  static FilterQuality resolveFilterQuality(
    int sampling, {
    required double srcW,
    required double srcH,
    required double dstW,
    required double dstH,
  }) {
    final isExact = (srcW - dstW).abs() < 0.5 && (srcH - dstH).abs() < 0.5;
    final isMinifying = dstW < srcW || dstH < srcH;
    return switch (resolveSamplingMode(sampling, isExact: isExact, isMinifying: isMinifying)) {
      NveResolvedSampling.nearest => FilterQuality.none,
      NveResolvedSampling.linear => FilterQuality.low,
      NveResolvedSampling.trilinear => FilterQuality.medium,
      NveResolvedSampling.cubic => FilterQuality.high,
    };
  }

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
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
    final id = table.resource(row, ImageTable.src);
    final payload = resources.payload(id, expectedKind: ImageTable.srcResourceKind);
    final img = switch (payload == null ? null : decodeImageSource(payload)) {
      NveImageUrl(:final uri) => imageCache.resolveOrRequest(uri, onDecoded: _notifyDecoded),
      NveImageBytes(:final bytes) when bytes.isEmpty => null,
      NveImageBytes(:final bytes) => imageCache.resolveOrRequest(
          _inlineKey(versions.versionOf(id)),
          onDecoded: _notifyDecoded,
          decode: () => NveSceneImageCache.decodeEncodedBytes(Uint8List.fromList(bytes)),
        ),
      null => null,
    };
    if (img == null) {
      return;
    }
    final w = img.width.toDouble();
    final h = img.height.toDouble();
    final fit = table.enumValue(row, ImageTable.fit);
    final placement = NveImagePlacement.compute(
      NveMediaRect.fromLTWH(rect.left, rect.top, rect.width, rect.height),
      w,
      h,
      fit,
    );
    if (placement == null) {
      return;
    }
    final srcRect = Rect.fromLTWH(
      placement.srcRect.left,
      placement.srcRect.top,
      placement.srcRect.width,
      placement.srcRect.height,
    );
    final dstRect = Rect.fromLTWH(
      placement.dstRect.left,
      placement.dstRect.top,
      placement.dstRect.width,
      placement.dstRect.height,
    );
    _paint
      ..filterQuality = resolveFilterQuality(
        table.enumValue(row, ImageTable.sampling),
        srcW: srcRect.width,
        srcH: srcRect.height,
        dstW: dstRect.width,
        dstH: dstRect.height,
      )
      ..colorFilter = switch (table.optColor(row, ImageTable.tint)) {
        final tint? => ColorFilter.mode(nveColor(tint.packed), BlendMode.srcIn),
        null => null,
      };
    ctx.canvas.save();
    if (radius > 0.0) {
      ctx.canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
    } else {
      ctx.canvas.clipRect(rect);
    }
    ctx.canvas.drawImageRect(img, srcRect, dstRect, _paint);
    ctx.canvas.restore();
  }

  /// Releases the owned [NveSceneImageCache] (when not caller-supplied) and repaint notifier.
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
