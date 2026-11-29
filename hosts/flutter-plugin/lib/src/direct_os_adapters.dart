/// Thin Flutter SDK adapters for the 6 Direct-FFI OS module leaves (`packages/modules/*/dart`).
///
/// Every capability's pure-Dart validation, ABI marshalling, and cancellation semantics live in
/// `packages/modules/<cap>/dart/`. This file only bridges Flutter's `ServicesBinding`,
/// `HapticFeedback`, `Clipboard`, `MethodChannel`, `WidgetsBindingObserver`, and
/// `PlatformDispatcher` onto those leaf interfaces.
library;

import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/services.dart' as services;
import 'package:flutter/widgets.dart';
import 'package:nve_clipboard_dart/nve_clipboard_dart.dart';
import 'package:nve_filesystem_dart/nve_filesystem_dart.dart';
import 'package:nve_haptics_dart/nve_haptics_dart.dart';
import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';
import 'package:nve_linking_dart/nve_linking_dart.dart';
import 'package:nve_system_env_dart/nve_system_env_dart.dart' as sys_env;

/// Disambiguated alias for `nve_system_env_dart`'s `TextDirection` (avoids colliding with `dart:ui.TextDirection`).
typedef NveSystemTextDirection = sys_env.TextDirection;

/// Signature for observing asynchronous platform-channel errors without leaking unhandled zone exceptions.
typedef DirectAdapterAsyncErrorHandler = void Function(Object error, StackTrace stackTrace);

/// Returns `true` iff Flutter's [services.ServicesBinding] is currently initialized.
bool isFlutterServicesBindingInitialized() {
  try {
    services.ServicesBinding.instance;
    return true;
  } on Object catch (_) {
    return false;
  }
}

/// Returns `true` iff Flutter's [WidgetsBinding] is currently initialized.
bool isFlutterWidgetsBindingInitialized() {
  try {
    WidgetsBinding.instance;
    return true;
  } on Object catch (_) {
    return false;
  }
}

/// Converts a Flutter [ui.Color] into canonical `0xRRGGBBAA` accent format for [sys_env.RawThemeSnapshot].
int accentColorToRgba(ui.Color color) {
  final argb = color.toARGB32();
  return sys_env.packAccentRgba(
    (argb >> 16) & 0xFF,
    (argb >> 8) & 0xFF,
    argb & 0xFF,
    (argb >> 24) & 0xFF,
  );
}

void _trackPending(
  Set<Future<void>> pending,
  Future<void> op,
  DirectAdapterAsyncErrorHandler? onError,
) {
  late final Future<void> tracked;
  tracked = op.then<void>(
    (_) {
      pending.remove(tracked);
    },
    onError: (Object err, StackTrace st) {
      pending.remove(tracked);
      onError?.call(err, st);
    },
  );
  pending.add(tracked);
  unawaited(tracked);
}

Future<void> _drainPending(Set<Future<void>> pending) async {
  while (pending.isNotEmpty) {
    await Future.wait<void>(List<Future<void>>.of(pending));
  }
}

/// Flutter [ClipboardPlatformAdapter] backed by `package:flutter/services.dart` [services.Clipboard].
///
/// - In headless VM environments without [services.ServicesBinding], every operation throws
///   [DirectException] with [ModStatus.unsupported].
/// - `readTextAsync()` invokes `services.Clipboard.getData(Clipboard.kTextPlain)` directly and
///   refreshes the internal sync cache.
/// - `writeTextSync()` / `clearSync()` update the mirror immediately and dispatch
///   `services.Clipboard.setData(...)` over `SystemChannels.platform`.
/// - `readTextSync()` / `hasTextSync()` return the synced mirror once written or primed via
///   [primeCache]; otherwise they honestly throw [ModStatus.unsupported] instead of faking data.
final class FlutterClipboardAdapter implements ClipboardPlatformAdapter {
  FlutterClipboardAdapter({
    this.syncReader,
    this.syncHasText,
    this.onAsyncError,
  });

  /// Optional synchronous OS pasteboard reader override (e.g. FFI pasteboard hook).
  final String? Function()? syncReader;

  /// Optional synchronous OS pasteboard presence check override.
  final bool Function()? syncHasText;

  /// Optional callback invoked if a fire-and-forget `Clipboard.setData` call fails asynchronously.
  final DirectAdapterAsyncErrorHandler? onAsyncError;

  final Set<Future<void>> _pendingWrites = <Future<void>>{};
  String? _cachedText;
  bool _cacheValid = false;
  bool _cleared = false;

  void _requireBinding() {
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Flutter ServicesBinding is not initialized',
      );
    }
  }

  /// Hydrates the synchronous mirror from the OS clipboard via `Clipboard.getData`.
  Future<String?> primeCache() => readTextAsync();

  /// Waits for all in-flight asynchronous `Clipboard.setData` calls to settle (useful in tests).
  Future<void> flushPending() => _drainPending(_pendingWrites);

  @override
  String? readTextSync() {
    final override = syncReader;
    if (override != null) {
      return override();
    }
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Flutter Clipboard.getData is asynchronous; use read_text_async or call primeCache() first',
      );
    }
    return _cachedText;
  }

  @override
  void writeTextSync(String text) {
    _requireBinding();
    _cachedText = text;
    _cacheValid = true;
    _cleared = false;
    _trackPending(
      _pendingWrites,
      services.Clipboard.setData(services.ClipboardData(text: text)),
      onAsyncError,
    );
  }

  @override
  bool hasTextSync() {
    final override = syncHasText;
    if (override != null) {
      return override();
    }
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Flutter Clipboard.hasStrings is asynchronous; use read_text_async or call primeCache() first',
      );
    }
    final value = _cachedText;
    return value != null && value.isNotEmpty;
  }

  @override
  void clearSync() {
    _requireBinding();
    _cachedText = null;
    _cacheValid = true;
    _cleared = true;
    _trackPending(
      _pendingWrites,
      services.Clipboard.setData(const services.ClipboardData(text: '')),
      onAsyncError,
    );
  }

  @override
  Future<String?> readTextAsync() async {
    _requireBinding();
    try {
      final data = await services.Clipboard.getData(services.Clipboard.kTextPlain);
      final raw = data?.text;
      final normalized = (raw == null || (_cleared && raw.isEmpty)) ? null : raw;
      _cachedText = normalized;
      _cacheValid = true;
      if (normalized != null && normalized.isNotEmpty) {
        _cleared = false;
      }
      return normalized;
    } on services.MissingPluginException catch (e) {
      throw DirectException(ModStatus.unsupported.code, e.message ?? 'clipboard channel unsupported');
    } on services.PlatformException catch (e) {
      throw DirectException(ModStatus.ioError.code, e.message ?? e.code);
    }
  }
}

/// Platform-channel [FilePickerDelegate] invoking `MethodChannel('dev.nve.filesystem')`.
///
/// Maps `MissingPluginException` / `UNSUPPORTED` -> [ModStatus.unsupported], `null` / empty /
/// `CANCELLED` -> `null` (translated by [DartFilesystemHost] to [ModStatus.cancelled]), and
/// `PERMISSION_DENIED` -> [ModStatus.permissionDenied]. Never fakes picker success.
final class MethodChannelFilePickerDelegate implements FilePickerDelegate {
  MethodChannelFilePickerDelegate({
    services.MethodChannel? channel,
    this.onAsyncError,
  }) : channel = channel ?? defaultChannel;

  static const services.MethodChannel defaultChannel = services.MethodChannel('dev.nve.filesystem');

  final services.MethodChannel channel;
  final DirectAdapterAsyncErrorHandler? onAsyncError;
  final Set<Future<void>> _pendingCancels = <Future<void>>{};

  /// Waits for all in-flight asynchronous `cancel` notifications to settle.
  Future<void> flushPending() => _drainPending(_pendingCancels);

  static List<Map<String, Object?>> _encodeFilters(List<FileFilter> filters) => <Map<String, Object?>>[
        for (final f in filters)
          <String, Object?>{
            'name': f.name,
            'extensions': f.extensions,
          },
      ];

  static Never _throwPlatformError(services.PlatformException e) {
    final code = e.code.toUpperCase();
    final msg = e.message ?? e.code;
    if (code == 'UNSUPPORTED') {
      throw DirectException(ModStatus.unsupported.code, msg);
    }
    if (code == 'PERMISSION_DENIED') {
      throw DirectException(ModStatus.permissionDenied.code, msg);
    }
    if (code == 'INVALID_ARG') {
      throw DirectException(ModStatus.invalidArg.code, msg);
    }
    if (code == 'NOT_FOUND') {
      throw DirectException(ModStatus.notFound.code, msg);
    }
    throw DirectException(ModStatus.ioError.code, msg);
  }

  @override
  Future<List<String>?> pickFiles(FilePickerOptions options, {int requestId = 0}) async {
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(ModStatus.unsupported.code, 'Flutter ServicesBinding is not initialized');
    }
    try {
      final raw = await channel.invokeListMethod<String>(
        'pickFiles',
        <String, Object?>{
          'requestId': requestId,
          'title': options.title,
          'initialDir': options.initialDir,
          'allowMultiple': options.allowMultiple,
          'pickDirectories': options.pickDirectories,
          'filters': _encodeFilters(options.filters),
        },
      );
      if (raw == null || raw.isEmpty) {
        return null;
      }
      return List<String>.unmodifiable(raw);
    } on services.MissingPluginException catch (e) {
      throw DirectException(ModStatus.unsupported.code, e.message ?? 'file picker plugin not attached');
    } on services.PlatformException catch (e) {
      final code = e.code.toUpperCase();
      if (code == 'CANCELLED' || code == 'CANCELED') {
        return null;
      }
      _throwPlatformError(e);
    }
  }

  @override
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0}) async {
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(ModStatus.unsupported.code, 'Flutter ServicesBinding is not initialized');
    }
    try {
      final raw = await channel.invokeMethod<String>(
        'saveFile',
        <String, Object?>{
          'requestId': requestId,
          'title': options.title,
          'defaultName': options.defaultName,
          'initialDir': options.initialDir,
          'filters': _encodeFilters(options.filters),
        },
      );
      if (raw == null || raw.isEmpty) {
        return null;
      }
      return raw;
    } on services.MissingPluginException catch (e) {
      throw DirectException(ModStatus.unsupported.code, e.message ?? 'save-file picker plugin not attached');
    } on services.PlatformException catch (e) {
      final code = e.code.toUpperCase();
      if (code == 'CANCELLED' || code == 'CANCELED') {
        return null;
      }
      _throwPlatformError(e);
    }
  }

  @override
  void cancel(int requestId) {
    if (requestId == 0 || !isFlutterServicesBindingInitialized()) {
      return;
    }
    _trackPending(
      _pendingCancels,
      channel.invokeMethod<void>('cancel', <String, Object?>{'requestId': requestId}),
      onAsyncError,
    );
  }
}

/// Flutter [HapticsPlatformAdapter] mapping every spec variant onto [services.HapticFeedback].
final class FlutterHapticsAdapter implements HapticsPlatformAdapter {
  FlutterHapticsAdapter({this.onAsyncError});

  final DirectAdapterAsyncErrorHandler? onAsyncError;
  final Set<Future<void>> _pending = <Future<void>>{};

  /// Waits for all dispatched [services.HapticFeedback] futures to settle.
  Future<void> flushPending() => _drainPending(_pending);

  void _requireBinding() {
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Flutter ServicesBinding is not initialized',
      );
    }
  }

  @override
  void impact(ImpactStyle style) {
    _requireBinding();
    final op = switch (style) {
      ImpactStyle.light || ImpactStyle.soft => services.HapticFeedback.lightImpact(),
      ImpactStyle.medium => services.HapticFeedback.mediumImpact(),
      ImpactStyle.heavy || ImpactStyle.rigid => services.HapticFeedback.heavyImpact(),
    };
    _trackPending(_pending, op, onAsyncError);
  }

  @override
  void notification(NotificationHaptic kind) {
    _requireBinding();
    final op = switch (kind) {
      NotificationHaptic.success => services.HapticFeedback.lightImpact(),
      NotificationHaptic.warning => services.HapticFeedback.mediumImpact(),
      NotificationHaptic.error => services.HapticFeedback.vibrate(),
    };
    _trackPending(_pending, op, onAsyncError);
  }

  @override
  void selection() {
    _requireBinding();
    _trackPending(_pending, services.HapticFeedback.selectionClick(), onAsyncError);
  }
}

/// Flutter [LinkingPlatformAdapter] bridging `MethodChannel('dev.nve.linking')`, custom URL
/// launcher hooks, and `WidgetsBindingObserver.didPushRouteInformation` onto [DartLinkingHost].
final class FlutterLinkingAdapter with WidgetsBindingObserver implements LinkingPlatformAdapter {
  FlutterLinkingAdapter({
    services.MethodChannel? channel,
    Set<String>? supportedSchemes,
    this.openUrlHandler,
    this.canOpenUrlHandler,
    this.queryInitialUrlChannel = false,
    this.onAsyncError,
  })  : channel = channel ?? defaultChannel,
        _supportedSchemes = <String>{
          for (final s in supportedSchemes ?? defaultSupportedSchemes) s.toLowerCase(),
        };

  static const services.MethodChannel defaultChannel = services.MethodChannel('dev.nve.linking');

  static const Set<String> defaultSupportedSchemes = <String>{
    'http',
    'https',
    'mailto',
    'tel',
    'sms',
    'geo',
  };

  final services.MethodChannel channel;
  final Set<String> _supportedSchemes;

  /// Optional synchronous launcher hook overriding `MethodChannel('dev.nve.linking').openUrl`.
  final void Function(Uri uri)? openUrlHandler;

  /// Optional synchronous scheme/handler check overriding [supportedSchemes].
  final bool Function(Uri uri)? canOpenUrlHandler;

  /// When `true`, [startListening] also queries `MethodChannel('dev.nve.linking').initialUrl`.
  ///
  /// Defaults to `false` so hosts without a custom native plugin channel rely on Flutter's
  /// synchronous `PlatformDispatcher.defaultRouteName` and never leave pending platform messages
  /// in widget tests. Call [fetchInitialUrl] explicitly when using a native linking channel.
  final bool queryInitialUrlChannel;

  /// Optional callback invoked if an async channel `openUrl` or `initialUrl` call fails.
  final DirectAdapterAsyncErrorHandler? onAsyncError;

  final Set<Future<void>> _pendingOps = <Future<void>>{};
  DartLinkingHost? _host;
  bool _observingWidgets = false;
  bool _channelBound = false;

  /// Lowercase external URL schemes accepted by [canOpenUrl] when [canOpenUrlHandler] is unset.
  Set<String> get supportedSchemes => Set<String>.unmodifiable(_supportedSchemes);

  /// Waits for all in-flight asynchronous channel calls (`openUrl`, `initialUrl`) to settle.
  Future<void> flushPending() => _drainPending(_pendingOps);

  /// Explicitly queries the native `dev.nve.linking` channel for a cold-start `initialUrl` and
  /// latches it onto the attached [DartLinkingHost] if none is set yet.
  Future<String?> fetchInitialUrl() async {
    if (!isFlutterServicesBindingInitialized()) {
      return null;
    }
    try {
      final raw = await channel.invokeMethod<String>('initialUrl');
      final active = _host;
      if (active != null && raw != null && raw.isNotEmpty && active.initialUrl() == null) {
        try {
          active.setInitialUrl(raw);
        } on DirectException catch (_) {}
      }
      return raw;
    } on services.MissingPluginException {
      return null;
    } on services.PlatformException catch (err, st) {
      onAsyncError?.call(err, st);
      return null;
    }
  }

  /// Starts forwarding incoming platform-channel URLs (`onUrlOpened`/`urlReceived`) and
  /// Flutter deep-link route updates (`didPushRouteInformation`) into [host], seeding any
  /// scheme-qualified `PlatformDispatcher.defaultRouteName` synchronously.
  void startListening(DartLinkingHost host) {
    stopListening();
    _host = host;
    if (isFlutterWidgetsBindingInitialized()) {
      if (host.initialUrl() == null) {
        final route = WidgetsBinding.instance.platformDispatcher.defaultRouteName;
        if (route.contains(':')) {
          try {
            host.setInitialUrl(route);
          } on DirectException catch (_) {}
        }
      }
      WidgetsBinding.instance.addObserver(this);
      _observingWidgets = true;
    }
    if (isFlutterServicesBindingInitialized()) {
      channel.setMethodCallHandler(_handleMethodCall);
      _channelBound = true;
      if (queryInitialUrlChannel) {
        _trackPending(_pendingOps, fetchInitialUrl().then((_) {}), onAsyncError);
      }
    }
  }

  /// Stops listening for incoming deep-link channel calls and widget route notifications.
  void stopListening() {
    if (_channelBound && isFlutterServicesBindingInitialized()) {
      channel.setMethodCallHandler(null);
    }
    _channelBound = false;
    if (_observingWidgets && isFlutterWidgetsBindingInitialized()) {
      WidgetsBinding.instance.removeObserver(this);
    }
    _observingWidgets = false;
    _host = null;
  }

  Future<Object?> _handleMethodCall(services.MethodCall call) async {
    final host = _host;
    if (host == null) {
      return null;
    }
    if (call.method == 'onUrlOpened' || call.method == 'urlReceived') {
      final args = call.arguments;
      String? url;
      if (args is String) {
        url = args;
      } else if (args is Map) {
        final raw = args['url'];
        if (raw is String) {
          url = raw;
        }
      }
      if (url != null && url.isNotEmpty) {
        return host.onUrlOpened(url);
      }
      return ModStatus.invalidArg.code;
    }
    return null;
  }

  @override
  Future<bool> didPushRouteInformation(RouteInformation routeInformation) async {
    final host = _host;
    final uri = routeInformation.uri;
    if (host != null && uri.hasScheme) {
      host.onUrlOpened(uri.toString());
    }
    return false;
  }

  @override
  bool canOpenUrl(Uri uri) {
    final override = canOpenUrlHandler;
    if (override != null) {
      return override(uri);
    }
    return _supportedSchemes.contains(uri.scheme.toLowerCase());
  }

  @override
  void openUrl(Uri uri) {
    final override = openUrlHandler;
    if (override != null) {
      override(uri);
      return;
    }
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(ModStatus.unsupported.code, 'Flutter ServicesBinding is not initialized');
    }
    if (!canOpenUrl(uri)) {
      throw DirectException(ModStatus.unsupported.code, 'unsupported URL scheme: ${uri.scheme}');
    }
    _trackPending(
      _pendingOps,
      channel.invokeMethod<bool>('openUrl', <String, Object?>{'url': uri.toString()}).then((_) {}),
      onAsyncError,
    );
  }
}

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
  void setAccentRgba(int rgba, {NveSurfaceToken? target}) {
    if (_accentRgba == rgba) {
      return;
    }
    _accentRgba = rgba;
    _emitThemeIfChanged(target: target);
  }

  /// Updates the reported `reducedTransparency` preference and emits `theme_changed` if changed.
  void setReducedTransparency(bool value, {NveSurfaceToken? target}) {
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

  void _emitThemeIfChanged({NveSurfaceToken? target}) {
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

  void _emitLocaleIfChanged({NveSurfaceToken? target}) {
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
