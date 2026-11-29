import 'dart:ffi' as ffi;

import 'package:nve_haptics_dart/nve_haptics_dart.dart';
import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';
import 'package:test/test.dart';

final class _RecordingHapticsAdapter implements HapticsPlatformAdapter {
  final List<String> calls = <String>[];

  @override
  void impact(ImpactStyle style) => calls.add('impact:${style.name}');

  @override
  void notification(NotificationHaptic kind) => calls.add('notification:${kind.name}');

  @override
  void selection() => calls.add('selection');
}

typedef _ImpactDart = int Function(ffi.Pointer<ffi.Void>, NveSurfaceToken, int);
typedef _NotificationDart = int Function(ffi.Pointer<ffi.Void>, NveSurfaceToken, int);
typedef _SelectionDart = int Function(ffi.Pointer<ffi.Void>, NveSurfaceToken);

void main() {
  test('default DartHapticsHost reports honest Unsupported when unbound', () {
    final host = DartHapticsHost();
    expect(
      () => host.impact(nveSurfaceToken(), ImpactStyle.light),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.notification(nveSurfaceToken(), NotificationHaptic.success),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.selection(nveSurfaceToken()),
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
      final surface = nveSurfaceToken(surfaceId: 3, reloadGen: 1);

      for (final style in ImpactStyle.values) {
        expect(impactFn(ops.hostCtx, surface, style.rawValue), ModStatus.ok.code);
      }
      for (final kind in NotificationHaptic.values) {
        expect(notifFn(ops.hostCtx, surface, kind.rawValue), ModStatus.ok.code);
      }
      expect(selectFn(ops.hostCtx, surface), ModStatus.ok.code);

      // Invalid discriminants return ModStatus.invalidArg (-4).
      expect(impactFn(ops.hostCtx, surface, 99), ModStatus.invalidArg.code);
      expect(notifFn(ops.hostCtx, surface, 0), ModStatus.invalidArg.code);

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
      ]);
    } finally {
      reg.close();
    }
  });
}
