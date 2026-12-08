/// NativeView Flutter share plugin (`io.github.nativeview.share/host`).
///
/// Web-safe (zero `dart:ffi`): exports pure-Dart share types, validation, policy, and
/// [FlutterShareAdapter]. For native `dart:ffi` Direct-FFI registration, import
/// `package:nativeview_share_flutter/ffi.dart`.
library;

export 'package:nativeview_share_dart/web.dart';

export 'src/plugin.dart';
