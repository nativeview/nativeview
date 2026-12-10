import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';

void main() {
  testWidgets('NvDirectOsModules wires DartSplashHost and FlutterSplashAdapter with NvSplashOverlay',
      (WidgetTester tester) async {
    final modules = NvDirectOsModules(autoProbeProcessOsModules: false);
    addTearDown(modules.dispose);

    final adapter = modules.flutterSplash;
    expect(adapter, isNotNull);
    expect(identical(modules.splash.adapter, adapter), isTrue);

    final surface = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    expect(modules.splash.state(surface), SplashState.visible);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: SizedBox(
            width: 600,
            height: 400,
            child: NvSplashOverlay(
              adapter: adapter!,
              holdManual: true,
              image: const SizedBox(key: Key('pack-splash-logo'), width: 100, height: 100),
              imageWidth: 100,
              child: const Text('Standard Pack App'),
            ),
          ),
        ),
      ),
    );

    final metrics = modules.splash.metrics(surface);
    expect(metrics.visible, isTrue);
    expect(metrics.hasIconRect, isTrue);
    expect(metrics.viewportWidth, closeTo(600, 0.5));
    expect(metrics.viewportHeight, closeTo(400, 0.5));
    expect(metrics.iconWidth, closeTo(100, 0.5));

    modules.splash.hideValue(
      surface,
      const SplashExit(kind: SplashExitKind.instant, durationMs: 0, scaleX1000: 1000),
    );
    expect(modules.splash.state(surface), SplashState.hidden);
    await tester.pump();
    expect(find.byKey(const Key('pack-splash-logo')), findsNothing);
  });

  test('NvDirectOsModules(bindFlutterAdapters: false) uses InMemorySplashAdapter default', () {
    final modules = NvDirectOsModules(
      bindFlutterAdapters: false,
      autoProbeProcessOsModules: false,
    );
    addTearDown(modules.dispose);
    expect(modules.flutterSplash, isNull);
    expect(modules.splash.adapter, isA<InMemorySplashAdapter>());
  });
}
