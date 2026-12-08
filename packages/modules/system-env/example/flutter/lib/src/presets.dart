/// Theme and locale simulation presets and formatting helpers for the Flutter showcase.
library;

import 'package:nativeview_system_env_dart/nativeview_system_env_dart.dart' as nv;

/// Interactive theme simulation preset.
final class ThemePreset {
  const ThemePreset({
    required this.keyName,
    required this.label,
    required this.summary,
    required this.snapshot,
  });

  final String keyName;
  final String label;
  final String summary;
  final nv.RawThemeSnapshot snapshot;
}

/// Interactive locale simulation preset parsed through [nv.parsePlatformLocale].
final class LocalePreset {
  const LocalePreset({
    required this.keyName,
    required this.label,
    required this.rawTag,
    required this.timezone,
    required this.uses24hClock,
  });

  final String keyName;
  final String label;
  final String rawTag;
  final String timezone;
  final bool uses24hClock;

  nv.LocaleSnapshot toSnapshot() => nv.parsePlatformLocale(
        rawTag,
        uses24hClock: uses24hClock,
        timezone: timezone,
      );
}

/// Shared catalog of presets and readout formatters.
abstract final class SystemEnvCatalog {
  static const List<ThemePreset> themePresets = <ThemePreset>[
    ThemePreset(
      keyName: 'preset-theme-light',
      label: 'Light Standard',
      summary: 'Light • 1.00x font • 1.00x DPR',
      snapshot: nv.RawThemeSnapshot(
        colorScheme: nv.RawColorScheme.light,
        contrast: nv.RawContrastLevel.standard,
        reducedMotion: false,
        reducedTransparency: false,
        accentRgba: 0x007AFFFF,
        fontScaleX1000: 1000,
        scaleFactorX100: 100,
      ),
    ),
    ThemePreset(
      keyName: 'preset-theme-dark',
      label: 'Dark Retina 2x',
      summary: 'Dark • 1.25x font • 2.00x DPR',
      snapshot: nv.RawThemeSnapshot(
        colorScheme: nv.RawColorScheme.dark,
        contrast: nv.RawContrastLevel.standard,
        reducedMotion: false,
        reducedTransparency: false,
        accentRgba: 0x5E5CE6FF,
        fontScaleX1000: 1250,
        scaleFactorX100: 200,
      ),
    ),
    ThemePreset(
      keyName: 'preset-theme-high-contrast',
      label: 'High Contrast + Reduced Motion',
      summary: 'Dark High Contrast • Reduced Motion & Transparency',
      snapshot: nv.RawThemeSnapshot(
        colorScheme: nv.RawColorScheme.dark,
        contrast: nv.RawContrastLevel.high,
        reducedMotion: true,
        reducedTransparency: true,
        accentRgba: 0xFFB800FF,
        fontScaleX1000: 1500,
        scaleFactorX100: 200,
      ),
    ),
    ThemePreset(
      keyName: 'preset-theme-light-high-contrast',
      label: 'Light High Contrast',
      summary: 'Light High Contrast • Reduced Transparency',
      snapshot: nv.RawThemeSnapshot(
        colorScheme: nv.RawColorScheme.light,
        contrast: nv.RawContrastLevel.high,
        reducedMotion: false,
        reducedTransparency: true,
        accentRgba: 0x0050D8FF,
        fontScaleX1000: 1150,
        scaleFactorX100: 200,
      ),
    ),
  ];

  static const List<LocalePreset> localePresets = <LocalePreset>[
    LocalePreset(
      keyName: 'preset-locale-en',
      label: 'en-US (LTR 12h)',
      rawTag: 'en_US.UTF-8',
      timezone: 'America/New_York',
      uses24hClock: false,
    ),
    LocalePreset(
      keyName: 'preset-locale-ar',
      label: 'ar-EG (RTL 24h)',
      rawTag: 'ar_EG.UTF-8',
      timezone: 'Africa/Cairo',
      uses24hClock: true,
    ),
    LocalePreset(
      keyName: 'preset-locale-he',
      label: 'he-IL (RTL 24h)',
      rawTag: 'he-IL',
      timezone: 'Asia/Jerusalem',
      uses24hClock: true,
    ),
    LocalePreset(
      keyName: 'preset-locale-ja',
      label: 'ja-JP (LTR 24h)',
      rawTag: 'ja-JP',
      timezone: 'Asia/Tokyo',
      uses24hClock: true,
    ),
  ];

  static String colorSchemeLabel(nv.RawColorScheme scheme) => switch (scheme) {
        nv.RawColorScheme.unspecified => 'Unspecified',
        nv.RawColorScheme.light => 'Light',
        nv.RawColorScheme.dark => 'Dark',
      };

  static String contrastLabel(nv.RawContrastLevel contrast) => switch (contrast) {
        nv.RawContrastLevel.standard => 'Standard',
        nv.RawContrastLevel.high => 'High',
      };

  static String directionLabel(nv.TextDirection direction) => switch (direction) {
        nv.TextDirection.ltr => 'LTR',
        nv.TextDirection.rtl => 'RTL',
      };

  static String accentHex(int rgba) =>
      '#${(rgba & 0xFFFFFFFF).toRadixString(16).toUpperCase().padLeft(8, '0')}';

  static String fontScaleText(int x1000) =>
      '${(x1000 / 1000.0).toStringAsFixed(2)}x ($x1000)';

  static String scaleFactorText(int x100) =>
      '${(x100 / 100.0).toStringAsFixed(2)}x ($x100)';

  static String themeSummary(nv.RawThemeSnapshot snapshot) {
    final scheme = colorSchemeLabel(snapshot.colorScheme);
    final contrast = contrastLabel(snapshot.contrast);
    final motion = snapshot.reducedMotion ? 'reduced-motion' : 'full-motion';
    final font = (snapshot.fontScaleX1000 / 1000.0).toStringAsFixed(2);
    final dpr = (snapshot.scaleFactorX100 / 100.0).toStringAsFixed(2);
    return '$scheme / $contrast / $motion / ${accentHex(snapshot.accentRgba)} / font ${font}x / DPR ${dpr}x';
  }

  static String localeSummary(nv.LocaleSnapshot locale) {
    final dir = directionLabel(locale.textDirection);
    final clock = locale.uses24hClock ? '24h' : '12h';
    final region = locale.region.isEmpty ? 'none' : locale.region;
    return '${locale.tag} (${locale.language}/$region) • $dir • $clock • ${locale.timezone}';
  }
}
