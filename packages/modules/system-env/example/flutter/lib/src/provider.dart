/// Flutter [SystemEnvSnapshotProvider] bridging `MediaQuery` and `PlatformDispatcher`
/// into `nativeview_system_env_dart`.
library;

import 'dart:ui' show Brightness, Color, Locale;

import 'package:flutter/widgets.dart' show MediaQueryData;
import 'package:nativeview_system_env_dart/nativeview_system_env_dart.dart' as nv;

/// Packs a Flutter [Color] into canonical `0xRRGGBBAA` format using `packAccentRgba`.
int packFlutterColorRgba(Color color) {
  final r = (color.r * 255.0).round();
  final g = (color.g * 255.0).round();
  final b = (color.b * 255.0).round();
  final a = (color.a * 255.0).round();
  return nv.packAccentRgba(r, g, b, a);
}

/// Unpacks a canonical `0xRRGGBBAA` integer into a Flutter [Color].
Color unpackRgbaToFlutterColor(int rgba) {
  final r = (rgba >> 24) & 0xFF;
  final g = (rgba >> 16) & 0xFF;
  final b = (rgba >> 8) & 0xFF;
  final a = rgba & 0xFF;
  return Color.fromARGB(a, r, g, b);
}

/// Value-equality helper for [nv.RawThemeSnapshot].
bool rawThemeEquals(nv.RawThemeSnapshot a, nv.RawThemeSnapshot b) =>
    a.colorScheme == b.colorScheme &&
    a.contrast == b.contrast &&
    a.reducedMotion == b.reducedMotion &&
    a.reducedTransparency == b.reducedTransparency &&
    a.accentRgba == b.accentRgba &&
    a.fontScaleX1000 == b.fontScaleX1000 &&
    a.scaleFactorX100 == b.scaleFactorX100;

/// Value-equality helper for [nv.LocaleSnapshot].
bool localeSnapshotEquals(nv.LocaleSnapshot a, nv.LocaleSnapshot b) =>
    a.tag == b.tag &&
    a.language == b.language &&
    a.region == b.region &&
    a.textDirection == b.textDirection &&
    a.uses24hClock == b.uses24hClock &&
    a.timezone == b.timezone;

/// Live [nv.SystemEnvSnapshotProvider] fed by Flutter's `MediaQuery` and `PlatformDispatcher`,
/// with optional interactive theme/locale overrides for the showcase.
final class FlutterSystemEnvProvider implements nv.SystemEnvSnapshotProvider {
  FlutterSystemEnvProvider({
    nv.RawThemeSnapshot? initialTheme,
    nv.LocaleSnapshot? initialLocale,
  })  : _liveTheme = initialTheme ??
            const nv.RawThemeSnapshot(
              colorScheme: nv.RawColorScheme.unspecified,
              contrast: nv.RawContrastLevel.standard,
              reducedMotion: false,
              reducedTransparency: false,
              accentRgba: nv.defaultSystemAccentRgba,
              fontScaleX1000: 1000,
              scaleFactorX100: 100,
            ),
        _liveLocale = initialLocale ?? nv.parsePlatformLocale('en-US');

  nv.RawThemeSnapshot _liveTheme;
  nv.LocaleSnapshot _liveLocale;
  nv.RawThemeSnapshot? _overrideTheme;
  nv.LocaleSnapshot? _overrideLocale;

  nv.RawThemeSnapshot get liveTheme => _liveTheme;
  nv.LocaleSnapshot get liveLocale => _liveLocale;
  nv.RawThemeSnapshot? get overrideTheme => _overrideTheme;
  nv.LocaleSnapshot? get overrideLocale => _overrideLocale;

  bool get isThemeOverridden => _overrideTheme != null;
  bool get isLocaleOverridden => _overrideLocale != null;
  bool get hasAnyOverride => _overrideTheme != null || _overrideLocale != null;

  void setOverrideTheme(nv.RawThemeSnapshot? snapshot) {
    _overrideTheme = snapshot;
  }

  void setOverrideLocale(nv.LocaleSnapshot? locale) {
    _overrideLocale = locale;
  }

  /// Syncs live theme and locale snapshots from Flutter [MediaQueryData] and [Locale].
  ///
  /// Returns `(themeChanged, localeChanged)` indicating whether live values changed.
  (bool, bool) syncFromFlutter(
    MediaQueryData media,
    Locale locale, {
    Color? accentColor,
    String? timezone,
  }) {
    final nextTheme = nv.RawThemeSnapshot(
      colorScheme: media.platformBrightness == Brightness.dark
          ? nv.RawColorScheme.dark
          : nv.RawColorScheme.light,
      contrast: media.highContrast
          ? nv.RawContrastLevel.high
          : nv.RawContrastLevel.standard,
      reducedMotion: media.disableAnimations,
      reducedTransparency: false,
      accentRgba: accentColor != null
          ? packFlutterColorRgba(accentColor)
          : nv.defaultSystemAccentRgba,
      fontScaleX1000: nv.clampFontScaleX1000(media.textScaler.scale(1.0)),
      scaleFactorX100: nv.clampScaleFactorX100(media.devicePixelRatio),
    );

    final nextLocale = nv.parsePlatformLocale(
      locale.toLanguageTag(),
      uses24hClock: media.alwaysUse24HourFormat,
      timezone: timezone,
    );

    final themeChanged = !rawThemeEquals(_liveTheme, nextTheme);
    final localeChanged = !localeSnapshotEquals(_liveLocale, nextLocale);
    _liveTheme = nextTheme;
    _liveLocale = nextLocale;
    return (themeChanged, localeChanged);
  }

  @override
  nv.RawThemeSnapshot readTheme() => _overrideTheme ?? _liveTheme;

  @override
  nv.LocaleSnapshot readLocale() => _overrideLocale ?? _liveLocale;
}
