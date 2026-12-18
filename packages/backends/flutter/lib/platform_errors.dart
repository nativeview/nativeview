/// Pure-Flutter MethodChannel plugin helpers: error mapping and binding readiness (zero
/// `dart:ffi`, safe on Flutter Web).
library;

import 'package:flutter/services.dart' show MissingPluginException, PlatformException, ServicesBinding;
import 'package:nativeview_host/nativeview_host.dart';

/// Maps a Flutter [PlatformException] (`NV_<status>` or symbolic code) back to [DirectException].
DirectException nvMapPlatformException(PlatformException e) {
  final msg = e.message ?? e.code;
  if (e.code.startsWith('NV_')) {
    final parsed = int.tryParse(e.code.substring(3));
    if (parsed != null) return DirectException(parsed, msg);
  }
  return switch (e.code) {
    'UNAVAILABLE' || 'UNSUPPORTED' => DirectException(ModStatus.unsupported.code, msg),
    'PERMISSION_DENIED' => DirectException(ModStatus.permissionDenied.code, msg),
    'INVALID_ARG' => DirectException(ModStatus.invalidArg.code, msg),
    'NOT_FOUND' => DirectException(ModStatus.notFound.code, msg),
    'CANCELLED' => DirectException(ModStatus.cancelled.code, msg),
    _ => DirectException(ModStatus.ioError.code, msg),
  };
}

/// Maps a Flutter MethodChannel error ([MissingPluginException], [PlatformException], or generic) to [DirectException].
DirectException nvMapChannelError(Object error, {String pluginName = 'NativeView'}) => switch (error) {
      MissingPluginException(:final message) =>
        DirectException(ModStatus.unsupported.code, message ?? '$pluginName Flutter plugin not registered'),
      PlatformException() => nvMapPlatformException(error),
      _ => DirectException(ModStatus.ioError.code, '$error'),
    };

/// `true` once a [ServicesBinding] exists, so a MethodChannel call can reach the platform; pure
/// Dart tests and pre-`runApp` callers get `false` instead of a binding assertion.
bool nvServicesBindingReady() {
  try {
    ServicesBinding.instance;
    return true;
  } on Object catch (_) {
    return false;
  }
}
