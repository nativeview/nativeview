/// NativeView Flutter web-auth plugin (`io.github.nativeview.webauth/host`).
///
/// Web-safe (zero `dart:ffi`): exports pure-Dart web-auth types, validation, policy, and
/// [FlutterWebAuthAdapter]. For native `dart:ffi` Direct-FFI host registration
/// (`createFlutterWebAuthHost`, `DartWebAuthHost`, `WebAuthHostRegistration`), import
/// `package:nativeview_web_auth_flutter/ffi.dart`.
library;

export 'package:nativeview_web_auth_dart/web.dart';

export 'src/plugin.dart';
