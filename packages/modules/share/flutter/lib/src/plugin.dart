/// Flutter [SharePlatformAdapter] bridging `io.github.nativeview.share/host` directly to
/// `NativeViewShareAppleCore` (iOS/macOS) and `NativeShareHost` (Android), with fallback to
/// [UnsupportedShareAdapter] on unsupported platforms or when the native plugin is unavailable.
///
/// Pure Flutter / Dart (zero `dart:ffi` imports), safe on Flutter Web.
library;

import 'dart:async';

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform, kIsWeb;
import 'package:flutter/services.dart';
import 'package:nativeview_flutter/platform_errors.dart' show nvMapPlatformException, nvServicesBindingReady;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_share_dart/web.dart';

/// Default Flutter MethodChannel name for the native share plugin.
const String nvShareFlutterChannelName = 'io.github.nativeview.share/host';

bool _isNativePluginPlatform(TargetPlatform platform) =>
    !kIsWeb &&
    (platform == TargetPlatform.android ||
        platform == TargetPlatform.iOS ||
        platform == TargetPlatform.macOS);

/// Flutter [SharePlatformAdapter] over `MethodChannel('io.github.nativeview.share/host')`.
final class FlutterShareAdapter implements SharePlatformAdapter {
  FlutterShareAdapter({
    MethodChannel channel = const MethodChannel(nvShareFlutterChannelName),
    SharePlatformAdapter fallback = const UnsupportedShareAdapter(),
    TargetPlatform? platformOverride,
  })  : _channel = channel,
        _fallback = fallback,
        _platformOverride = platformOverride;

  final MethodChannel _channel;
  final SharePlatformAdapter _fallback;
  final TargetPlatform? _platformOverride;

  bool _cachedCanShare = false;
  bool _pluginUnavailable = false;

  MethodChannel get channel => _channel;

  static DirectException mapPlatformException(PlatformException e) => nvMapPlatformException(e);

  bool get _isSupportedPlatform => _isNativePluginPlatform(_platformOverride ?? defaultTargetPlatform);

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

  static ShareResult _decodeResult(Object? raw) {
    if (raw is! Map<Object?, Object?>) {
      throw DirectException(ModStatus.codec.code, 'share returned non-map result');
    }
    final rawOutcome = raw['outcome'];
    final rawActivity = raw['activityType'];
    if (rawOutcome is! int) {
      throw DirectException(ModStatus.codec.code, 'share result missing integer outcome');
    }
    final ShareOutcome outcome;
    try {
      outcome = ShareOutcome.fromRaw(rawOutcome);
    } on ArgumentError {
      throw DirectException(ModStatus.codec.code, 'share result returned invalid outcome $rawOutcome');
    }
    if (rawActivity != null && rawActivity is! String) {
      throw DirectException(ModStatus.codec.code, 'share result returned non-string activityType');
    }
    return ShareResult(outcome: outcome, activityType: rawActivity as String?);
  }

  /// Queries OS share availability asynchronously and updates the cached synchronous flag.
  Future<bool> canShareAsync() async {
    final available = await _invokeChannel<bool>(
      () async {
        final raw = await _channel.invokeMethod<bool>('canShare');
        return raw ?? false;
      },
      _fallback.canShareSync,
    );
    _cachedCanShare = available;
    return available;
  }

  /// Hydrates the cached `canShare` state from the OS plugin.
  Future<bool> primeCache() => canShareAsync();

  @override
  bool canShareSync() {
    if (!_canUseChannel) {
      return _fallback.canShareSync();
    }
    unawaited(canShareAsync().then<void>((_) {}, onError: (Object _, StackTrace __) {}));
    return _cachedCanShare;
  }

  @override
  Future<ShareResult> shareAsync(SharePayload payload) async {
    validateSharePayload(payload);
    return _invokeChannel<ShareResult>(
      () async {
        final raw = await _channel.invokeMethod<Object?>(
          'share',
          <String, Object?>{
            'title': payload.title,
            'text': payload.text,
            'url': payload.url,
            'filePaths': payload.filePaths,
            if (payload.attachment case final file?) ...{
              'fileName': file.name,
              'mimeType': file.mimeType,
              'bytes': file.data,
            },
            'subject': payload.subject,
          },
        );
        return _decodeResult(raw);
      },
      () => _fallback.shareAsync(payload),
    );
  }
}

/// Invoked automatically by Flutter's generated plugin registrant before `main()`, so
/// `ShareClient()` works in any fresh Flutter app with zero manual setup.
abstract final class NvShareFlutterPlugin {
  static ShareLocalProvider? _provider;

  static void registerWith() {
    NvServiceRegistry.registerDefaultProviderFactory(
      ShareDirectConstants.serviceId,
      () => _provider ??= FlutterShareAdapter().toLocalProvider(),
    );
  }
}
