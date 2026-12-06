import 'dart:ffi' as ffi;

import 'package:nativeview_haptics_dart/nativeview_haptics_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:test/test.dart';

final class _RecordingHapticsAdapter implements HapticsPlatformAdapter {
  final List<String> calls = <String>[];

  @override
  void impact(ImpactStyle style) => calls.add('impact:${style.name}');

  @override
  void notification(NotificationHaptic kind) => calls.add('notification:${kind.name}');

  @override
  void selection() => calls.add('selection');

  @override
  void interaction(InteractionHaptic kind) => calls.add('interaction:${kind.name}');

  @override
  void prepare(HapticStyle style) => calls.add('prepare:${style.name}');
}

typedef _ImpactDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int);
typedef _NotificationDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int);
typedef _SelectionDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken);
typedef _InteractionDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int);
typedef _PrepareDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int);

void main() {
  test('default DartHapticsHost reports honest Unsupported when unbound', () {
    final host = DartHapticsHost();
    expect(
      () => host.impact(nvSurfaceToken(), ImpactStyle.light),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.notification(nvSurfaceToken(), NotificationHaptic.success),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.selection(nvSurfaceToken()),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.interaction(nvSurfaceToken(), InteractionHaptic.toggleOn),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.prepare(nvSurfaceToken(), HapticStyle.selection),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
  });

  test('HapticsHostRegistration dispatches all variants and rejects invalid enum discriminants', () {
    final recorder = _RecordingHapticsAdapter();
    final reg = HapticsHostRegistration(DartHapticsHost(adapter: recorder));
    try {
      final ops = reg.opsPointer.ref;
      final impactFn = ops.impact.asFunction<_ImpactDart>();
      final notifFn = ops.notification.asFunction<_NotificationDart>();
      final selectFn = ops.selection.asFunction<_SelectionDart>();
      final interactionFn = ops.interaction.asFunction<_InteractionDart>();
      final prepareFn = ops.prepare.asFunction<_PrepareDart>();
      final surface = nvSurfaceToken(surfaceId: 3, reloadGen: 1);

      for (final style in ImpactStyle.values) {
        expect(impactFn(ops.hostCtx, surface, style.rawValue), ModStatus.ok.code);
      }
      for (final kind in NotificationHaptic.values) {
        expect(notifFn(ops.hostCtx, surface, kind.rawValue), ModStatus.ok.code);
      }
      expect(selectFn(ops.hostCtx, surface), ModStatus.ok.code);
      for (final kind in InteractionHaptic.values) {
        expect(interactionFn(ops.hostCtx, surface, kind.rawValue), ModStatus.ok.code);
      }
      expect(prepareFn(ops.hostCtx, surface, HapticStyle.toggleOn.rawValue), ModStatus.ok.code);

      // Invalid discriminants return ModStatus.invalidArg (-4).
      expect(impactFn(ops.hostCtx, surface, 99), ModStatus.invalidArg.code);
      expect(notifFn(ops.hostCtx, surface, 0), ModStatus.invalidArg.code);
      expect(interactionFn(ops.hostCtx, surface, 99), ModStatus.invalidArg.code);
      expect(prepareFn(ops.hostCtx, surface, 0), ModStatus.invalidArg.code);

      expect(recorder.calls, [
        'impact:light',
        'impact:medium',
        'impact:heavy',
        'impact:soft',
        'impact:rigid',
        'notification:success',
        'notification:warning',
        'notification:error',
        'selection',
        'interaction:toggleOn',
        'interaction:toggleOff',
        'interaction:longPress',
        'prepare:toggleOn',
      ]);
    } finally {
      reg.close();
    }
  });
}
