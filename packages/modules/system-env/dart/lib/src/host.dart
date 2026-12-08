/// Dart Direct-First Hybrid FFI SystemEnv host leaf (`HybridSystemEnvHost`) with `dart:io`
/// locale probing and retained `DirectEventHub` event emission.
library;

import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'adapter.dart';
import 'system_env_hybrid.generated.dart';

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
