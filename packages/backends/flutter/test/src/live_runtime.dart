/// Live `libnv_runtime` + kitchen-sink support shared by the widget tests that drive a real
/// runtime. Libraries: `NV_RUNTIME_LIB` / `NV_KITCHEN_SINK_LIB` / `NV_HOST_FIXTURE_APP_LIB`, else
/// `<repo>/target/debug` (`cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink -p nativeview-host-fixtures`).
library;

import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

String runtimeLib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty) {
    return fromEnv;
  }
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  final path = '${Directory.current.path}/../../../target/debug/$name';
  if (!File(path).existsSync()) {
    throw StateError('$name not found: set $env or run `cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink`');
  }
  return path;
}

/// A controller over the live runtime with the kitchen-sink app attached.
NvCanvasController openKitchenSink() => NvCanvasController.open(
      runtimeLibrary: runtimeLib('NV_RUNTIME_LIB', 'nv_runtime'),
      app: ffi.DynamicLibrary.open(runtimeLib('NV_KITCHEN_SINK_LIB', 'nativeview_example_kitchen_sink')),
    );

const Size liveSurface = Size(390, 600);

Widget liveHost(NvCanvasController c, {bool autofocus = false}) => Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox.fromSize(size: liveSurface, child: NvCanvasView(controller: c, autofocus: autofocus)),
      ),
    );

/// Removes the canvas and closes [c] before a test ends: the app may still animate, and Flutter
/// accepts no pending timer or frame callback after a test.
Future<void> unmount(WidgetTester tester, NvCanvasController c) async {
  await tester.pumpWidget(const SizedBox());
  c.dispose();
}

Future<void> settle(WidgetTester tester, NvCanvasController c) async {
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 16));
  }
  expect(c.lastError, isNull);
}
