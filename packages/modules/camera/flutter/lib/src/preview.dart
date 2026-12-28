/// Standalone Flutter [NvCameraPreview] widget rendering a live camera session from
/// [FlutterCameraTextureRegistry] via Flutter's [Texture] widget—no `NvScenePainter` or
/// `NvCanvasController` required.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_camera_dart/web.dart';
import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart'
    show NvFraming, NvImageSampling, NvObjectPosition, NvViewBox;

import 'texture_layer_painter.dart';
import 'texture_registry.dart';

/// Standalone Flutter camera preview widget bound directly to a [FlutterCameraTextureRegistry]
/// session handle.
class NvCameraPreview extends StatelessWidget {
  const NvCameraPreview({
    super.key,
    required this.registry,
    required this.sessionId,
    this.fit = NvCameraResizeMode.cover,
    this.positionX = 0.5,
    this.positionY = 0.5,
    this.viewX = 0.0,
    this.viewY = 0.0,
    this.viewW = 1.0,
    this.viewH = 1.0,
    this.mirror = NvCameraMirrorMode.auto,
    this.orientationLock = NvCameraOrientationLock.auto,
    this.sampling = NvImageSampling.auto,
    this.filterQuality = FilterQuality.medium,
    this.placeholder,
  });

  final FlutterCameraTextureRegistry registry;
  final int sessionId;
  final int fit;
  final double positionX;
  final double positionY;
  final double viewX;
  final double viewY;
  final double viewW;
  final double viewH;
  final int mirror;
  final int orientationLock;
  final int sampling;
  final FilterQuality filterQuality;
  final Widget? placeholder;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: registry,
      builder: (context, _) {
        final entry = sessionId > 0 ? registry.entryFor(sessionId) : null;
        if (entry == null) {
          return placeholder ?? const SizedBox.expand();
        }
        final rotDeg = CameraTextureLayerPainter.resolveRotationDeg(
          entry.orientationDeg,
          orientationLock,
        );
        final quarterTurn = (rotDeg % 180) != 0;
        final effW = quarterTurn ? entry.height : entry.width;
        final effH = quarterTurn ? entry.width : entry.height;
        final mirrored = CameraTextureLayerPainter.shouldMirror(mirror, entry.isMirrored);
        final resolvedQuality = CameraTextureLayerPainter.resolveFilterQuality(
          sampling,
          fallback: filterQuality,
        );
        final framing = NvFraming(
          cameraResizeModeToImageFit(fit),
          position: NvObjectPosition(positionX, positionY),
          viewBox: NvViewBox(viewX, viewY, viewW, viewH),
        );

        return LayoutBuilder(
          builder: (context, constraints) {
            final bounds = Offset.zero & constraints.biggest;
            if (bounds.isEmpty) return const SizedBox.shrink();
            final placed = CameraTextureLayerPainter.computeFramedPlacement(bounds, effW, effH, framing);
            if (placed == null) return const SizedBox.shrink();
            final imageRect = placed.imageRect;
            final layerRect = quarterTurn
                ? Rect.fromCenter(center: imageRect.center, width: imageRect.height, height: imageRect.width)
                : imageRect;
            final texture = Texture(
              textureId: entry.textureId,
              filterQuality: resolvedQuality,
            );
            Widget child = SizedBox(
              width: layerRect.width,
              height: layerRect.height,
              child: texture,
            );
            if (mirrored || rotDeg != 0) {
              final matrix = CameraTextureLayerPainter.buildTransformMatrix(
                Rect.fromLTWH(0, 0, layerRect.width, layerRect.height),
                rotDeg,
                mirrored,
              );
              child = Transform(
                alignment: Alignment.center,
                transform: matrix,
                child: child,
              );
            }
            return ClipRect(
              child: Stack(
                clipBehavior: Clip.hardEdge,
                children: <Widget>[
                  Positioned.fromRect(
                    rect: placed.dstRect,
                    child: ClipRect(
                      child: Stack(
                        clipBehavior: Clip.none,
                        children: <Widget>[
                          Positioned(
                            left: layerRect.left - placed.dstRect.left,
                            top: layerRect.top - placed.dstRect.top,
                            width: layerRect.width,
                            height: layerRect.height,
                            child: child,
                          ),
                        ],
                      ),
                    ),
                  ),
                ],
              ),
            );
          },
        );
      },
    );
  }
}
