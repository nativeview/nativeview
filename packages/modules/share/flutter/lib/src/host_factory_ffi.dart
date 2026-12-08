/// Native `dart:ffi` convenience factory for [DartShareHost] over [FlutterShareAdapter].
library;

import 'package:flutter/foundation.dart' show TargetPlatform;
import 'package:flutter/services.dart' show MethodChannel;
import 'package:nativeview_share_dart/nativeview_share_dart.dart';

import 'plugin.dart';

/// Convenience factory creating a [DartShareHost] backed by [FlutterShareAdapter].
DartShareHost createFlutterShareHost({
  MethodChannel channel = const MethodChannel(nvShareFlutterChannelName),
  SharePlatformAdapter fallback = const UnsupportedShareAdapter(),
  TargetPlatform? platformOverride,
}) =>
    DartShareHost(
      adapter: FlutterShareAdapter(
        channel: channel,
        fallback: fallback,
        platformOverride: platformOverride,
      ),
    );
