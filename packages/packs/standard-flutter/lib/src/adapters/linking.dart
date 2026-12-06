/// Thin Flutter [LinkingPlatformAdapter] bridging incoming route/channel deep links and
/// opt-in URL launcher handlers onto [DartLinkingHost].
library;

import 'package:flutter/services.dart' as services;
import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_linking_dart/nativeview_linking_dart.dart';

import 'common.dart';

/// Flutter [LinkingPlatformAdapter] bridging `WidgetsBindingObserver.didPushRouteInformation`,
/// `PlatformDispatcher.defaultRouteName`, inbound `MethodChannel('io.github.nativeview.linking')` notifications,
/// and opt-in external URL launching onto [DartLinkingHost].
///
/// Because `nativeview_flutter` is pure Dart without bundled native platform plugin code, external URL
/// launching (`canOpenUrl` / `openUrl`) honestly returns `false` / [ModStatus.unsupported] by
/// default unless the embedding app explicitly supplies [openUrlHandler] / [canOpenUrlHandler]
/// or sets [enableChannelLauncher] to `true` after registering a native `io.github.nativeview.linking` handler.
final class FlutterLinkingAdapter with WidgetsBindingObserver implements LinkingPlatformAdapter {
  FlutterLinkingAdapter({
    services.MethodChannel? channel,
    Set<String>? supportedSchemes,
    this.openUrlHandler,
    this.canOpenUrlHandler,
    this.enableChannelLauncher = false,
    this.queryLaunchUrlChannel = false,
    this.onAsyncError,
  })  : channel = channel ?? defaultChannel,
        _supportedSchemes = <String>{
          for (final s in supportedSchemes ?? defaultSupportedSchemes) s.toLowerCase(),
        };

  static const services.MethodChannel defaultChannel = services.MethodChannel('io.github.nativeview.linking');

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

  /// Optional synchronous launcher hook overriding `MethodChannel('io.github.nativeview.linking').openUrl`.
  final void Function(Uri uri)? openUrlHandler;

  /// Optional synchronous scheme/handler check overriding [supportedSchemes].
  final bool Function(Uri uri)? canOpenUrlHandler;

  /// When `true`, allows [canOpenUrl] / [openUrl] to dispatch to `MethodChannel('io.github.nativeview.linking')`.
  ///
  /// Defaults to `false` so apps without a native `io.github.nativeview.linking` handler never receive a fake
  /// `Ok(())` when nothing opened.
  final bool enableChannelLauncher;

  /// When `true`, [startListening] also queries `MethodChannel('io.github.nativeview.linking').launchUrl`.
  ///
  /// Defaults to `false` so hosts without a custom native plugin channel rely on Flutter's
  /// synchronous `PlatformDispatcher.defaultRouteName` and never leave pending platform messages
  /// in widget tests. Call [fetchLaunchUrl] explicitly when using a native linking channel.
  final bool queryLaunchUrlChannel;

  /// Optional callback invoked if an async channel `openUrl` or `launchUrl` call fails.
  final DirectAdapterAsyncErrorHandler? onAsyncError;

  final Set<Future<void>> _pendingOps = <Future<void>>{};
  DartLinkingHost? _host;
  bool _observingWidgets = false;
  bool _channelBound = false;

  /// Lowercase external URL schemes accepted by [canOpenUrl] when a launcher is bound and
  /// [canOpenUrlHandler] is unset.
  Set<String> get supportedSchemes => Set<String>.unmodifiable(_supportedSchemes);

  /// Waits for all in-flight asynchronous channel calls (`openUrl`, `launchUrl`) to settle.
  Future<void> flushPending() => drainPendingAdapterOps(_pendingOps);

  /// Explicitly queries the native `io.github.nativeview.linking` channel for the cold-start `launchUrl` and
  /// replays it into the attached [DartLinkingHost] (idempotent while still undrained).
  Future<String?> fetchLaunchUrl() async {
    if (!isFlutterServicesBindingInitialized()) {
      return null;
    }
    try {
      final raw = await channel.invokeMethod<String>('launchUrl');
      if (raw != null) _host?.deliverLaunchUrl(raw);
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
      final route = WidgetsBinding.instance.platformDispatcher.defaultRouteName;
      if (route.contains(':')) host.deliverLaunchUrl(route);
      WidgetsBinding.instance.addObserver(this);
      _observingWidgets = true;
    }
    if (isFlutterServicesBindingInitialized()) {
      channel.setMethodCallHandler(_handleMethodCall);
      _channelBound = true;
      if (queryLaunchUrlChannel) {
        trackPendingAdapterOp(_pendingOps, fetchLaunchUrl().then((_) {}), onAsyncError);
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
    if (!enableChannelLauncher && openUrlHandler == null) {
      return false;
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
    if (!enableChannelLauncher) {
      throw DirectException(
        ModStatus.unsupported.code,
        'no platform URL launcher bound; supply openUrlHandler or set enableChannelLauncher: true with a native io.github.nativeview.linking handler',
      );
    }
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(ModStatus.unsupported.code, 'Flutter ServicesBinding is not initialized');
    }
    if (!canOpenUrl(uri)) {
      throw DirectException(ModStatus.unsupported.code, 'unsupported URL scheme: ${uri.scheme}');
    }
    trackPendingAdapterOp(
      _pendingOps,
      channel.invokeMethod<bool>('openUrl', <String, Object?>{'url': uri.toString()}).then((_) {}),
      onAsyncError,
    );
  }
}
