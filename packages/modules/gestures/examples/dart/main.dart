import 'dart:typed_data';

import 'package:nativeview_gestures_dart/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

final class _LocalGesturesTransport implements NvServiceTransport {
  int _nextArena = 1;
  int _nextTarget = 1;
  final Set<int> _arenas = <int>{};

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != GesturesDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    final w = WireWriter();
    if (methodId == GesturesDirectConstants.methodCreateArena) {
      final r = WireReader(request);
      r.readF32();
      r.readF32();
      r.requireEnd();
      final id = _nextArena++;
      _arenas.add(id);
      w.putU64(id);
      return w.toBytes();
    }
    if (methodId == GesturesDirectConstants.methodDestroyArena) {
      final r = WireReader(request);
      final id = r.readU64();
      r.requireEnd();
      if (!_arenas.remove(id)) throw DirectException(ModStatus.nullHandle.code, 'closed');
      return Uint8List(0);
    }
    if (methodId == GesturesDirectConstants.methodAddTarget) {
      final r = WireReader(request);
      final id = r.readU64();
      if (r.readBool()) r.readU32();
      r.readU32();
      GestureSpecNode.decodeWire(r);
      r.requireEnd();
      if (!_arenas.contains(id)) throw DirectException(ModStatus.nullHandle.code, 'closed');
      w.putU32(_nextTarget++);
      return w.toBytes();
    }
    if (methodId == GesturesDirectConstants.methodOnPointer) {
      final r = WireReader(request);
      final id = r.readU64();
      final sample = PointerInput.decodeWire(r);
      r.requireEnd();
      if (!_arenas.contains(id)) throw DirectException(ModStatus.nullHandle.code, 'closed');
      final outcomes = <GestureOutcome>[
        if (sample.phase == PointerPhase.up && sample.hitTarget != null)
          GestureOutcomeTap(
            target: sample.hitTarget!,
            slot: 0,
            phase: GesturePhase.end,
            x: sample.x,
            y: sample.y,
            pointerCount: 1,
            timestampUs: sample.timestampUs,
            tapCount: 1,
            pointerKind: sample.pointerKind,
            button: sample.button,
          ),
      ];
      GestureStepResult(
        outcomes: outcomes,
        nextDemand: const FrameDemandIdle(),
        cancelledScroll: false,
        cancelledContextMenu: false,
        takenOverPointers: const <int>[],
      ).encodeWire(w);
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
  NvServiceRegistry.setDefaultTransport(_LocalGesturesTransport());

  // #region quickstart
  final gestures = GesturesClient();

  final arena = gestures.createArena(800, 600);
  try {
    const filter = PointerFilter(pointerKindsMask: 7, buttonMask: 1, minPointers: 1, maxPointers: 10);
    const tap = GestureSpecNodeTap(
      config: TapConfig(count: 1, maxDurationMs: 0, maxDelayMs: 0, maxDistanceDp: 0, maxSpacingDp: 0, filter: filter),
      handleId: 0,
      relations: <GestureRelation>[],
    );
    final target = gestures.addTarget(arena, null, TreePriority.defaultValue, tap);

    gestures.onPointer(
      arena,
      PointerInput(
        pointerKind: PointerKind.touch, pointerId: 1, phase: PointerPhase.down,
        button: 0, buttons: 1, x: 120, y: 120, primary: true, modifiersMask: 0,
        timestampUs: 10000, hitTarget: target, scrollPending: false,
      ),
    );
    final up = gestures.onPointer(
      arena,
      PointerInput(
        pointerKind: PointerKind.touch, pointerId: 1, phase: PointerPhase.up,
        button: 0, buttons: 0, x: 120, y: 120, primary: true, modifiersMask: 0,
        timestampUs: 40000, hitTarget: target, scrollPending: false,
      ),
    );

    final outcome = up.outcomes.single as GestureOutcomeTap;
    assert(outcome.phase == GesturePhase.end && outcome.tapCount == 1);
    // #endregion quickstart
    print('Dart GesturesClient example passed (target=${outcome.target})');
  } finally {
    arena.close();
  }
}
