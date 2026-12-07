/// Standard Flutter pack declarative motion hook wiring: probes `libnv_motion`'s
/// `nv_motion_install_declarative_hook` C-ABI symbol over `RuntimeSession.installTickHookPlugin`.
library;

import 'dart:ffi' as ffi;
import 'dart:io' show Platform;

import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Exported C-ABI installer symbol of `libnv_motion`.
const String kNvMotionInstallSymbol = 'nv_motion_install_declarative_hook';

/// Attempts to install `libnv_motion`'s declarative tick hook on [controller].
///
/// Probes [library] if provided, else [libraryPath], else the current process image, else the
/// platform default `libnv_motion` shared library name. Returns the installed hook id, or `null`
/// when `libnv_motion` is not present in the process/environment.
int? tryInstallStandardMotionHook(
  NvCanvasController controller, {
  ffi.DynamicLibrary? library,
  String? libraryPath,
}) {
  if (controller.isDisposed) return null;
  if (library != null) {
    return _tryInstallFrom(controller, library);
  }
  if (libraryPath != null && libraryPath.isNotEmpty) {
    final loaded = _tryOpen(libraryPath);
    return loaded == null ? null : _tryInstallFrom(controller, loaded);
  }
  final fromProcess = _tryInstallFrom(controller, ffi.DynamicLibrary.process());
  if (fromProcess != null) return fromProcess;
  final defaultName = Platform.isWindows
      ? 'nv_motion.dll'
      : (Platform.isMacOS || Platform.isIOS ? 'libnv_motion.dylib' : 'libnv_motion.so');
  final loaded = _tryOpen(defaultName);
  return loaded == null ? null : _tryInstallFrom(controller, loaded);
}

ffi.DynamicLibrary? _tryOpen(String path) {
  try {
    return ffi.DynamicLibrary.open(path);
  } on ArgumentError {
    return null;
  }
}

int? _tryInstallFrom(NvCanvasController controller, ffi.DynamicLibrary library) {
  if (!library.providesSymbol(kNvMotionInstallSymbol)) return null;
  return controller.session.installTickHookPlugin(library, symbol: kNvMotionInstallSymbol);
}
