/// Web-safe test suite verifying `package:nativeview_haptics_dart/web.dart` compiles and runs
/// with zero `dart:ffi` or `dart:io` imports.
import 'package:nativeview_haptics_dart/web.dart';
import 'package:test/test.dart';

final class _RecordingAdapter implements HapticsPlatformAdapter {
  final List<String> log = <String>[];

  @override
  void impact(ImpactStyle style) => log.add('impact:${style.name}');

  @override
  void notification(NotificationHaptic kind) => log.add('notification:${kind.name}');

  @override
  void selection() => log.add('selection');

  @override
  void interaction(InteractionHaptic kind) => log.add('interaction:${kind.name}');

  @override
  void prepare(HapticStyle style) => log.add('prepare:${style.name}');
}

void main() {
  test('web-safe haptics enums round-trip raw discriminants and reject invalid ones', () {
    for (final v in ImpactStyle.values) {
      expect(ImpactStyle.fromRaw(v.rawValue), v);
    }
    for (final v in NotificationHaptic.values) {
      expect(NotificationHaptic.fromRaw(v.rawValue), v);
    }
    for (final v in InteractionHaptic.values) {
      expect(InteractionHaptic.fromRaw(v.rawValue), v);
    }
    for (final v in HapticStyle.values) {
      expect(HapticStyle.fromRaw(v.rawValue), v);
    }
    expect(() => ImpactStyle.fromRaw(0), throwsArgumentError);
    expect(() => NotificationHaptic.fromRaw(99), throwsArgumentError);
    expect(() => InteractionHaptic.fromRaw(0), throwsArgumentError);
    expect(() => HapticStyle.fromRaw(99), throwsArgumentError);
  });

  test('UnsupportedHapticsAdapter throws on every operation and custom adapters record calls', () {
    const unsupported = UnsupportedHapticsAdapter();
    expect(() => unsupported.impact(ImpactStyle.light), throwsA(isA<Exception>()));
    expect(() => unsupported.notification(NotificationHaptic.success), throwsA(isA<Exception>()));
    expect(unsupported.selection, throwsA(isA<Exception>()));
    expect(() => unsupported.interaction(InteractionHaptic.toggleOn), throwsA(isA<Exception>()));
    expect(() => unsupported.prepare(HapticStyle.selection), throwsA(isA<Exception>()));

    final adapter = _RecordingAdapter()
      ..prepare(HapticStyle.impactMedium)
      ..impact(ImpactStyle.medium)
      ..notification(NotificationHaptic.warning)
      ..selection()
      ..interaction(InteractionHaptic.longPress);

    expect(adapter.log, <String>[
      'prepare:impactMedium',
      'impact:medium',
      'notification:warning',
      'selection',
      'interaction:longPress',
    ]);
  });
}
