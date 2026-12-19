import 'dart:ui' as ui;

import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_system_env_flutter/nativeview_system_env_flutter.dart';

void main() {
  tearDown(NvServiceRegistry.restoreDefaults);

  testWidgets('NvSystemEnvFlutterPlugin auto-registers zero-arg SystemEnvClient() + live events',
      (WidgetTester tester) async {
    tester.platformDispatcher.platformBrightnessTestValue = ui.Brightness.light;
    addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);

    NvSystemEnvFlutterPlugin.registerWith();
    final client = SystemEnvClient();

    expect(client.getTheme().colorScheme, RawColorScheme.light);
    expect(client.getLocale().tag, isNotEmpty);

    final events = <SystemEnvThemeChangedEvent>[];
    final sub = client.themeChanged.listen(events.add);
    addTearDown(sub.cancel);
    await tester.pump();
    expect(events, isNotEmpty);
    expect(events.first.snapshot.colorScheme, RawColorScheme.light);

    // Live platform brightness toggle emits a new event through NvLocalEventHub.
    tester.platformDispatcher.platformBrightnessTestValue = ui.Brightness.dark;
    await tester.pump();
    expect(events.last.snapshot.colorScheme, RawColorScheme.dark);

    // Unconfigured error parity: both methods and event streams fail with ModStatus.unsupported (-2).
    NvServiceRegistry.clear();
    final unconfigured = SystemEnvClient();
    expect(
      () => unconfigured.getTheme(),
      throwsA(
        isA<DirectException>()
            .having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)
            .having((e) => e.message, 'message', contains('nativeview_system_env_flutter')),
      ),
    );
    await expectLater(
      unconfigured.themeChanged.first,
      throwsA(
        isA<DirectException>()
            .having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)
            .having((e) => e.message, 'message', contains('nativeview_system_env_flutter')),
      ),
    );
  });
}
