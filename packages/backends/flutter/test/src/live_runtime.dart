/// Live `libnve_runtime` + kitchen-sink support shared by the widget tests that drive a real
/// runtime. Libraries: `NVE_RUNTIME_LIB` / `NVE_KITCHEN_SINK_LIB` / `NVE_HOST_FIXTURE_APP_LIB`, else
/// `<repo>/target/debug` (`cargo build -p nve-runtime -p nve-example-kitchen-sink -p nve-host-fixtures`).
library;

import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';

String runtimeLib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty) {
    return fromEnv;
  }
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  final path = '${Directory.current.path}/../../../target/debug/$name';
  if (!File(path).existsSync()) {
    throw StateError('$name not found: set $env or run `cargo build -p nve-runtime -p nve-example-kitchen-sink`');
  }
  return path;
}

/// A controller over the live runtime with the kitchen-sink app attached.
NveCanvasController openKitchenSink() => NveCanvasController.open(
      runtimeLibrary: runtimeLib('NVE_RUNTIME_LIB', 'nve_runtime'),
      app: ffi.DynamicLibrary.open(runtimeLib('NVE_KITCHEN_SINK_LIB', 'nve_example_kitchen_sink')),
    );

const Size liveSurface = Size(390, 600);

Widget liveHost(NveCanvasController c, {bool autofocus = false}) => Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox.fromSize(size: liveSurface, child: NveCanvasView(controller: c, autofocus: autofocus)),
      ),
    );

Future<void> settle(WidgetTester tester, NveCanvasController c) async {
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 16));
  }
  expect(c.lastError, isNull);
}
