/// Dart Direct-First Hybrid FFI SystemEnv host leaf (`HybridSystemEnvHost`) with BCP-47 locale
/// parsing, clamped 12-byte POD theme snapshots, and retained `DirectEventHub` event emission.
library;

import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/nv_host_ffi.dart';

import 'system_env_hybrid.generated.dart';

/// Default system accent color (`#007AFFFF` in `0xRRGGBBAA` order) when the OS does not expose one.
const int defaultSystemAccentRgba = 0x007AFFFF;

const Set<String> _rtlLanguages = <String>{
  'ar',
  'dv',
  'fa',
  'he',
  'iw',
  'ku',
  'ps',
  'sd',
  'ug',
  'ur',
  'yi',
};

/// Clamps a logical text scale factor into `[500, 3500]` milli-units (`1000` when invalid).
int clampFontScaleX1000(double scale) {
  if (!scale.isFinite || scale <= 0) {
    return 1000;
  }
  final scaled = (scale * 1000.0).round();
  if (scaled < 500) {
    return 500;
  }
  if (scaled > 3500) {
    return 3500;
  }
  return scaled;
}

/// Clamps a device pixel ratio into `[50, 1000]` centi-units (`100` when invalid).
int clampScaleFactorX100(double scaleFactor) {
  if (!scaleFactor.isFinite || scaleFactor <= 0) {
    return 100;
  }
  final scaled = (scaleFactor * 100.0).round();
  if (scaled < 50) {
    return 50;
  }
  if (scaled > 1000) {
    return 1000;
  }
  return scaled;
}

/// Packs 8-bit sRGB channels into canonical `0xRRGGBBAA` unsigned 32-bit integer format.
int packAccentRgba(int r, int g, int b, [int a = 0xFF]) =>
    ((r & 0xFF) << 24) | ((g & 0xFF) << 16) | ((b & 0xFF) << 8) | (a & 0xFF);

/// Infers base writing direction from a BCP-47 primary language subtag.
TextDirection inferTextDirection(String languageCode) =>
    _rtlLanguages.contains(languageCode.toLowerCase()) ? TextDirection.rtl : TextDirection.ltr;

/// Parses a platform locale identifier (POSIX `en_US.UTF-8`, BCP-47 `ar-EG`, `C`, etc.) into a
/// canonical [LocaleSnapshot].
LocaleSnapshot parsePlatformLocale(
  String rawLocale, {
  bool uses24hClock = false,
  String? timezone,
}) {
  var cleaned = rawLocale.trim();
  final dotIdx = cleaned.indexOf('.');
  if (dotIdx >= 0) {
    cleaned = cleaned.substring(0, dotIdx);
  }
  final atIdx = cleaned.indexOf('@');
  if (atIdx >= 0) {
    cleaned = cleaned.substring(0, atIdx);
  }
  cleaned = cleaned.replaceAll('_', '-');
  if (cleaned.isEmpty || cleaned == 'C' || cleaned == 'POSIX') {
    cleaned = 'en-US';
  }
  final parts = cleaned.split('-').where((s) => s.isNotEmpty).toList(growable: false);
  final effectiveParts = parts.isEmpty ? const <String>['en', 'US'] : parts;
  final language = effectiveParts.first.toLowerCase();
  var region = '';
  for (var i = 1; i < effectiveParts.length; i++) {
    final seg = effectiveParts[i];
    if (seg.length == 1) {
      // Stop before BCP-47 extension / private-use singletons (-u-, -t-, -x-, ...).
      break;
    }
    if (seg.length == 2 && _isAsciiLetters(seg)) {
      region = seg.toUpperCase();
      break;
    }
    if (seg.length == 3 && _isAsciiDigits(seg)) {
      region = seg;
      break;
    }
  }
  final normalizedTag = parts.isEmpty
      ? 'en-US'
      : (region.isNotEmpty && effectiveParts.length == 2 ? '$language-$region' : cleaned);
  final tz = (timezone ?? DateTime.now().timeZoneName).trim();
  return LocaleSnapshot(
    tag: normalizedTag.isEmpty ? 'en-US' : normalizedTag,
    language: language,
    region: region,
    textDirection: inferTextDirection(language),
    uses24hClock: uses24hClock,
    timezone: tz.isEmpty ? 'UTC' : tz,
  );
}

bool _isAsciiLetters(String s) {
  for (var i = 0; i < s.length; i++) {
    final c = s.codeUnitAt(i);
    if (!((c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A))) {
      return false;
    }
  }
  return true;
}

bool _isAsciiDigits(String s) {
  for (var i = 0; i < s.length; i++) {
    final c = s.codeUnitAt(i);
    if (c < 0x30 || c > 0x39) {
      return false;
    }
  }
  return true;
}

/// Supplies live theme and locale snapshots to [DartSystemEnvHost].
abstract interface class SystemEnvSnapshotProvider {
  /// Reads the current 12-byte POD system theme snapshot.
  RawThemeSnapshot readTheme();

  /// Reads the current system locale & regional snapshot.
  LocaleSnapshot readLocale();
}

/// Portable Dart VM [SystemEnvSnapshotProvider] backed by `dart:io` `Platform.localeName` and
/// `DateTime.now().timeZoneName`.
final class PlatformSystemEnvProvider implements SystemEnvSnapshotProvider {
  const PlatformSystemEnvProvider({
    this.colorScheme = RawColorScheme.unspecified,
    this.contrast = RawContrastLevel.standard,
    this.reducedMotion = false,
    this.reducedTransparency = false,
    this.accentRgba = defaultSystemAccentRgba,
    this.fontScale = 1.0,
    this.scaleFactor = 1.0,
    this.uses24hClock = false,
  });

  final RawColorScheme colorScheme;
  final RawContrastLevel contrast;
  final bool reducedMotion;
  final bool reducedTransparency;
  final int accentRgba;
  final double fontScale;
  final double scaleFactor;
  final bool uses24hClock;

  @override
  RawThemeSnapshot readTheme() => RawThemeSnapshot(
        colorScheme: colorScheme,
        contrast: contrast,
        reducedMotion: reducedMotion,
        reducedTransparency: reducedTransparency,
        accentRgba: accentRgba,
        fontScaleX1000: clampFontScaleX1000(fontScale),
        scaleFactorX100: clampScaleFactorX100(scaleFactor),
      );

  @override
  LocaleSnapshot readLocale() => parsePlatformLocale(
        Platform.localeName,
        uses24hClock: uses24hClock,
      );
}

/// Dart Direct-FFI [HybridSystemEnvHost] polling snapshots and pushing retained events into `DirectEventHub`.
final class DartSystemEnvHost extends HybridSystemEnvHost {
  DartSystemEnvHost({
    SystemEnvSnapshotProvider? provider,
    this.themeEmitter,
    this.localeEmitter,
  }) : _provider = provider ?? const PlatformSystemEnvProvider();

  SystemEnvSnapshotProvider _provider;
  NvDirectEventSink? _eventSink;

  /// Optional test hook intercepting outgoing `theme_changed` events before native emission.
  int Function(NvSurfaceToken target, RawThemeSnapshot snapshot)? themeEmitter;

  /// Optional test hook intercepting outgoing `locale_changed` events before native emission.
  int Function(NvSurfaceToken target, LocaleSnapshot locale)? localeEmitter;

  SystemEnvSnapshotProvider get provider => _provider;

  set provider(SystemEnvSnapshotProvider value) {
    _provider = value;
  }

  /// Attaches a `DirectEventHub` sink and optionally seeds retained theme/locale snapshots immediately.
  int attachEventSink(
    NvDirectEventSink sink, {
    bool seedRetained = true,
    NvSurfaceToken? target,
  }) {
    _eventSink = sink;
    if (!seedRetained) {
      return ModStatus.ok.code;
    }
    return emitCurrentSnapshots(target: target);
  }

  /// Detaches the active `DirectEventHub` sink.
  void detachEventSink() {
    _eventSink = null;
  }

  @override
  RawThemeSnapshot getTheme(NvSurfaceToken surface) => _provider.readTheme();

  @override
  LocaleSnapshot getLocale(NvSurfaceToken surface) => _provider.readLocale();

  /// Emits both current retained `theme_changed` and `locale_changed` snapshots.
  int emitCurrentSnapshots({NvSurfaceToken? target}) {
    final stTheme = notifyThemeChanged(target: target);
    final stLocale = notifyLocaleChanged(target: target);
    return stTheme < 0 ? stTheme : stLocale;
  }

  /// Pushes a retained `theme_changed` event into `DirectEventHub`.
  int notifyThemeChanged({RawThemeSnapshot? snapshot, NvSurfaceToken? target}) {
    final dest = target ?? nvSurfaceToken();
    final snap = snapshot ?? getTheme(dest);
    final hook = themeEmitter;
    if (hook != null) {
      return hook(dest, snap);
    }
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) {
      return ModStatus.ok.code;
    }
    return emitSystemEnvThemeChanged(sink, dest, SystemEnvThemeChangedEvent(snapshot: snap));
  }

  /// Pushes a retained `locale_changed` event into `DirectEventHub`.
  int notifyLocaleChanged({LocaleSnapshot? locale, NvSurfaceToken? target}) {
    final dest = target ?? nvSurfaceToken();
    final snap = locale ?? getLocale(dest);
    final hook = localeEmitter;
    if (hook != null) {
      return hook(dest, snap);
    }
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) {
      return ModStatus.ok.code;
    }
    return emitSystemEnvLocaleChanged(sink, dest, SystemEnvLocaleChangedEvent(locale: snap));
  }
}
