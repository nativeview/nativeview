/// ChangeNotifier controller wiring [DartSystemEnvHost] and [FlutterSystemEnvProvider]
/// to live MediaQuery/PlatformDispatcher reads, simulation overrides, and retained wire events.
library;

import 'dart:collection' show UnmodifiableListView;
import 'dart:ui' show Color, Locale;

import 'package:flutter/foundation.dart' show ChangeNotifier;
import 'package:flutter/widgets.dart' show MediaQueryData;
import 'package:nativeview_host/ffi.dart' show NvSurfaceToken, nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart' show ModStatus;
import 'package:nativeview_system_env_dart/nativeview_system_env_dart.dart' as nv;

import 'presets.dart';
import 'provider.dart';

/// Retained Direct-FFI event type emitted by [nv.DartSystemEnvHost].
enum SystemEnvEventKind {
  themeChanged('theme_changed'),
  localeChanged('locale_changed');

  const SystemEnvEventKind(this.label);

  final String label;
}

/// Origin of a recorded retained event.
enum SystemEnvEventSource {
  liveMediaQuery('Live MediaQuery'),
  override('Override');

  const SystemEnvEventSource(this.label);

  final String label;
}

/// Single retained change event verified through the generated wire codec.
final class SystemEnvEventEntry {
  const SystemEnvEventEntry({
    required this.id,
    required this.kind,
    required this.source,
    required this.summary,
    required this.wireBytesCount,
    required this.retained,
  });

  final int id;
  final SystemEnvEventKind kind;
  final SystemEnvEventSource source;
  final String summary;
  final int wireBytesCount;
  final bool retained;
}

/// Interactive controller driving [nv.DartSystemEnvHost] over [FlutterSystemEnvProvider].
final class SystemEnvShowcaseController extends ChangeNotifier {
  SystemEnvShowcaseController({
    FlutterSystemEnvProvider? provider,
    nv.DartSystemEnvHost? host,
    NvSurfaceToken? surface,
    this.backendSummary = 'DartSystemEnvHost -> FlutterSystemEnvProvider',
  })  : _provider = provider ?? FlutterSystemEnvProvider(),
        surface = surface ?? nvSurfaceToken(surfaceId: 1, reloadGen: 1) {
    _host = host ?? nv.DartSystemEnvHost(provider: _provider);
    _host.themeEmitter = _onThemeEvent;
    _host.localeEmitter = _onLocaleEvent;
  }

  static const int maxHistoryCount = 60;

  final FlutterSystemEnvProvider _provider;
  late final nv.DartSystemEnvHost _host;
  final NvSurfaceToken surface;
  final String backendSummary;

  bool _hasInitialSync = false;
  SystemEnvEventSource _pendingSource = SystemEnvEventSource.liveMediaQuery;
  int _themeEventCount = 0;
  int _localeEventCount = 0;
  int _nextEventId = 1;
  String? _lastError;
  final List<SystemEnvEventEntry> _events = <SystemEnvEventEntry>[];

  nv.DartSystemEnvHost get host => _host;
  FlutterSystemEnvProvider get provider => _provider;

  nv.RawThemeSnapshot get activeTheme => _host.getTheme(surface);
  nv.LocaleSnapshot get activeLocale => _host.getLocale(surface);
  nv.RawThemeSnapshot get liveTheme => _provider.liveTheme;
  nv.LocaleSnapshot get liveLocale => _provider.liveLocale;

  bool get isThemeOverridden => _provider.isThemeOverridden;
  bool get isLocaleOverridden => _provider.isLocaleOverridden;
  bool get hasAnyOverride => _provider.hasAnyOverride;
  int get themeEventCount => _themeEventCount;
  int get localeEventCount => _localeEventCount;
  String? get lastError => _lastError;
  List<SystemEnvEventEntry> get events => UnmodifiableListView<SystemEnvEventEntry>(_events);

  /// Updates live snapshots from Flutter [MediaQueryData] and [Locale].
  ///
  /// When called inside `State.didChangeDependencies`, pass `notify: false` so the
  /// upcoming `build` pass renders the updated state without scheduling extra frames.
  void syncFromFlutter(
    MediaQueryData media,
    Locale locale, {
    Color? accentColor,
    String? timezone,
    bool forceEmit = false,
    bool notify = true,
  }) {
    final (themeChanged, localeChanged) = _provider.syncFromFlutter(
      media,
      locale,
      accentColor: accentColor,
      timezone: timezone,
    );

    final isFirst = !_hasInitialSync;
    _hasInitialSync = true;

    final emitTheme = (isFirst || forceEmit || themeChanged) && !isThemeOverridden;
    final emitLocale = (isFirst || forceEmit || localeChanged) && !isLocaleOverridden;

    if (emitTheme) {
      _emitWithSource(SystemEnvEventSource.liveMediaQuery, () {
        _host.notifyThemeChanged(snapshot: _provider.liveTheme, target: surface);
      });
    }
    if (emitLocale) {
      _emitWithSource(SystemEnvEventSource.liveMediaQuery, () {
        _host.notifyLocaleChanged(locale: _provider.liveLocale, target: surface);
      });
    }

    if (notify && (emitTheme || emitLocale || themeChanged || localeChanged)) {
      notifyListeners();
    }
  }

  /// Clears active overrides, re-reads live Flutter `MediaQuery` / `PlatformDispatcher`,
  /// and emits retained `theme_changed` and `locale_changed` snapshots.
  void refreshLive(
    MediaQueryData media,
    Locale locale, {
    Color? accentColor,
    String? timezone,
  }) {
    _provider.setOverrideTheme(null);
    _provider.setOverrideLocale(null);
    _provider.syncFromFlutter(
      media,
      locale,
      accentColor: accentColor,
      timezone: timezone,
    );
    _hasInitialSync = true;
    _emitWithSource(SystemEnvEventSource.liveMediaQuery, () {
      _host.emitCurrentSnapshots(target: surface);
    });
    notifyListeners();
  }

  void clearOverrides() {
    final hadTheme = _provider.isThemeOverridden;
    final hadLocale = _provider.isLocaleOverridden;
    if (!hadTheme && !hadLocale) return;
    _provider.setOverrideTheme(null);
    _provider.setOverrideLocale(null);
    _emitWithSource(SystemEnvEventSource.liveMediaQuery, () {
      if (hadTheme) {
        _host.notifyThemeChanged(target: surface);
      }
      if (hadLocale) {
        _host.notifyLocaleChanged(target: surface);
      }
    });
    notifyListeners();
  }

  void applyThemePreset(ThemePreset preset) {
    _provider.setOverrideTheme(preset.snapshot);
    _emitWithSource(SystemEnvEventSource.override, () {
      _host.notifyThemeChanged(snapshot: preset.snapshot, target: surface);
    });
    notifyListeners();
  }

  void applyLocalePreset(LocalePreset preset) {
    final snapshot = preset.toSnapshot();
    _provider.setOverrideLocale(snapshot);
    _emitWithSource(SystemEnvEventSource.override, () {
      _host.notifyLocaleChanged(locale: snapshot, target: surface);
    });
    notifyListeners();
  }

  void setColorScheme(nv.RawColorScheme scheme) {
    final current = activeTheme;
    if (current.colorScheme == scheme) return;
    _updateThemeOverride(
      nv.RawThemeSnapshot(
        colorScheme: scheme,
        contrast: current.contrast,
        reducedMotion: current.reducedMotion,
        reducedTransparency: current.reducedTransparency,
        accentRgba: current.accentRgba,
        fontScaleX1000: current.fontScaleX1000,
        scaleFactorX100: current.scaleFactorX100,
      ),
    );
  }

  void setContrast(nv.RawContrastLevel contrast) {
    final current = activeTheme;
    if (current.contrast == contrast) return;
    _updateThemeOverride(
      nv.RawThemeSnapshot(
        colorScheme: current.colorScheme,
        contrast: contrast,
        reducedMotion: current.reducedMotion,
        reducedTransparency: current.reducedTransparency,
        accentRgba: current.accentRgba,
        fontScaleX1000: current.fontScaleX1000,
        scaleFactorX100: current.scaleFactorX100,
      ),
    );
  }

  void setReducedMotion(bool enabled) {
    final current = activeTheme;
    if (current.reducedMotion == enabled) return;
    _updateThemeOverride(
      nv.RawThemeSnapshot(
        colorScheme: current.colorScheme,
        contrast: current.contrast,
        reducedMotion: enabled,
        reducedTransparency: current.reducedTransparency,
        accentRgba: current.accentRgba,
        fontScaleX1000: current.fontScaleX1000,
        scaleFactorX100: current.scaleFactorX100,
      ),
    );
  }

  void setReducedTransparency(bool enabled) {
    final current = activeTheme;
    if (current.reducedTransparency == enabled) return;
    _updateThemeOverride(
      nv.RawThemeSnapshot(
        colorScheme: current.colorScheme,
        contrast: current.contrast,
        reducedMotion: current.reducedMotion,
        reducedTransparency: enabled,
        accentRgba: current.accentRgba,
        fontScaleX1000: current.fontScaleX1000,
        scaleFactorX100: current.scaleFactorX100,
      ),
    );
  }

  void setFontScale(double scale) {
    final clamped = nv.clampFontScaleX1000(scale);
    final current = activeTheme;
    if (current.fontScaleX1000 == clamped) return;
    _updateThemeOverride(
      nv.RawThemeSnapshot(
        colorScheme: current.colorScheme,
        contrast: current.contrast,
        reducedMotion: current.reducedMotion,
        reducedTransparency: current.reducedTransparency,
        accentRgba: current.accentRgba,
        fontScaleX1000: clamped,
        scaleFactorX100: current.scaleFactorX100,
      ),
    );
  }

  void setScaleFactor(double factor) {
    final clamped = nv.clampScaleFactorX100(factor);
    final current = activeTheme;
    if (current.scaleFactorX100 == clamped) return;
    _updateThemeOverride(
      nv.RawThemeSnapshot(
        colorScheme: current.colorScheme,
        contrast: current.contrast,
        reducedMotion: current.reducedMotion,
        reducedTransparency: current.reducedTransparency,
        accentRgba: current.accentRgba,
        fontScaleX1000: current.fontScaleX1000,
        scaleFactorX100: clamped,
      ),
    );
  }

  void clearLog() {
    _events.clear();
    _lastError = null;
    notifyListeners();
  }

  void _updateThemeOverride(nv.RawThemeSnapshot next) {
    _provider.setOverrideTheme(next);
    _emitWithSource(SystemEnvEventSource.override, () {
      _host.notifyThemeChanged(snapshot: next, target: surface);
    });
    notifyListeners();
  }

  void _emitWithSource(SystemEnvEventSource source, void Function() action) {
    final previous = _pendingSource;
    _pendingSource = source;
    try {
      action();
    } on Object catch (error) {
      _lastError = '$error';
    } finally {
      _pendingSource = previous;
    }
  }

  int _onThemeEvent(NvSurfaceToken _, nv.RawThemeSnapshot snapshot) {
    final wireBytes = nv.SystemEnvThemeChangedEvent(snapshot: snapshot).encodeWire();
    final decoded = nv.SystemEnvThemeChangedEvent.decodeWire(wireBytes).snapshot;
    _themeEventCount += 1;
    _lastError = null;
    _record(
      kind: SystemEnvEventKind.themeChanged,
      source: _pendingSource,
      summary: SystemEnvCatalog.themeSummary(decoded),
      wireBytesCount: wireBytes.length,
    );
    return ModStatus.ok.code;
  }

  int _onLocaleEvent(NvSurfaceToken _, nv.LocaleSnapshot locale) {
    final wireBytes = nv.SystemEnvLocaleChangedEvent(locale: locale).encodeWire();
    final decoded = nv.SystemEnvLocaleChangedEvent.decodeWire(wireBytes).locale;
    _localeEventCount += 1;
    _lastError = null;
    _record(
      kind: SystemEnvEventKind.localeChanged,
      source: _pendingSource,
      summary: SystemEnvCatalog.localeSummary(decoded),
      wireBytesCount: wireBytes.length,
    );
    return ModStatus.ok.code;
  }

  void _record({
    required SystemEnvEventKind kind,
    required SystemEnvEventSource source,
    required String summary,
    required int wireBytesCount,
  }) {
    _events.insert(
      0,
      SystemEnvEventEntry(
        id: _nextEventId++,
        kind: kind,
        source: source,
        summary: summary,
        wireBytesCount: wireBytesCount,
        retained: true,
      ),
    );
    if (_events.length > maxHistoryCount) {
      _events.removeRange(maxHistoryCount, _events.length);
    }
  }
}
