import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';

String? _findRepoDylib(String name) {
  var dir = Directory.current;
  for (var i = 0; i < 6; i++) {
    for (final profile in const <String>['debug', 'release']) {
      final candidate = File('${dir.path}/target/$profile/$name');
      if (candidate.existsSync()) return candidate.path;
    }
    if (dir.parent.path == dir.path) break;
    dir = dir.parent;
  }
  return null;
}

void main() {
  test('tryInstallStandardMotionHook returns null for missing library and installs live libnv_motion', () {
    final ext = Platform.isWindows ? 'dll' : (Platform.isMacOS ? 'dylib' : 'so');
    final prefix = Platform.isWindows ? '' : 'lib';
    final rtPath = _findRepoDylib('${prefix}nv_runtime.$ext');
    final motionPath = _findRepoDylib('${prefix}nv_motion.$ext');
    if (rtPath == null || motionPath == null) {
      fail('Build libnv_runtime and libnv_motion first (expected under target/debug)');
    }
    final controller = NvCanvasController.open(runtimeLibrary: rtPath);
    addTearDown(controller.dispose);

    expect(
      tryInstallStandardMotionHook(controller, libraryPath: '/nonexistent/nv_motion_missing.$ext'),
      isNull,
    );

    final hookId = tryInstallStandardMotionHook(controller, libraryPath: motionPath);
    expect(hookId, isNotNull);
    expect(hookId!, greaterThan(0));
    controller.session.removeTickHook(hookId);
  });
}
