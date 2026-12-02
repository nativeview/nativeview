/// Opt-in [NveTableLayerPainter] for `nve.camera.preview` ([CameraPreviewTable]) painting live
/// zero-copy GPU camera textures via Flutter [TextureLayer] in exact scene Z-order.
library;

import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:nve_camera/nve_camera.dart';
import 'package:nve_flutter/nve_flutter.dart';

import 'camera_texture_registry.dart';

/// Paints `nve.camera.preview` nodes as composited [TextureLayer]s inside `hosts/flutter-plugin`'s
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

    final dstRect = computeDestRect(rect, entry.width, entry.height, node.fit);
    final mirror = shouldMirror(node.mirror, entry.isMirrored);
    if (!mirror) {
      context.addLayer(TextureLayer(
        rect: dstRect,
        textureId: entry.textureId,
        filterQuality: filterQuality,
      ));
      return;
    }

    // Horizontal mirror around the destination rect center: translate(cx) * scale(-1, 1) * translate(-cx).
    final cx = dstRect.center.dx;
    final mirrorMatrix = Matrix4.fromFloat64List(Float64List.fromList(<double>[
      -1, 0, 0, 0, //
      0, 1, 0, 0, //
      0, 0, 1, 0, //
      2 * cx, 0, 0, 1,
    ]));
    context.pushTransform(true, Offset.zero, mirrorMatrix, (inner, _) {
      inner.addLayer(TextureLayer(
        rect: dstRect,
        textureId: entry.textureId,
        filterQuality: filterQuality,
      ));
    });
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
