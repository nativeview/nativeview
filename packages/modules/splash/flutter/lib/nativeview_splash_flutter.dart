/// NativeView Flutter splash adapter and overlay widget (`NvSplashOverlay`).
///
/// Web-safe (zero `dart:ffi`): exports pure-Dart splash types, policy, validation,
/// [FlutterSplashAdapter], and [NvSplashOverlay]. For native `dart:ffi` registration,
/// import `package:nativeview_splash_flutter/ffi.dart`.
library;

export 'package:nativeview_splash_dart/web.dart';

export 'src/adapter.dart';
export 'src/plugin.dart';
export 'src/widget.dart';
