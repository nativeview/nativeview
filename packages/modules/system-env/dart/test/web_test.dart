/// Web-safe test suite verifying `package:nativeview_system_env_dart/web.dart` compiles and runs
/// with zero `dart:ffi` or `dart:io` imports.
import 'package:nativeview_system_env_dart/web.dart';
import 'package:test/test.dart';

void main() {
  test('web-safe system-env parses POSIX/BCP-47 locales and clamps theme scales', () {
    final loc = parsePlatformLocale('ar_EG.UTF-8', uses24hClock: true, timezone: 'Africa/Cairo');
    expect(loc.tag, 'ar-EG');
    expect(loc.language, 'ar');
    expect(loc.region, 'EG');
    expect(loc.textDirection, TextDirection.rtl);
    expect(loc.uses24hClock, isTrue);
    expect(loc.timezone, 'Africa/Cairo');

    final theme = RawThemeSnapshot(
      colorScheme: RawColorScheme.dark,
      contrast: RawContrastLevel.high,
      reducedMotion: true,
      reducedTransparency: false,
      accentRgba: packAccentRgba(0x12, 0x34, 0x56),
      fontScaleX1000: clampFontScaleX1000(1.25),
      scaleFactorX100: clampScaleFactorX100(2.0),
    );
    expect(theme.accentRgba, 0x123456FF);
    expect(theme.fontScaleX1000, 1250);
    expect(theme.scaleFactorX100, 200);
    expect(clampFontScaleX1000(double.nan), 1000);
    expect(clampScaleFactorX100(-1.0), 100);
  });
}
