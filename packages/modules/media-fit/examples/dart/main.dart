import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_media_fit_dart/ffi.dart';
import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart' as math;

/// Minimal wire [NvServiceTransport] for standalone execution.
/// In a NativeView app, load `MediaFitModule` and pass `NvRuntimeRouterTransport`.
final class _LocalMediaFitTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    switch (methodId) {
      case MediaFitDirectConstants.methodComputePlacement:
        final r = WireReader(request);
        final dx = r.readF32(), dy = r.readF32(), dw = r.readF32(), dh = r.readF32();
        final iw = r.readF32(), ih = r.readF32();
        final framing = Framing.decodeWire(r);
        r.requireEnd();
        final p = math.NvImagePlacement.compute(
          math.NvMediaRect.fromLTWH(dx, dy, dw, dh),
          iw,
          ih,
          math.NvFraming(
            framing.fit.rawValue,
            position: math.NvObjectPosition(framing.position.x, framing.position.y),
            viewBox: math.NvViewBox(framing.viewBox.x, framing.viewBox.y, framing.viewBox.w, framing.viewBox.h),
          ),
        );
        if (p == null) {
          w.putBool(false);
        } else {
          w.putBool(true);
          ImagePlacement(
            srcX: p.srcRect.left, srcY: p.srcRect.top, srcW: p.srcRect.width, srcH: p.srcRect.height,
            dstX: p.dstRect.left, dstY: p.dstRect.top, dstW: p.dstRect.width, dstH: p.dstRect.height,
            imageX: p.imageRect.left, imageY: p.imageRect.top, imageW: p.imageRect.width, imageH: p.imageRect.height,
          ).encodeWire(w);
        }
        return w.toBytes();
      case MediaFitDirectConstants.methodComputeScaledDimensions:
        final r = WireReader(request);
        final nw = r.readU32(), nh = r.readU32(), maxEdge = r.readU32();
        r.requireEnd();
        final dims = math.computeScaledDimensions(nw, nh, maxEdge);
        ScaledDimensions(width: dims.$1, height: dims.$2).encodeWire(w);
        return w.toBytes();
      case MediaFitDirectConstants.methodResolveSamplingMode:
        final r = WireReader(request);
        final raw = r.readU32();
        final isExact = r.readBool(), isMinifying = r.readBool();
        r.requireEnd();
        final resolved = math.resolveSamplingMode(
          raw,
          isExact: isExact,
          isMinifying: isMinifying,
        );
        w.putU32(resolved.index);
        return w.toBytes();
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  NvServiceRegistry.setDefaultTransport(_LocalMediaFitTransport());
  // #region quickstart
  final mediaFit = MediaFitClient();

  const framing = Framing(
    fit: ImageFit.cover,
    position: ObjectPosition(x: 0.5, y: 0.5),
    viewBox: ViewBox(x: 0.0, y: 0.0, w: 1.0, h: 1.0),
  );
  final placement = mediaFit.computePlacement(0, 0, 100, 100, 200, 100, framing);
  assert(placement != null && placement.srcX == 50.0 && placement.srcW == 100.0);

  final scaled = mediaFit.computeScaledDimensions(4000, 2000, 512);
  assert(scaled.width == 512 && scaled.height == 256);

  final sampling = mediaFit.resolveSamplingMode(ImageSampling.auto, false, true);
  assert(sampling == ResolvedSampling.trilinear);
  // #endregion quickstart
  print('Dart MediaFitClient example passed: ${scaled.width}x${scaled.height}');
}
