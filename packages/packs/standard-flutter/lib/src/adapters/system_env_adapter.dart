/// Live Flutter [sys_env.SystemEnvSnapshotProvider] & [WidgetsBindingObserver].
library;

import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nv_host_ffi.dart';
import 'package:nativeview_system_env_dart/nativeview_system_env_dart.dart' as sys_env;

import 'common.dart';

/// Live Flutter [sys_env.SystemEnvSnapshotProvider] + [WidgetsBindingObserver] reading
/// [ui.PlatformDispatcher] traits and pushing retained `theme_changed` / `locale_changed`
/// events into `DirectEventHub` whenever brightness, accessibility, text scale, DPR, or locale
/// change.
final class FlutterSystemEnvObserver
    with WidgetsBindingObserver
    implements sys_env.SystemEnvSnapshotProvider {
  FlutterSystemEnvObserver({
    ui.PlatformDispatcher? dispatcher,
    int accentRgba = sys_env.defaultSystemAccentRgba,
    bool reducedTransparency = false,
    this.timezoneProvider,
  })  : _dispatcherOverride = dispatcher,
        _accentRgba = accentRgba,
        _reducedTransparency = reducedTransparency;

  final ui.PlatformDispatcher? _dispatcherOverride;
  final String Function()? timezoneProvider;
  int _accentRgba;
  bool _reducedTransparency;
  sys_env.DartSystemEnvHost? _host;
  bool _observing = false;
  sys_env.RawThemeSnapshot? _lastTheme;
  sys_env.LocaleSnapshot? _lastLocale;

  /// Current packed `0xRRGGBBAA` accent color reported in [readTheme].
  int get accentRgba => _accentRgba;

  /// Updates the reported accent color and emits a retained `theme_changed` snapshot if observing.
  void setAccentRgba(int rgba, {NvSurfaceToken? target}) {
    if (_accentRgba == rgba) {
      return;
    }
    _accentRgba = rgba;
    _emitThemeIfChanged(target: target);
  }

  /// Updates the reported `reducedTransparency` preference and emits `theme_changed` if changed.
  void setReducedTransparency(bool value, {NvSurfaceToken? target}) {
    if (_reducedTransparency == value) {
      return;
    }
    _reducedTransparency = value;
    _emitThemeIfChanged(target: target);
  }

  ui.PlatformDispatcher? get _liveDispatcher {
    final explicit = _dispatcherOverride;
    if (explicit != null) {
      return explicit;
    }
    if (!isFlutterWidgetsBindingInitialized()) {
      return null;
    }
    return WidgetsBinding.instance.platformDispatcher;
  }

  /// Registers this observer with [WidgetsBinding] so live OS trait changes push directly into [host].
  void startObserving(sys_env.DartSystemEnvHost host) {
    stopObserving();
    _host = host;
    _lastTheme = readTheme();
    _lastLocale = readLocale();
    if (isFlutterWidgetsBindingInitialized()) {
      WidgetsBinding.instance.addObserver(this);
      _observing = true;
    }
  }

  /// Unregisters this observer from [WidgetsBinding] and detaches the target host.
  void stopObserving() {
    if (_observing && isFlutterWidgetsBindingInitialized()) {
      WidgetsBinding.instance.removeObserver(this);
    }
    _observing = false;
    _host = null;
  }

  @override
  sys_env.RawThemeSnapshot readTheme() {
    final dispatcher = _liveDispatcher;
    if (dispatcher == null) {
      return sys_env.PlatformSystemEnvProvider(
        accentRgba: _accentRgba,
        reducedTransparency: _reducedTransparency,
      ).readTheme();
    }
    final features = dispatcher.accessibilityFeatures;
    final view = dispatcher.implicitView ?? (dispatcher.views.isNotEmpty ? dispatcher.views.first : null);
    final dpr = view?.devicePixelRatio ?? 1.0;
    return sys_env.RawThemeSnapshot(
      colorScheme: dispatcher.platformBrightness == ui.Brightness.dark
          ? sys_env.RawColorScheme.dark
          : sys_env.RawColorScheme.light,
      contrast: features.highContrast ? sys_env.RawContrastLevel.high : sys_env.RawContrastLevel.standard,
      reducedMotion: features.disableAnimations,
      reducedTransparency: _reducedTransparency,
      accentRgba: _accentRgba,
      fontScaleX1000: sys_env.clampFontScaleX1000(dispatcher.textScaleFactor),
      scaleFactorX100: sys_env.clampScaleFactorX100(dpr),
    );
  }

  @override
  sys_env.LocaleSnapshot readLocale() {
    final dispatcher = _liveDispatcher;
    if (dispatcher == null) {
      return const sys_env.PlatformSystemEnvProvider().readLocale();
    }
    return sys_env.parsePlatformLocale(
      dispatcher.locale.toLanguageTag(),
      uses24hClock: dispatcher.alwaysUse24HourFormat,
      timezone: timezoneProvider?.call(),
    );
  }

  void _emitThemeIfChanged({NvSurfaceToken? target}) {
    final host = _host;
    if (host == null) {
      return;
    }
    final next = readTheme();
    final prev = _lastTheme;
    if (prev != null && _sameTheme(prev, next)) {
      return;
    }
    _lastTheme = next;
    host.notifyThemeChanged(snapshot: next, target: target);
  }

  void _emitLocaleIfChanged({NvSurfaceToken? target}) {
    final host = _host;
    if (host == null) {
      return;
    }
    final next = readLocale();
    final prev = _lastLocale;
    if (prev != null && _sameLocale(prev, next)) {
      return;
    }
    _lastLocale = next;
    host.notifyLocaleChanged(locale: next, target: target);
  }

  static bool _sameTheme(sys_env.RawThemeSnapshot a, sys_env.RawThemeSnapshot b) =>
      a.colorScheme == b.colorScheme &&
      a.contrast == b.contrast &&
      a.reducedMotion == b.reducedMotion &&
      a.reducedTransparency == b.reducedTransparency &&
      a.accentRgba == b.accentRgba &&
      a.fontScaleX1000 == b.fontScaleX1000 &&
      a.scaleFactorX100 == b.scaleFactorX100;

  static bool _sameLocale(sys_env.LocaleSnapshot a, sys_env.LocaleSnapshot b) =>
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
