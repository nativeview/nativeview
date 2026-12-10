/// Locates `libnv_runtime` and the Gesture Lab app library.
library;

import 'dart:io';

/// `$env`, else `<dir>/lib<stem>.dylib` (`.so`, `.dll`) under the repository's or the example's
/// `target/debug`, relative to [root] (the Flutter package directory).
String showcaseLibrary(String env, String stem, String targetDir, {String root = '.'}) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty) {
    return fromEnv;
  }
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  return File('$root/$targetDir/$name').absolute.path;
}

/// `libnv_runtime` (`cargo build -p nativeview-runtime-cdylib`).
String runtimeLibraryPath({String root = '.'}) =>
    showcaseLibrary('NV_RUNTIME_LIB', 'nv_runtime', '../../../../../target/debug', root: root);

/// The app (`cargo build --manifest-path packages/modules/gestures/example/Cargo.toml --lib`).
String appLibraryPath({String root = '.'}) => showcaseLibrary(
      'NV_GESTURES_SHOWCASE_LIB',
      'nativeview_gestures_showcase',
      '../target/debug',
      root: root,
    );
