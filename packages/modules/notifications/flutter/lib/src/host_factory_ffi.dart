/// Native `dart:ffi` convenience factory for [DartNotificationsHost] over [FlutterNotificationsAdapter].
library;

import 'package:flutter/foundation.dart' show TargetPlatform;
import 'package:flutter/services.dart' show EventChannel, MethodChannel;
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';

import 'events.dart';
import 'plugin.dart';

/// Convenience factory creating a [DartNotificationsHost] backed by [FlutterNotificationsAdapter].
DartNotificationsHost createFlutterNotificationsHost({
  MethodChannel channel = const MethodChannel(nvNotificationsFlutterChannelName),
  EventChannel eventChannel = const EventChannel(nvNotificationsFlutterEventsChannelName),
  NotificationsPlatformAdapter fallback = const UnsupportedNotificationsAdapter(),
  TargetPlatform? platformOverride,
  NotificationsAsyncErrorHandler? onAsyncError,
}) =>
    DartNotificationsHost(
      adapter: FlutterNotificationsAdapter(
        channel: channel,
        eventChannel: eventChannel,
        fallback: fallback,
        platformOverride: platformOverride,
        onAsyncError: onAsyncError,
      ),
    );
