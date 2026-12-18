/// NativeView Flutter system environment plugin (`nativeview_system_env_flutter`).
///
/// Web-safe (zero `dart:ffi`): exports pure-Dart system-env types, [FlutterSystemEnvAdapter],
/// and [NvSystemEnvFlutterPlugin] (invoked automatically by Flutter before `main()`).
library;

export 'package:nativeview_system_env_dart/web.dart';

export 'src/observer.dart';
export 'src/plugin.dart';
