/// Native `dart:ffi` convenience factory for [DartWebAuthHost] over [FlutterWebAuthAdapter].
library;

import 'package:flutter/foundation.dart' show TargetPlatform;
import 'package:flutter/services.dart' show MethodChannel;
import 'package:nativeview_web_auth_dart/nativeview_web_auth_dart.dart';

import 'plugin.dart';

/// Convenience factory creating a [DartWebAuthHost] backed by [FlutterWebAuthAdapter].
DartWebAuthHost createFlutterWebAuthHost({
  MethodChannel channel = const MethodChannel(nvWebAuthFlutterChannelName),
  WebAuthPlatformAdapter fallback = const UnsupportedWebAuthAdapter(),
  TargetPlatform? platformOverride,
  WebAuthAsyncErrorHandler? onAsyncError,
}) =>
    DartWebAuthHost(
      adapter: FlutterWebAuthAdapter(
        channel: channel,
        fallback: fallback,
        platformOverride: platformOverride,
        onAsyncError: onAsyncError,
      ),
    );
