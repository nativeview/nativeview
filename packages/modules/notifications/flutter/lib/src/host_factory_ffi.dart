/// Native `dart:ffi` convenience factory for [DartNotificationsHost] over [FlutterNotificationsAdapter].
library;

import 'package:flutter/foundation.dart' show TargetPlatform;
import 'package:flutter/services.dart' show MethodChannel;
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';

import 'plugin.dart';

/// Convenience factory creating a [DartNotificationsHost] backed by [FlutterNotificationsAdapter].
DartNotificationsHost createFlutterNotificationsHost({
  MethodChannel channel = const MethodChannel(nvNotificationsFlutterChannelName),
  NotificationsPlatformAdapter fallback = const UnsupportedNotificationsAdapter(),
  TargetPlatform? platformOverride,
  NotificationsAsyncErrorHandler? onAsyncError,
}) =>
    DartNotificationsHost(
      adapter: FlutterNotificationsAdapter(
        channel: channel,
        fallback: fallback,
        platformOverride: platformOverride,
        onAsyncError: onAsyncError,
      ),
    );
