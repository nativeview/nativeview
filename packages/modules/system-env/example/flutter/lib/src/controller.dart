/// ChangeNotifier controller wiring [FlutterSystemEnvProvider] and web-safe
/// `nativeview_system_env_dart/web.dart` wire events to live MediaQuery/PlatformDispatcher reads
/// and simulation overrides (zero `dart:ffi`).
library;

import 'dart:async';
import 'dart:collection' show UnmodifiableListView;
import 'dart:typed_data';
import 'dart:ui' show Color, Locale;

import 'package:flutter/foundation.dart' show ChangeNotifier;
import 'package:flutter/widgets.dart' show MediaQueryData;
import 'package:nativeview_host/nativeview_host.dart' as host;
import 'package:nativeview_system_env_dart/web.dart' as nv;

import 'presets.dart';
import 'provider.dart';

/// Retained event type emitted through the generated SystemEnv wire codec.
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

final class _ProviderLocalProvider implements nv.SystemEnvLocalProvider {
  _ProviderLocalProvider(this._provider);
  final FlutterSystemEnvProvider _provider;
  @override
  nv.RawThemeSnapshot getTheme() => _provider.readTheme();
  @override
  nv.LocaleSnapshot getLocale() => _provider.readLocale();
}

final class _ShowcaseEventTransport implements host.NvServiceTransport {
  final _ctrl = StreamController<host.NvRawHostEvent>.broadcast(sync: true);
  int lastWireBytes = 0;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) =>
      throw host.DirectException(host.ModStatus.unsupported.code, 'use in-process client');

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    host.NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<host.NvRawHostEvent> events(int serviceId) => _ctrl.stream;

  void pushTheme(nv.RawThemeSnapshot snapshot) {
    final bytes = nv.SystemEnvThemeChangedEvent(snapshot: snapshot).encodeWire();
    lastWireBytes = bytes.length;
    if (!_ctrl.isClosed) {
      _ctrl.add(
        host.NvRawHostEvent(
          serviceId: nv.SystemEnvDirectConstants.serviceId,
          eventId: nv.SystemEnvDirectConstants.eventThemeChanged,
          flags: host.nvDirectEventFlagRetained,
          payload: bytes,
        ),
      );
    }
  }

  void pushLocale(nv.LocaleSnapshot locale) {
    final bytes = nv.SystemEnvLocaleChangedEvent(locale: locale).encodeWire();
    lastWireBytes = bytes.length;
    if (!_ctrl.isClosed) {
      _ctrl.add(
        host.NvRawHostEvent(
          serviceId: nv.SystemEnvDirectConstants.serviceId,
          eventId: nv.SystemEnvDirectConstants.eventLocaleChanged,
          flags: host.nvDirectEventFlagRetained,
          payload: bytes,
        ),
      );
    }
  }

  void close() {
    if (!_ctrl.isClosed) {
      _ctrl.close();
    }
  }
}

/// Interactive controller dogfooding [nv.SystemEnvClient] for reads and `themeChanged`/`localeChanged` Streams.
final class SystemEnvShowcaseController extends ChangeNotifier {
  SystemEnvShowcaseController({
    FlutterSystemEnvProvider? provider,
    void Function(nv.RawThemeSnapshot snapshot)? onThemeChanged,
    void Function(nv.LocaleSnapshot locale)? onLocaleChanged,
    this.backendSummary = 'SystemEnvClient -> FlutterSystemEnvProvider',
  })  : _provider = provider ?? FlutterSystemEnvProvider(),
        _themeListener = onThemeChanged,
        _localeListener = onLocaleChanged {
    _client = nv.SystemEnvClient.inProcess(_ProviderLocalProvider(_provider), events: _eventTransport);
    _themeSub = _client.themeChanged.listen((ev) {
      _themeEventCount += 1;
      _lastError = null;
      _record(
        kind: SystemEnvEventKind.themeChanged,
        source: _pendingSource,
        summary: SystemEnvCatalog.themeSummary(ev.snapshot),
        wireBytesCount: _eventTransport.lastWireBytes,
      );
      _themeListener?.call(ev.snapshot);
    });
    _localeSub = _client.localeChanged.listen((ev) {
      _localeEventCount += 1;
      _lastError = null;
      _record(
        kind: SystemEnvEventKind.localeChanged,
        source: _pendingSource,
        summary: SystemEnvCatalog.localeSummary(ev.locale),
        wireBytesCount: _eventTransport.lastWireBytes,
      );
      _localeListener?.call(ev.locale);
    });
  }

  static const int maxHistoryCount = 60;

  final FlutterSystemEnvProvider _provider;
  final _ShowcaseEventTransport _eventTransport = _ShowcaseEventTransport();
  late final nv.SystemEnvClient _client;
  late final StreamSubscription<nv.SystemEnvThemeChangedEvent> _themeSub;
  late final StreamSubscription<nv.SystemEnvLocaleChangedEvent> _localeSub;
  final String backendSummary;
  void Function(nv.RawThemeSnapshot snapshot)? _themeListener;
  void Function(nv.LocaleSnapshot locale)? _localeListener;

  bool _hasInitialSync = false;
  bool _disposed = false;
  SystemEnvEventSource _pendingSource = SystemEnvEventSource.liveMediaQuery;
  int _themeEventCount = 0;
  int _localeEventCount = 0;
  int _nextEventId = 1;
  String? _lastError;
  final List<SystemEnvEventEntry> _events = <SystemEnvEventEntry>[];

  FlutterSystemEnvProvider get provider => _provider;
  bool get isDisposed => _disposed;

  nv.RawThemeSnapshot get activeTheme => _client.getTheme();
  nv.LocaleSnapshot get activeLocale => _client.getLocale();
  nv.RawThemeSnapshot get liveTheme => _provider.liveTheme;
  nv.LocaleSnapshot get liveLocale => _provider.liveLocale;

  bool get isThemeOverridden => _provider.isThemeOverridden;
  bool get isLocaleOverridden => _provider.isLocaleOverridden;
  bool get hasAnyOverride => _provider.hasAnyOverride;
  int get themeEventCount => _themeEventCount;
  int get localeEventCount => _localeEventCount;
  String? get lastError => _lastError;
  List<SystemEnvEventEntry> get events => UnmodifiableListView<SystemEnvEventEntry>(_events);

  void _notify() {
    if (!_disposed) {
      notifyListeners();
    }
  }

  /// Updates live snapshots from Flutter [MediaQueryData] and [Locale].
  ///
  /// When called inside `State.didChangeDependencies` or `State.didUpdateWidget`, pass
  /// `notify: false` so the upcoming `build` pass renders the updated state cleanly.
  void syncFromFlutter(
    MediaQueryData media,
    Locale locale, {
    Color? accentColor,
    String? timezone,
    bool forceEmit = false,
    bool notify = true,
  }) {
    if (_disposed) return;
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
        _emitThemeSnapshot(_provider.liveTheme);
      });
    }
    if (emitLocale) {
      _emitWithSource(SystemEnvEventSource.liveMediaQuery, () {
        _emitLocaleSnapshot(_provider.liveLocale);
      });
    }

    if (notify && (emitTheme || emitLocale || themeChanged || localeChanged)) {
      _notify();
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
    if (_disposed) return;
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
      _emitThemeSnapshot(activeTheme);
      _emitLocaleSnapshot(activeLocale);
    });
    _notify();
  }

  void clearOverrides() {
    if (_disposed) return;
    final hadTheme = _provider.isThemeOverridden;
    final hadLocale = _provider.isLocaleOverridden;
    if (!hadTheme && !hadLocale) return;
    _provider.setOverrideTheme(null);
    _provider.setOverrideLocale(null);
    _emitWithSource(SystemEnvEventSource.liveMediaQuery, () {
      if (hadTheme) {
        _emitThemeSnapshot(activeTheme);
      }
      if (hadLocale) {
        _emitLocaleSnapshot(activeLocale);
      }
    });
    _notify();
  }

  void applyThemePreset(ThemePreset preset) {
    if (_disposed) return;
    _provider.setOverrideTheme(preset.snapshot);
    _emitWithSource(SystemEnvEventSource.override, () {
      _emitThemeSnapshot(preset.snapshot);
    });
    _notify();
  }

  void applyLocalePreset(LocalePreset preset) {
    if (_disposed) return;
    final snapshot = preset.toSnapshot();
    _provider.setOverrideLocale(snapshot);
    _emitWithSource(SystemEnvEventSource.override, () {
      _emitLocaleSnapshot(snapshot);
    });
    _notify();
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
    if (_disposed) return;
    _events.clear();
    _lastError = null;
    _notify();
  }

  void _updateThemeOverride(nv.RawThemeSnapshot next) {
    if (_disposed) return;
    _provider.setOverrideTheme(next);
    _emitWithSource(SystemEnvEventSource.override, () {
      _emitThemeSnapshot(next);
    });
    _notify();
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

  void _emitThemeSnapshot(nv.RawThemeSnapshot snapshot) {
    _eventTransport.pushTheme(snapshot);
  }

  void _emitLocaleSnapshot(nv.LocaleSnapshot locale) {
    _eventTransport.pushLocale(locale);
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

  @override
  void dispose() {
    _disposed = true;
    _themeSub.cancel();
    _localeSub.cancel();
    _eventTransport.close();
    _themeListener = null;
    _localeListener = null;
    super.dispose();
  }
}
