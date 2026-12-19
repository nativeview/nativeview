import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_splash_flutter/nativeview_splash_flutter.dart';

Widget _harness({
  required FlutterSplashAdapter adapter,
  bool holdManual = true,
  bool disableAnimations = false,
  ui.Brightness brightness = ui.Brightness.light,
  Color backgroundColor = const Color(0xFFF5F5F5),
  Color? darkBackgroundColor = const Color(0xFF101014),
  Widget? image,
  Widget? darkImage,
  double imageWidth = 120,
}) {
  return Directionality(
    textDirection: TextDirection.ltr,
    child: MediaQuery(
      data: MediaQueryData(
        size: const Size(800, 600),
        platformBrightness: brightness,
        disableAnimations: disableAnimations,
      ),
      child: SizedBox(
        width: 800,
        height: 600,
        child: NvSplashOverlay(
          adapter: adapter,
          backgroundColor: backgroundColor,
          darkBackgroundColor: darkBackgroundColor,
          image: image ?? const SizedBox(key: Key('light-logo'), width: 120, height: 80),
          darkImage: darkImage,
          imageWidth: imageWidth,
          holdManual: holdManual,
          child: const Center(child: Text('App Body')),
        ),
      ),
    ),
  );
}

void main() {
  testWidgets('reports exact RenderBox viewport and centered icon metrics while visible',
      (WidgetTester tester) async {
    final adapter = FlutterSplashAdapter();
    await tester.pumpWidget(_harness(adapter: adapter, holdManual: true, imageWidth: 120));

    expect(adapter.state(), SplashState.visible);
    expect(find.byKey(const Key('light-logo')), findsOneWidget);

    final metrics = adapter.metrics();
    expect(metrics.visible, isTrue);
    expect(metrics.hasIconRect, isTrue);
    expect(metrics.viewportWidth, closeTo(800, 0.5));
    expect(metrics.viewportHeight, closeTo(600, 0.5));
    expect(metrics.iconWidth, closeTo(120, 0.5));
    expect(metrics.iconHeight, closeTo(80, 0.5));
    expect(metrics.iconX, closeTo(340, 0.5));
    expect(metrics.iconY, closeTo(260, 0.5));
  });

  testWidgets('auto-hides on first frame unless preventAutoHide() or holdManual is set',
      (WidgetTester tester) async {
    final autoAdapter = FlutterSplashAdapter();
    await tester.pumpWidget(_harness(adapter: autoAdapter, holdManual: false));
    // First-frame post-frame callback already ran during pumpWidget.
    await tester.pump();
    expect(autoAdapter.state(), SplashState.hidden);
    expect(find.byKey(const Key('light-logo')), findsNothing);

    final heldAdapter = FlutterSplashAdapter();
    heldAdapter.preventAutoHide();
    expect(heldAdapter.autoHidePrevented, isTrue);
    await tester.pumpWidget(_harness(adapter: heldAdapter, holdManual: false));
    await tester.pump();
    expect(heldAdapter.state(), SplashState.visible);
    expect(find.byKey(const Key('light-logo')), findsOneWidget);
  });

  testWidgets('Instant hide removes overlay immediately on next frame',
      (WidgetTester tester) async {
    final adapter = FlutterSplashAdapter();
    await tester.pumpWidget(_harness(adapter: adapter, holdManual: true));
    expect(adapter.state(), SplashState.visible);

    adapter.hide(const SplashExit(kind: SplashExitKind.instant, durationMs: 0, scaleX1000: 1000));
    expect(adapter.state(), SplashState.hidden);
    expect(adapter.metrics().visible, isFalse);

    await tester.pump();
    expect(find.byKey(const Key('light-logo')), findsNothing);
    expect(find.text('App Body'), findsOneWidget);
  });

  testWidgets('Fade exit animates opacity with easeOutCubic and settles to Hidden',
      (WidgetTester tester) async {
    final adapter = FlutterSplashAdapter();
    await tester.pumpWidget(_harness(adapter: adapter, holdManual: true));

    adapter.hide(const SplashExit(kind: SplashExitKind.fade, durationMs: 240, scaleX1000: 1000));
    expect(adapter.state(), SplashState.hiding);
    expect(adapter.metrics().visible, isTrue);

    await tester.pump();
    await tester.pump(const Duration(milliseconds: 120));
    expect(adapter.state(), SplashState.hiding);
    final midOpacity = tester.widget<Opacity>(find.byType(Opacity)).opacity;
    expect(midOpacity, closeTo(0.125, 0.02));

    // Calling hide() again while Hiding is an idempotent no-op (does not restart opacity to 1.0).
    adapter.hide(const SplashExit(kind: SplashExitKind.fade, durationMs: 240, scaleX1000: 1000));
    expect(adapter.state(), SplashState.hiding);
    expect(tester.widget<Opacity>(find.byType(Opacity)).opacity, closeTo(0.125, 0.02));

    await tester.pump(const Duration(milliseconds: 140));
    await tester.pump();
    expect(adapter.state(), SplashState.hidden);
    expect(adapter.metrics().visible, isFalse);
    expect(find.byKey(const Key('light-logo')), findsNothing);
  });

  testWidgets('ScaleFade exit animates both opacity and Transform.scale to target scale',
      (WidgetTester tester) async {
    final adapter = FlutterSplashAdapter();
    await tester.pumpWidget(_harness(adapter: adapter, holdManual: true));

    adapter.hide(
      const SplashExit(kind: SplashExitKind.scaleFade, durationMs: 400, scaleX1000: 1200),
    );
    expect(adapter.state(), SplashState.hiding);

    await tester.pump();
    await tester.pump(const Duration(milliseconds: 200));
    expect(adapter.state(), SplashState.hiding);

    final opacity = tester.widget<Opacity>(find.byType(Opacity)).opacity;
    expect(opacity, closeTo(0.125, 0.02));

    final transform = tester.widget<Transform>(find.byType(Transform));
    final scaleX = transform.transform.storage[0];
    expect(scaleX, closeTo(1.175, 0.02));

    await tester.pump(const Duration(milliseconds: 220));
    await tester.pump();
    expect(adapter.state(), SplashState.hidden);
  });

  testWidgets(
      'respects MediaQuery.disableAnimations (reduced motion) by preserving opacity fade and removing scale zoom',
      (WidgetTester tester) async {
    final adapter = FlutterSplashAdapter();
    await tester.pumpWidget(
      _harness(adapter: adapter, holdManual: true, disableAnimations: true),
    );

    adapter.hide(
      const SplashExit(kind: SplashExitKind.scaleFade, durationMs: 400, scaleX1000: 1300),
    );
    expect(adapter.state(), SplashState.hiding);

    await tester.pump();
    await tester.pump(const Duration(milliseconds: 200));
    expect(adapter.state(), SplashState.hiding);
    expect(tester.widget<Opacity>(find.byType(Opacity)).opacity, closeTo(0.125, 0.02));
    // Zoom transform is suppressed under reduced motion (scale stays 1.0).
    final transform = tester.widget<Transform>(find.byType(Transform));
    expect(transform.transform.storage[0], closeTo(1.0, 0.001));

    await tester.pump(const Duration(milliseconds: 220));
    await tester.pump();
    expect(adapter.state(), SplashState.hidden);
    expect(find.byKey(const Key('light-logo')), findsNothing);
  });

  testWidgets('selects darkBackgroundColor and darkImage in dark mode and rejects invalid exits',
      (WidgetTester tester) async {
    final adapter = FlutterSplashAdapter();
    await tester.pumpWidget(
      _harness(
        adapter: adapter,
        holdManual: true,
        brightness: ui.Brightness.dark,
        darkBackgroundColor: const Color(0xFF090A0F),
        darkImage: const SizedBox(key: Key('dark-logo'), width: 120, height: 120),
      ),
    );

    expect(find.byKey(const Key('dark-logo')), findsOneWidget);
    expect(find.byKey(const Key('light-logo')), findsNothing);
    final bgBox = tester.widget<ColoredBox>(find.byType(ColoredBox));
    expect(bgBox.color, const Color(0xFF090A0F));

    expect(
      () => adapter.hide(
        const SplashExit(kind: SplashExitKind.instant, durationMs: 100, scaleX1000: 1000),
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(adapter.state(), SplashState.visible);
  });

  test('NvSplashFlutterPlugin.registerWith wires zero-arg SplashClient()', () {
    NvServiceRegistry.clear();
    addTearDown(NvServiceRegistry.clear);
    NvServiceRegistry.restoreDefaults();
    NvSplashFlutterPlugin.registerWith();
    final client = SplashClient();
    expect(client.state(), isA<SplashState>());
  });
}
