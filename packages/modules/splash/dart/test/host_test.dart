import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_splash_dart/ffi.dart';
import 'package:test/test.dart';

final class _BadMetricsAdapter implements SplashPlatformAdapter {
  _BadMetricsAdapter(this.badMetrics);
  final SplashMetrics badMetrics;

  @override
  void preventAutoHide() {}

  @override
  void hide(SplashExit exit) {}

  @override
  SplashState state() => SplashState.visible;

  @override
  SplashMetrics metrics() => badMetrics;
}

void main() {
  group('DartSplashHost & MemorySplashHost', () {
    test('defaults to InMemorySplashAdapter starting Visible and supports full lifecycle', () {
      final surface = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final host = DartSplashHost();
      final client = SplashClient(host, surface: surface);

      expect(client.state(), SplashState.visible);
      expect(client.metrics().visible, isTrue);

      client.preventAutoHide();
      final mem = host.adapter as InMemorySplashAdapter;
      expect(mem.autoHidePrevented, isTrue);
      expect(mem.preventAutoHideCalls, 1);
      expect(mem.onFirstFrame(), isFalse);
      expect(client.state(), SplashState.visible);

      client.hideInstant();
      expect(client.state(), SplashState.hidden);
      expect(client.metrics().visible, isFalse);
      expect(mem.hideCalls, 1);
    });

    test('supports deferred hiding for Fade and ScaleFade and immediate settling for Instant', () {
      final surface = nvSurfaceToken(surfaceId: 2, reloadGen: 1);
      final host = MemorySplashHost(
        deferredSettling: true,
        initialMetrics: const SplashMetrics(
          visible: true,
          hasIconRect: true,
          iconX: 135,
          iconY: 362,
          iconWidth: 120,
          iconHeight: 120,
          viewportWidth: 390,
          viewportHeight: 844,
        ),
      );
      final client = SplashClient(host, surface: surface);

      client.hideScaleFade(durationMs: 240, scaleX1000: 1120);
      expect(client.state(), SplashState.hiding);
      final hidingMetrics = client.metrics();
      expect(hidingMetrics.visible, isTrue);
      expect(hidingMetrics.hasIconRect, isTrue);
      expect(hidingMetrics.iconWidth, 120);
      expect(hidingMetrics.viewportWidth, 390);

      // Calling hide() while Hiding is an idempotent no-op.
      client.hideFade(durationMs: 100);
      expect(client.state(), SplashState.hiding);
      expect(host.memory.lastExit?.kind, SplashExitKind.scaleFade);

      expect(host.memory.finishHide(), isTrue);
      expect(host.memory.finishHide(), isFalse);
      expect(client.state(), SplashState.hidden);
      expect(client.metrics().visible, isFalse);

      // Reset and test reducedMotion downgrades ScaleFade to opacity-only Fade (preserves hiding).
      host.memory.reset();
      host.memory.reducedMotion = true;
      expect(client.state(), SplashState.visible);
      client.hideScaleFade(durationMs: 300, scaleX1000: 1200);
      expect(client.state(), SplashState.hiding);
      expect(host.memory.lastExit?.kind, SplashExitKind.fade);
      expect(host.memory.lastExit?.scaleX1000, 1000);
      expect(host.memory.finishHide(), isTrue);
      expect(client.state(), SplashState.hidden);
    });

    test('validates exit bounds against generated NvSplashPolicy', () {
      final surface = nvSurfaceToken(surfaceId: 3, reloadGen: 1);
      final host = DartSplashHost();

      // Instant with non-zero duration rejected.
      expect(
        () => host.hideValue(
          surface,
          const SplashExit(kind: SplashExitKind.instant, durationMs: 1, scaleX1000: 1000),
        ),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );

      // Duration above policy max rejected.
      expect(
        () => host.hideValue(
          surface,
          SplashExit(
            kind: SplashExitKind.fade,
            durationMs: NvSplashPolicy.maxExitDurationMs + 1,
            scaleX1000: 1000,
          ),
        ),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );

      // ScaleFade below min and above max rejected.
      expect(
        () => host.hideValue(
          surface,
          SplashExit(
            kind: SplashExitKind.scaleFade,
            durationMs: 240,
            scaleX1000: NvSplashPolicy.minExitScaleX1000 - 1,
          ),
        ),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
      expect(
        () => host.hideValue(
          surface,
          SplashExit(
            kind: SplashExitKind.scaleFade,
            durationMs: 240,
            scaleX1000: NvSplashPolicy.maxExitScaleX1000 + 1,
          ),
        ),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );

      // Boundary values succeed.
      host.hideValue(
        surface,
        SplashExit(
          kind: SplashExitKind.scaleFade,
          durationMs: NvSplashPolicy.maxExitDurationMs,
          scaleX1000: NvSplashPolicy.maxExitScaleX1000,
        ),
      );
      expect(host.state(surface), SplashState.hidden);
    });

    test('validates metrics returned from custom adapters', () {
      final surface = nvSurfaceToken(surfaceId: 4, reloadGen: 1);
      final badNan = DartSplashHost(
        adapter: _BadMetricsAdapter(
          const SplashMetrics(
            visible: true,
            hasIconRect: true,
            iconX: double.nan,
            iconY: 0,
            iconWidth: 100,
            iconHeight: 100,
            viewportWidth: 800,
            viewportHeight: 600,
          ),
        ),
      );
      expect(
        () => badNan.metrics(surface),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );

      final badNeg = DartSplashHost(
        adapter: _BadMetricsAdapter(
          const SplashMetrics(
            visible: true,
            hasIconRect: true,
            iconX: 0,
            iconY: 0,
            iconWidth: -5,
            iconHeight: 100,
            viewportWidth: 800,
            viewportHeight: 600,
          ),
        ),
      );
      expect(
        () => badNeg.metrics(surface),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
    });

    test('UnsupportedSplashAdapter reports hidden state and enforces exit validation', () {
      final surface = nvSurfaceToken(surfaceId: 5, reloadGen: 1);
      final host = DartSplashHost(adapter: const UnsupportedSplashAdapter());
      expect(host.state(surface), SplashState.hidden);
      expect(host.metrics(surface).visible, isFalse);
      expect(
        () => host.hideValue(
          surface,
          const SplashExit(kind: SplashExitKind.instant, durationMs: 5, scaleX1000: 1000),
        ),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
    });
  });
}
