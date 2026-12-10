import 'package:nativeview_splash_dart/api.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:test/test.dart';

void main() {
  test('DartSplashHost validates exits and reports hidden state', () {
    final surface = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final host = DartSplashHost();
    host.preventAutoHide(surface);
    expect(host.state(surface), equals(SplashState.hidden));
    expect(host.metrics(surface).visible, isFalse);
    host.hideValue(
      surface,
      const SplashExit(
        kind: SplashExitKind.instant,
        durationMs: 0,
        scaleX1000: 1000,
      ),
    );
  });
}
