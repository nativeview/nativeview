/// Opt-in [NvTableLayerPainter] for `nv.camera.preview` ([CameraPreviewTable]) painting live
/// zero-copy GPU camera textures via Flutter [TextureLayer] in exact scene Z-order.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show Listenable;
import 'package:flutter/rendering.dart';
import 'package:nativeview_camera_dart/web.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart'
    show NvFraming, NvImagePlacement, NvImageSampling, NvMediaRect;

import 'texture_registry.dart';

/// Paints `nv.camera.preview` nodes as composited [TextureLayer]s inside `packages/backends/flutter`'s
/// [NvScenePainter], preserving clips, rounded corners, transforms, opacity, and overlay Z-order.
final class CameraTextureLayerPainter implements NvTableLayerPainter {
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
    NvPaintContext ctx,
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
    final placed = computeFramedPlacement(rect, effW, effH, node.framing);
    if (placed == null) return;
    final imageRect = placed.imageRect;
    final clipDst = placed.dstRect;
    final mirror = shouldMirror(node.mirror, entry.isMirrored);
    final resolvedQuality = resolveFilterQuality(node.sampling, fallback: filterQuality);

    void emitTexture(PaintingContext inner, Offset _) {
      if (!mirror && rotDeg == 0) {
        inner.addLayer(TextureLayer(
          rect: imageRect,
          textureId: entry.textureId,
          filterQuality: resolvedQuality,
        ));
        return;
      }
      final matrix = buildTransformMatrix(imageRect, rotDeg, mirror);
      final layerRect = quarterTurn
          ? Rect.fromCenter(center: imageRect.center, width: imageRect.height, height: imageRect.width)
          : imageRect;
      inner.pushTransform(true, Offset.zero, matrix, (tInner, _) {
        tInner.addLayer(TextureLayer(
          rect: layerRect,
          textureId: entry.textureId,
          filterQuality: resolvedQuality,
        ));
      });
    }

    if (clipDst != rect) {
      context.pushClipRect(true, Offset.zero, clipDst, emitTexture);
    } else {
      emitTexture(context, Offset.zero);
    }
  }

  /// Maps shared `ImageSampling` (`NvImageSampling`) to Flutter [FilterQuality].
  static FilterQuality resolveFilterQuality(
    int sampling, {
    FilterQuality fallback = FilterQuality.medium,
  }) =>
      switch (sampling) {
        NvImageSampling.nearest => FilterQuality.none,
        NvImageSampling.linear => FilterQuality.low,
        NvImageSampling.high => FilterQuality.high,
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
      NvCameraOrientationLock.portrait => snapped == 90 || snapped == 270 ? snapped : 0,
      NvCameraOrientationLock.landscapeLeft => 90,
      NvCameraOrientationLock.landscapeRight => 270,
      NvCameraOrientationLock.portraitUpsideDown => 180,
      _ => snapped,
    };
  }

  /// Resolves horizontal mirror policy (`auto` defers to device/front-facing default).
  static bool shouldMirror(int mirrorMode, bool entryMirrored) => switch (mirrorMode) {
        NvCameraMirrorMode.always => true,
        NvCameraMirrorMode.never => false,
        _ => entryMirrored,
      };

  /// Computes framed `(dstRect, imageRect)` inside [bounds] via shared [NvImagePlacement.compute].
  static ({Rect dstRect, Rect imageRect})? computeFramedPlacement(
    Rect bounds,
    int srcWidth,
    int srcHeight,
    NvFraming framing,
  ) {
    if (srcWidth <= 0 || srcHeight <= 0) {
      return (dstRect: bounds, imageRect: bounds);
    }
    final p = NvImagePlacement.compute(
      NvMediaRect.fromLTWH(bounds.left, bounds.top, bounds.width, bounds.height),
      srcWidth.toDouble(),
      srcHeight.toDouble(),
      framing,
    );
    if (p == null) return null;
    return (
      dstRect: Rect.fromLTWH(p.dstRect.left, p.dstRect.top, p.dstRect.width, p.dstRect.height),
      imageRect: Rect.fromLTWH(p.imageRect.left, p.imageRect.top, p.imageRect.width, p.imageRect.height),
    );
  }

  /// Computes destination rect inside [bounds] honoring [NvCameraResizeMode] (`cover`, `contain`, `fill`, `none`, `scaleDown`).
  static Rect computeDestRect(Rect bounds, int srcWidth, int srcHeight, int fitMode) {
    final placed = computeFramedPlacement(
      bounds,
      srcWidth,
      srcHeight,
      NvFraming(cameraResizeModeToImageFit(fitMode)),
    );
    return placed?.imageRect ?? bounds;
  }
}
