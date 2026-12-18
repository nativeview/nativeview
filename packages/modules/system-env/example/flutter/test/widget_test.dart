import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_system_env_dart/web.dart' as nv;
import 'package:nativeview_system_env_showcase/main.dart';

void main() {
  testWidgets('reads live MediaQuery and PlatformDispatcher snapshots and seeds retained events',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(2400, 3000);
    tester.view.devicePixelRatio = 2.5;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
    tester.platformDispatcher.textScaleFactorTestValue = 1.5;
    tester.platformDispatcher.alwaysUse24HourFormatTestValue = true;
    tester.platformDispatcher.localeTestValue = const Locale('de', 'DE');
    tester.platformDispatcher.accessibilityFeaturesTestValue =
        const FakeAccessibilityFeatures(
      highContrast: true,
      disableAnimations: true,
    );
    addTearDown(tester.platformDispatcher.clearAllTestValues);

    final controller = SystemEnvShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      SystemEnvShowcaseApp(
        controller: controller,
        accentColor: const Color(0xFF112233),
        timezone: 'Europe/Berlin',
      ),
    );
    await tester.pumpAndSettle();

    expect(controller.activeTheme.colorScheme, nv.RawColorScheme.dark);
    expect(controller.activeTheme.contrast, nv.RawContrastLevel.high);
    expect(controller.activeTheme.reducedMotion, isTrue);
    expect(controller.activeTheme.accentRgba, nv.packAccentRgba(0x11, 0x22, 0x33, 0xFF));
    expect(controller.activeTheme.fontScaleX1000, 1500);
    expect(controller.activeTheme.scaleFactorX100, 250);

    expect(controller.activeLocale.tag, 'de-DE');
    expect(controller.activeLocale.language, 'de');
    expect(controller.activeLocale.region, 'DE');
    expect(controller.activeLocale.textDirection, nv.TextDirection.ltr);
    expect(controller.activeLocale.uses24hClock, isTrue);
    expect(controller.activeLocale.timezone, 'Europe/Berlin');

    expect(controller.themeEventCount, 1);
    expect(controller.localeEventCount, 1);
    expect(controller.events.length, 2);
    expect(controller.events.every((e) => e.retained), isTrue);

    expect(find.byKey(const ValueKey<String>('system-env-event-log')), findsOneWidget);
    expect(
      tester.widget<Text>(find.byKey(const ValueKey<String>('readout-color-scheme'))).data,
      'Dark',
    );
    expect(
      tester.widget<Text>(find.byKey(const ValueKey<String>('readout-accent-hex'))).data,
      '#112233FF',
    );
    expect(
      tester.widget<Text>(find.byKey(const ValueKey<String>('readout-locale-tag'))).data,
      'de-DE',
    );

    // Live PlatformDispatcher brightness + locale changes propagate through SystemEnvClient Streams.
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.light;
    tester.platformDispatcher.localeTestValue = const Locale('ar', 'EG');
    await tester.pumpAndSettle();

    expect(controller.activeTheme.colorScheme, nv.RawColorScheme.light);
    expect(controller.activeLocale.tag, 'ar-EG');
    expect(controller.activeLocale.textDirection, nv.TextDirection.rtl);
    expect(controller.themeEventCount, 2);
    expect(controller.localeEventCount, 2);
    expect(
      tester.widget<Text>(find.byKey(const ValueKey<String>('readout-color-scheme'))).data,
      'Light',
    );
  });

  testWidgets('locale presets including RTL ar-EG and he-IL update Directionality and retained log',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(960, 1600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final controller = SystemEnvShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      SystemEnvShowcaseApp(
        controller: controller,
        timezone: 'UTC',
      ),
    );
    await tester.pumpAndSettle();

    final arButton = find.byKey(const ValueKey<String>('preset-locale-ar'));
    await tester.ensureVisible(arButton);
    await tester.tap(arButton);
    await tester.pumpAndSettle();

    expect(controller.isLocaleOverridden, isTrue);
    expect(controller.activeLocale.tag, 'ar-EG');
    expect(controller.activeLocale.language, 'ar');
    expect(controller.activeLocale.region, 'EG');
    expect(controller.activeLocale.textDirection, nv.TextDirection.rtl);
    expect(controller.activeLocale.uses24hClock, isTrue);
    expect(controller.activeLocale.timezone, 'Africa/Cairo');
    expect(controller.events.first.kind, SystemEnvEventKind.localeChanged);
    expect(controller.events.first.source, SystemEnvEventSource.override);

    final preview = tester.widget<Directionality>(
      find.byKey(const ValueKey<String>('directionality-preview')),
    );
    expect(preview.textDirection, TextDirection.rtl);

    final heButton = find.byKey(const ValueKey<String>('preset-locale-he'));
    await tester.ensureVisible(heButton);
    await tester.tap(heButton);
    await tester.pumpAndSettle();
    expect(controller.activeLocale.tag, 'he-IL');
    expect(controller.activeLocale.textDirection, nv.TextDirection.rtl);

    final jaButton = find.byKey(const ValueKey<String>('preset-locale-ja'));
    await tester.ensureVisible(jaButton);
    await tester.tap(jaButton);
    await tester.pumpAndSettle();
    expect(controller.activeLocale.tag, 'ja-JP');
    expect(controller.activeLocale.textDirection, nv.TextDirection.ltr);
    expect(controller.activeLocale.uses24hClock, isTrue);

    // Refresh Live OS clears overrides and re-emits live MediaQuery snapshots.
    final refreshButton = find.byKey(const ValueKey<String>('action-refresh-live'));
    await tester.ensureVisible(refreshButton);
    await tester.tap(refreshButton);
    await tester.pumpAndSettle();

    expect(controller.hasAnyOverride, isFalse);
    expect(controller.events.first.source, SystemEnvEventSource.liveMediaQuery);
  });

  testWidgets('theme presets, toggles, scale clamping, and clear log operate cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(960, 1600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final controller = SystemEnvShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      SystemEnvShowcaseApp(
        controller: controller,
        timezone: 'UTC',
      ),
    );
    await tester.pumpAndSettle();

    final highContrastPreset =
        find.byKey(const ValueKey<String>('preset-theme-high-contrast'));
    await tester.ensureVisible(highContrastPreset);
    await tester.tap(highContrastPreset);
    await tester.pumpAndSettle();

    expect(controller.activeTheme.colorScheme, nv.RawColorScheme.dark);
    expect(controller.activeTheme.contrast, nv.RawContrastLevel.high);
    expect(controller.activeTheme.reducedMotion, isTrue);
    expect(controller.activeTheme.reducedTransparency, isTrue);
    expect(controller.activeTheme.accentRgba, 0xFFB800FF);
    expect(controller.activeTheme.fontScaleX1000, 1500);
    expect(controller.activeTheme.scaleFactorX100, 200);

    // Verify scale clamping through clampFontScaleX1000 and clampScaleFactorX100.
    controller.setFontScale(0.1);
    expect(controller.activeTheme.fontScaleX1000, 500);
    controller.setFontScale(9.0);
    expect(controller.activeTheme.fontScaleX1000, 3500);
    controller.setFontScale(double.nan);
    expect(controller.activeTheme.fontScaleX1000, 1000);

    controller.setScaleFactor(0.1);
    expect(controller.activeTheme.scaleFactorX100, 50);
    controller.setScaleFactor(15.0);
    expect(controller.activeTheme.scaleFactorX100, 1000);
    controller.setScaleFactor(-1.0);
    expect(controller.activeTheme.scaleFactorX100, 100);
    await tester.pumpAndSettle();

    final clearLogButton = find.byKey(const ValueKey<String>('action-clear-log'));
    await tester.ensureVisible(clearLogButton);
    await tester.tap(clearLogButton);
    await tester.pumpAndSettle();

    expect(controller.events, isEmpty);
    expect(find.byKey(const ValueKey<String>('event-log-empty')), findsOneWidget);
  });

  testWidgets('didUpdateWidget re-syncs swapped controller and dispose clears listeners',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1920, 2400);
    tester.view.devicePixelRatio = 2.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
    tester.platformDispatcher.localeTestValue = const Locale('fr', 'FR');
    addTearDown(tester.platformDispatcher.clearAllTestValues);

    var firstListenerCalls = 0;
    final first = SystemEnvShowcaseController(
      onThemeChanged: (_) => firstListenerCalls += 1,
    );
    final second = SystemEnvShowcaseController();
    addTearDown(second.dispose);

    await tester.pumpWidget(
      SystemEnvShowcaseApp(
        controller: first,
        timezone: 'Europe/Paris',
      ),
    );
    await tester.pumpAndSettle();
    expect(first.activeTheme.colorScheme, nv.RawColorScheme.dark);
    expect(first.activeLocale.tag, 'fr-FR');
    expect(firstListenerCalls, 1);

    // Swap controller -> didUpdateWidget must immediately sync `second` from live MediaQuery/Locale.
    await tester.pumpWidget(
      SystemEnvShowcaseApp(
        controller: second,
        timezone: 'Europe/Paris',
      ),
    );
    await tester.pumpAndSettle();
    expect(second.activeTheme.colorScheme, nv.RawColorScheme.dark);
    expect(second.activeLocale.tag, 'fr-FR');
    expect(second.themeEventCount, 1);
    expect(second.localeEventCount, 1);

    // Disposing `first` clears its listeners cleanly.
    first.dispose();
    expect(first.isDisposed, isTrue);
    first.clearOverrides();
    expect(firstListenerCalls, 1);
  });
}
