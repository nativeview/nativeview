/// NativeView Flutter notifications plugin (`io.github.nativeview.notifications/host`).
///
/// Web-safe (zero `dart:ffi`): exports pure-Dart notification types, validation, policy,
/// and [FlutterNotificationsAdapter]. For native `dart:ffi` Direct-FFI host registration
/// (`createFlutterNotificationsHost`, `DartNotificationsHost`, `NotificationsHostRegistration`),
/// import `package:nativeview_notifications_flutter/ffi.dart`.
library;

export 'package:nativeview_notifications_dart/web.dart';

export 'src/codec.dart';
export 'src/events.dart';
export 'src/plugin.dart';
