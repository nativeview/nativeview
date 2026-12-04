/// Opt-in [NveTableLayerPainter] for `nve.camera.preview` ([CameraPreviewTable]) painting live
/// zero-copy GPU camera textures via Flutter [TextureLayer] in exact scene Z-order.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show Listenable;
import 'package:flutter/rendering.dart';
import 'package:nve_camera/nve_camera.dart';
import 'package:nve_flutter/nve_flutter.dart' hide ImageTable, NveImageFit, NveImageSampling;
import 'package:nve_media_fit/nve_media_fit.dart' show NveImageSampling;

import 'camera_texture_registry.dart';

/// Paints `nve.camera.preview` nodes as composited [TextureLayer]s inside `packages/backends/flutter`'s
/// [NveScenePainter], preserving clips, rounded corners, transforms, opacity, and overlay Z-order.
final class CameraTextureLayerPainter implements NveTableLayerPainter {
  CameraTextureLayerPainter({
    required this.registry,
    this.filterQuality = FilterQuality.medium,
  });

  final FlutterCameraTextureRegistry registry;
  final FilterQuality filterQuality;

  @override
  Key64 get tableKey => CameraPreviewTable.key;

  @override
  Listenable get repaint => registry;

  @override
  void paintLayer(
    PaintingContext context,
    NvePaintContext ctx,
    TableReader table,
    int row,
    int index,
    Rect rect,
    double radius,
  ) {
    final node = CameraPreviewNode.fromRow(table, row, index);
    if (!node.isBound || rect.isEmpty) return;
    final entry = registry.entryFor(node.sessionId);
    if (entry == null) return;

    final rotDeg = resolveRotationDeg(entry.orientationDeg, node.orientationLock);
    final quarterTurn = (rotDeg % 180) != 0;
    final effW = quarterTurn ? entry.height : entry.width;
    final effH = quarterTurn ? entry.width : entry.height;
    final dstRect = computeDestRect(rect, effW, effH, node.fit);
    final mirror = shouldMirror(node.mirror, entry.isMirrored);
    final resolvedQuality = resolveFilterQuality(node.sampling, fallback: filterQuality);

    if (!mirror && rotDeg == 0) {
      context.addLayer(TextureLayer(
        rect: dstRect,
        textureId: entry.textureId,
        filterQuality: resolvedQuality,
      ));
      return;
    }

    final matrix = buildTransformMatrix(dstRect, rotDeg, mirror);
    final layerRect = quarterTurn
        ? Rect.fromCenter(center: dstRect.center, width: dstRect.height, height: dstRect.width)
        : dstRect;
    context.pushTransform(true, Offset.zero, matrix, (inner, _) {
      inner.addLayer(TextureLayer(
        rect: layerRect,
        textureId: entry.textureId,
        filterQuality: resolvedQuality,
      ));
    });
  }

  /// Maps shared `ImageSampling` (`NveImageSampling`) to Flutter [FilterQuality].
  static FilterQuality resolveFilterQuality(
    int sampling, {
    FilterQuality fallback = FilterQuality.medium,
  }) =>
      switch (sampling) {
        NveImageSampling.nearest => FilterQuality.none,
        NveImageSampling.linear => FilterQuality.low,
        NveImageSampling.high => FilterQuality.high,
        _ => fallback,
      };

  /// Builds `translate(cx, cy) * scale(sx, 1) * rotate(rad) * translate(-cx, -cy)` so horizontal
  /// mirroring always flips along screen-X after sensor rotation (e.g. front portrait `90°`).
  static Matrix4 buildTransformMatrix(Rect dstRect, int rotDeg, bool mirror) {
    final cx = dstRect.center.dx;
    final cy = dstRect.center.dy;
    final rad = rotDeg * math.pi / 180.0;
    final c = math.cos(rad);
    final s = math.sin(rad);
    final sx = mirror ? -1.0 : 1.0;
    final a = sx * c;
    final b = s;
    final cc = -sx * s;
    final d = c;
    final tx = cx - a * cx - cc * cy;
    final ty = cy - b * cx - d * cy;
    return Matrix4.fromFloat64List(Float64List.fromList(<double>[
      a, b, 0, 0, //
      cc, d, 0, 0, //
      0, 0, 1, 0, //
      tx, ty, 0, 1,
    ]));
  }

  /// Resolves effective clockwise rotation in degrees `{0, 90, 180, 270}` honoring [orientationLock].
  static int resolveRotationDeg(int entryOrientationDeg, int orientationLock) {
    final norm = ((entryOrientationDeg % 360) + 360) % 360;
    final snapped = ((norm + 45) ~/ 90 * 90) % 360;
    return switch (orientationLock) {
      NveCameraOrientationLock.portrait => snapped == 90 || snapped == 270 ? snapped : 0,
      NveCameraOrientationLock.landscapeLeft => 90,
      NveCameraOrientationLock.landscapeRight => 270,
      NveCameraOrientationLock.portraitUpsideDown => 180,
      _ => snapped,
    };
  }

  /// Resolves horizontal mirror policy (`auto` defers to device/front-facing default).
  static bool shouldMirror(int mirrorMode, bool entryMirrored) => switch (mirrorMode) {
        NveCameraMirrorMode.always => true,
        NveCameraMirrorMode.never => false,
        _ => entryMirrored,
      };

  /// Computes destination rect inside [bounds] honoring [NveCameraResizeMode] (`cover`, `contain`, `fill`).
  static Rect computeDestRect(Rect bounds, int srcWidth, int srcHeight, int fitMode) {
    if (srcWidth <= 0 || srcHeight <= 0 || fitMode == NveCameraResizeMode.fill) {
      return bounds;
    }
    final srcAspect = srcWidth / srcHeight;
    final dstAspect = bounds.width / bounds.height;
    final double w;
    final double h;
    if (fitMode == NveCameraResizeMode.contain) {
      if (srcAspect > dstAspect) {
        w = bounds.width;
        h = w / srcAspect;
      } else {
        h = bounds.height;
        w = h * srcAspect;
      }
    } else {
      // Cover (default): fill bounds while preserving aspect ratio (parent ClipRect/ClipRRect clips overflow).
      if (srcAspect > dstAspect) {
        h = bounds.height;
        w = h * srcAspect;
      } else {
        w = bounds.width;
        h = w / srcAspect;
      }
    }
    return Rect.fromCenter(center: bounds.center, width: w, height: h);
  }
}
