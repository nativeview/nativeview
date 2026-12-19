import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_motion_dart/nativeview_motion_dart.dart';

final class _LocalMotionTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    if (methodId == MotionDirectConstants.methodSpringFromDurationBounce) {
      const SpringSpec(stiffness: 157.91, damping: 18.85, mass: 1.0, restDisplacement: 0.01, restVelocity: 0.01)
          .encodeWire(w);
      return w.toBytes();
    }
    if (methodId == MotionDirectConstants.methodEvalEasing) {
      final r = WireReader(request);
      EasingCurve.decodeWire(r);
      final t = r.readF32();
      r.requireEnd();
      w.putF32(t);
      return w.toBytes();
    }
    if (methodId == MotionDirectConstants.methodComputeStagger) {
      final r = WireReader(request);
      final count = r.readU32(), delay = r.readU32(), start = r.readU32();
      StaggerFrom.decodeWire(r);
      r.requireEnd();
      final origin = count > 0 ? (count - 1) / 2.0 : 0.0;
      w.putU32(count);
      for (var i = 0; i < count; i++) {
        w.putU32(start + ((i - origin).abs() * delay).round());
      }
      return w.toBytes();
    }
    if (methodId == MotionDirectConstants.methodEvalRubberBand) {
      final r = WireReader(request);
      final rb = RubberBandSpec.decodeWire(r);
      final raw = r.readF32(), vp = r.readF32();
      r.requireEnd();
      final d = math.max(vp, rb.minViewport);
      final cAbs = rb.c * raw.abs();
      final mag = (cAbs * d) / (d + cAbs);
      w.putF32(raw < 0 ? -mag : mag);
      return w.toBytes();
    }
    throw DirectException(ModStatus.unsupported.code, 'unknown method');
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
  NvServiceRegistry.setDefaultTransport(_LocalMotionTransport());
  // #region quickstart
  final motion = MotionClient();

  final spring = motion.springFromDurationBounce(0.5, 0.25);
  assert(spring.stiffness > 0);

  final eased = motion.evalEasing(const EasingCurveEaseInOut(), 0.5);
  assert((eased - 0.5).abs() < 1e-3);

  final delays = motion.computeStagger(5, 40, 0, const StaggerFromCenter());
  assert(delays.length == 5 && delays[0] == 80 && delays[2] == 0);

  final resisted = motion.evalRubberBand(const RubberBandSpec(c: 0.55, minViewport: 200), 100, 400);
  assert(resisted > 0 && resisted < 100);
  // #endregion quickstart
  print('Dart MotionClient example passed: resisted=$resisted');
}
