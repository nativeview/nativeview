/// Web-safe Flutter [SystemEnvLocalProvider] + [WidgetsBindingObserver] pushing retained
/// `theme_changed` / `locale_changed` events to an attached [NvLocalEventHub].
library;

import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_system_env_dart/web.dart';

const int _nvRetainedEventFlag = 1;

bool _isWidgetsBindingInitialized() {
  try {
    WidgetsBinding.instance;
    return true;
  } on Object catch (_) {
    return false;
  }
}

/// Live Flutter [SystemEnvLocalProvider] and [WidgetsBindingObserver] reading
/// [ui.PlatformDispatcher] traits and emitting retained `theme_changed` / `locale_changed`
/// events into an [NvLocalEventHub].
final class FlutterSystemEnvAdapter
    with WidgetsBindingObserver
    implements SystemEnvLocalProvider, SystemEnvSnapshotProvider {
  FlutterSystemEnvAdapter({
    ui.PlatformDispatcher? dispatcher,
    int accentRgba = defaultSystemAccentRgba,
    bool reducedTransparency = false,
    this.timezoneProvider,
  })  : _dispatcherOverride = dispatcher,
        _accentRgba = accentRgba,
        _reducedTransparency = reducedTransparency;

  final ui.PlatformDispatcher? _dispatcherOverride;
  final String Function()? timezoneProvider;
  final int _accentRgba;
  final bool _reducedTransparency;
  NvLocalEventHub? _hub;
  bool _observing = false;
  RawThemeSnapshot? _lastTheme;
  LocaleSnapshot? _lastLocale;

  ui.PlatformDispatcher? get _liveDispatcher {
    final explicit = _dispatcherOverride;
    if (explicit != null) return explicit;
    if (!_isWidgetsBindingInitialized()) return null;
    return WidgetsBinding.instance.platformDispatcher;
  }

  /// Attaches [hub], seeds retained initial snapshots, and subscribes to [WidgetsBinding].
  void startObservingHub(NvLocalEventHub hub) {
    stopObservingHub();
    _hub = hub;
    final theme = readTheme();
    final locale = readLocale();
    _lastTheme = theme;
    _lastLocale = locale;
    hub.emit(
      SystemEnvDirectConstants.serviceId,
      SystemEnvDirectConstants.eventThemeChanged,
      _nvRetainedEventFlag,
      SystemEnvThemeChangedEvent(snapshot: theme).encodeWire(),
    );
    hub.emit(
      SystemEnvDirectConstants.serviceId,
      SystemEnvDirectConstants.eventLocaleChanged,
      _nvRetainedEventFlag,
      SystemEnvLocaleChangedEvent(locale: locale).encodeWire(),
    );
    if (_isWidgetsBindingInitialized()) {
      WidgetsBinding.instance.addObserver(this);
      _observing = true;
    }
  }

  /// Detaches from [WidgetsBinding] and stops pushing to the attached [NvLocalEventHub].
  void stopObservingHub() {
    if (_observing && _isWidgetsBindingInitialized()) {
      WidgetsBinding.instance.removeObserver(this);
    }
    _observing = false;
    _hub = null;
  }

  @override
  RawThemeSnapshot getTheme() => readTheme();

  @override
  LocaleSnapshot getLocale() => readLocale();

  @override
  RawThemeSnapshot readTheme() {
    final dispatcher = _liveDispatcher;
    if (dispatcher == null) {
      return RawThemeSnapshot(
        colorScheme: RawColorScheme.unspecified,
        contrast: RawContrastLevel.standard,
        reducedMotion: false,
        reducedTransparency: _reducedTransparency,
        accentRgba: _accentRgba,
        fontScaleX1000: 1000,
        scaleFactorX100: 100,
      );
    }
    final features = dispatcher.accessibilityFeatures;
    final view = dispatcher.implicitView ?? (dispatcher.views.isNotEmpty ? dispatcher.views.first : null);
    final dpr = view?.devicePixelRatio ?? 1.0;
    return RawThemeSnapshot(
      colorScheme: dispatcher.platformBrightness == ui.Brightness.dark
          ? RawColorScheme.dark
          : RawColorScheme.light,
      contrast: features.highContrast ? RawContrastLevel.high : RawContrastLevel.standard,
      reducedMotion: features.disableAnimations,
      reducedTransparency: _reducedTransparency,
      accentRgba: _accentRgba,
      fontScaleX1000: clampFontScaleX1000(dispatcher.textScaleFactor),
      scaleFactorX100: clampScaleFactorX100(dpr),
    );
  }

  @override
  LocaleSnapshot readLocale() {
    final dispatcher = _liveDispatcher;
    if (dispatcher == null) {
      return parsePlatformLocale('en-US', timezone: timezoneProvider?.call());
    }
    return parsePlatformLocale(
      dispatcher.locale.toLanguageTag(),
      uses24hClock: dispatcher.alwaysUse24HourFormat,
      timezone: timezoneProvider?.call(),
    );
  }

  void _emitThemeIfChanged() {
    final hub = _hub;
    if (hub == null) return;
    final next = readTheme();
    final prev = _lastTheme;
    if (prev != null && _sameTheme(prev, next)) return;
    _lastTheme = next;
    hub.emit(
      SystemEnvDirectConstants.serviceId,
      SystemEnvDirectConstants.eventThemeChanged,
      _nvRetainedEventFlag,
      SystemEnvThemeChangedEvent(snapshot: next).encodeWire(),
    );
  }

  void _emitLocaleIfChanged() {
    final hub = _hub;
    if (hub == null) return;
    final next = readLocale();
    final prev = _lastLocale;
    if (prev != null && _sameLocale(prev, next)) return;
    _lastLocale = next;
    hub.emit(
      SystemEnvDirectConstants.serviceId,
      SystemEnvDirectConstants.eventLocaleChanged,
      _nvRetainedEventFlag,
      SystemEnvLocaleChangedEvent(locale: next).encodeWire(),
    );
  }

  static bool _sameTheme(RawThemeSnapshot a, RawThemeSnapshot b) =>
      a.colorScheme == b.colorScheme &&
      a.contrast == b.contrast &&
      a.reducedMotion == b.reducedMotion &&
      a.reducedTransparency == b.reducedTransparency &&
      a.accentRgba == b.accentRgba &&
      a.fontScaleX1000 == b.fontScaleX1000 &&
      a.scaleFactorX100 == b.scaleFactorX100;

  static bool _sameLocale(LocaleSnapshot a, LocaleSnapshot b) =>
      a.tag == b.tag &&
      a.language == b.language &&
      a.region == b.region &&
      a.textDirection == b.textDirection &&
      a.uses24hClock == b.uses24hClock &&
      a.timezone == b.timezone;

  @override
  void didChangePlatformBrightness() => _emitThemeIfChanged();

  @override
  void didChangeAccessibilityFeatures() => _emitThemeIfChanged();

  @override
  void didChangeTextScaleFactor() => _emitThemeIfChanged();

  @override
  void didChangeMetrics() => _emitThemeIfChanged();

  @override
  void didChangeLocales(List<ui.Locale>? locales) => _emitLocaleIfChanged();
}
