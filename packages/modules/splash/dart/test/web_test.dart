import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_splash_dart/web.dart';
import 'package:test/test.dart';

void main() {
  test('web-safe entrypoint validates image width, exit params, and wire codecs', () {
    expect(SplashValidator.isValidImageWidthDp(NvSplashPolicy.minImageWidthDp), isTrue);
    expect(SplashValidator.isValidImageWidthDp(NvSplashPolicy.maxImageWidthDp), isTrue);
    expect(SplashValidator.isValidImageWidthDp(NvSplashPolicy.minImageWidthDp - 1), isFalse);
    expect(SplashValidator.isValidImageWidthDp(NvSplashPolicy.maxImageWidthDp + 1), isFalse);
    expect(
      () => SplashValidator.validateImageWidthDp(NvSplashPolicy.minImageWidthDp - 1),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    const exit = SplashExit(
      kind: SplashExitKind.scaleFade,
      durationMs: NvSplashPolicy.defaultExitDurationMs,
      scaleX1000: NvSplashPolicy.defaultExitScaleX1000,
    );
    final w = WireWriter();
    exit.encodeWire(w);
    final decoded = SplashExit.decodeWire(WireReader(w.toBytes()));
    expect(decoded.kind, exit.kind);
    expect(decoded.durationMs, exit.durationMs);
    expect(decoded.scaleX1000, exit.scaleX1000);

    final adapter = InMemorySplashAdapter();
    expect(adapter.state(), SplashState.visible);
    expect(adapter.onFirstFrame(), isTrue);
    expect(adapter.state(), SplashState.hidden);
  });
}
