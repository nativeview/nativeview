/// Flutter [WebAuthPlatformAdapter] bridging `io.github.nativeview.webauth/host` directly to
/// `NativeViewWebAuthAppleCore` (iOS/macOS) and `NativeWebAuthHost` (Android), with fallback to
/// [UnsupportedWebAuthAdapter] on unsupported platforms or when the native plugin is unavailable.
///
/// Pure Flutter / Dart (zero `dart:ffi` imports), safe on Flutter Web.
library;

import 'dart:async';

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform, kIsWeb;
import 'package:flutter/services.dart';
import 'package:nativeview_flutter/platform_errors.dart' show nvMapPlatformException, nvServicesBindingReady;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_web_auth_dart/web.dart';

/// Default Flutter MethodChannel name for the native web-auth plugin.
const String nvWebAuthFlutterChannelName = 'io.github.nativeview.webauth/host';

/// Callback observing asynchronous channel errors dispatched from sync adapter methods.
typedef WebAuthAsyncErrorHandler = void Function(Object error, StackTrace stackTrace);

bool _isNativePluginPlatform(TargetPlatform platform) =>
    !kIsWeb &&
    (platform == TargetPlatform.android ||
        platform == TargetPlatform.iOS ||
        platform == TargetPlatform.macOS);

/// Flutter [WebAuthPlatformAdapter] over `MethodChannel('io.github.nativeview.webauth/host')`.
///
/// Cold-start note: [canAuthenticateSync] cannot synchronously await a Flutter [MethodChannel].
/// Before [primeCache] or [canAuthenticateAsync] completes, [canAuthenticateSync] returns the
/// last cached value (`false` initially) while triggering a background refresh so subsequent
/// sync reads reflect live OS availability. Call [primeCache] (or await [canAuthenticateAsync])
/// during startup when deterministic cold-start availability is required.
final class FlutterWebAuthAdapter implements WebAuthPlatformAdapter {
  FlutterWebAuthAdapter({
    MethodChannel channel = const MethodChannel(nvWebAuthFlutterChannelName),
    WebAuthPlatformAdapter fallback = const UnsupportedWebAuthAdapter(),
    TargetPlatform? platformOverride,
    this.onAsyncError,
  })  : _channel = channel,
        _fallback = fallback,
        _platformOverride = platformOverride;

  final MethodChannel _channel;
  final WebAuthPlatformAdapter _fallback;
  final TargetPlatform? _platformOverride;
  final WebAuthAsyncErrorHandler? onAsyncError;

  bool _cachedCanAuthenticate = false;
  bool _pluginUnavailable = false;
  bool _inFlight = false;

  MethodChannel get channel => _channel;

  static DirectException mapPlatformException(PlatformException e) => nvMapPlatformException(e);

  bool get _isSupportedPlatform =>
      _isNativePluginPlatform(_platformOverride ?? defaultTargetPlatform);

  bool get _canUseChannel =>
      _isSupportedPlatform && !_pluginUnavailable && nvServicesBindingReady();

  Future<T> _invokeChannel<T>(
    Future<T> Function() op,
    FutureOr<T> Function() onUnavailable,
  ) async {
    if (!_isSupportedPlatform || !nvServicesBindingReady()) {
      return await onUnavailable();
    }
    try {
      final value = await op();
      _pluginUnavailable = false;
      return value;
    } on MissingPluginException {
      _pluginUnavailable = true;
      return await onUnavailable();
    } on PlatformException catch (e) {
      throw nvMapPlatformException(e);
    }
  }

  static WebAuthResult _decodeResult(Object? raw) {
    if (raw is! Map<Object?, Object?>) {
      throw DirectException(ModStatus.codec.code, 'authenticate returned non-map result');
    }
    final rawOutcome = raw['outcome'];
    final rawUrl = raw['callbackUrl'];
    if (rawOutcome is! int) {
      throw DirectException(ModStatus.codec.code, 'authenticate missing integer outcome');
    }
    final WebAuthOutcome outcome;
    try {
      outcome = WebAuthOutcome.fromRaw(rawOutcome);
    } on ArgumentError {
      throw DirectException(ModStatus.codec.code, 'authenticate returned invalid outcome $rawOutcome');
    }
    if (rawUrl != null && rawUrl is! String) {
      throw DirectException(ModStatus.codec.code, 'authenticate returned non-string callbackUrl');
    }
    return WebAuthResult(
      outcome: outcome,
      callbackUrl: outcome == WebAuthOutcome.completed ? rawUrl as String? : null,
    );
  }

  /// Primes the synchronous availability cache from the native platform channel.
  Future<bool> primeCache() => canAuthenticateAsync();

  /// Queries OS browser authentication availability asynchronously and updates the sync cache.
  Future<bool> canAuthenticateAsync() async {
    final ok = await _invokeChannel<bool>(
      () async => (await _channel.invokeMethod<bool>('canAuthenticate')) ?? false,
      _fallback.canAuthenticateSync,
    );
    _cachedCanAuthenticate = ok;
    return ok;
  }

  /// Cancels any active session asynchronously over the MethodChannel.
  Future<void> cancelSessionAsync() => _invokeChannel<void>(
        () => _channel.invokeMethod<void>('cancelSession'),
        _fallback.cancelSessionSync,
      );

  @override
  bool canAuthenticateSync() {
    if (!_canUseChannel) {
      return _fallback.canAuthenticateSync();
    }
    unawaited(
      canAuthenticateAsync().then<void>((_) {}, onError: (Object err, StackTrace st) {
        onAsyncError?.call(err, st);
      }),
    );
    return _cachedCanAuthenticate;
  }

  @override
  Future<WebAuthResult> authenticateAsync(WebAuthRequest request) async {
    validateWebAuthRequest(request);
    if (_inFlight) {
      throw DirectException(ModStatus.invalidArg.code, 'another web-auth session is already active');
    }
    _inFlight = true;
    try {
      return await _invokeChannel<WebAuthResult>(
        () async {
          final raw = await _channel.invokeMethod<Object?>('authenticate', <String, Object?>{
            'url': request.url,
            'callbackScheme': request.callbackScheme,
            'ephemeralSession': request.ephemeralSession,
          });
          return _decodeResult(raw);
        },
        () => _fallback.authenticateAsync(request),
      );
    } finally {
      _inFlight = false;
    }
  }

  @override
  void cancelSessionSync() {
    if (!_canUseChannel) {
      _fallback.cancelSessionSync();
      return;
    }
    unawaited(
      cancelSessionAsync().then<void>((_) {}, onError: (Object err, StackTrace st) {
        onAsyncError?.call(err, st);
      }),
    );
  }
}

/// Invoked automatically by Flutter's generated plugin registrant before `main()`, so
/// `WebAuthClient()` works in any fresh Flutter app with zero manual setup.
abstract final class NvWebAuthFlutterPlugin {
  static WebAuthLocalProvider? _provider;

  static void registerWith() {
    NvServiceRegistry.registerDefaultProviderFactory(
      WebAuthDirectConstants.serviceId,
      () => _provider ??= FlutterWebAuthAdapter().toLocalProvider(),
    );
  }
}
