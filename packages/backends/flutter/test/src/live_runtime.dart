/// Live `libnv_runtime` + kitchen-sink support shared by the widget tests that drive a real
/// runtime. Libraries: `NV_RUNTIME_LIB` / `NV_KITCHEN_SINK_LIB` / `NV_HOST_FIXTURE_APP_LIB`, else
/// `<repo>/target/debug` (`cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink -p nativeview-host-fixtures`).
library;

import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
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
    throw StateError('$name not found: set $env or run `cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink -p nativeview-host-fixtures`');
  }
  return path;
}

/// A controller over the live runtime with the kitchen-sink app attached.
NvCanvasController openKitchenSink() => NvCanvasController.open(
      runtimeLibrary: runtimeLib('NV_RUNTIME_LIB', 'nv_runtime'),
      app: ffi.DynamicLibrary.open(runtimeLib('NV_KITCHEN_SINK_LIB', 'nativeview_example_kitchen_sink')),
    );

const Size liveSurface = Size(390, 600);

Widget liveHost(NvCanvasController c, {bool autofocus = false, Size size = liveSurface, GlobalKey? boundary}) {
  final view = SizedBox.fromSize(size: size, child: NvCanvasView(controller: c, autofocus: autofocus));
  return Directionality(
    textDirection: TextDirection.ltr,
    child: Align(
      alignment: Alignment.topLeft,
      child: boundary == null ? view : RepaintBoundary(key: boundary, child: view),
    ),
  );
}

/// Release the app's scheduled frames and one-shot timers before Flutter checks for leaks.
/// A package-level tearDown runs after those checks.
void testKitchenSink(String description, Future<void> Function(WidgetTester, NvCanvasController) body) {
  testWidgets(description, (tester) async {
    final c = openKitchenSink();
    try {
      await body(tester, c);
    } finally {
      try {
        await tester.pumpWidget(const SizedBox());
      } finally {
        if (!c.isDisposed) c.dispose();
      }
    }
  });
}

/// Mount an actual-size desktop card, including a boundary for optional raster captures.
Future<GlobalKey> mountGallery(WidgetTester tester, NvCanvasController c, Size size,
    {required String section, bool autofocus = false}) async {
  final key = GlobalKey();
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(liveHost(c, size: size, boundary: key, autofocus: autofocus));
  await settle(tester, c);
  if (section == 'overview') {
    // Overview is the initial section. Navigate away first to exercise a real remount.
    expect(c.setProps({'section': 'motion'}), isTrue);
    await settle(tester, c);
  }
  expect(c.setProps({'section': section}), isTrue);
  await settle(tester, c, frames: 30);
  expect(c.setProps({'section': section}), isFalse, reason: 'the active section is unchanged');
  return key;
}

/// Find the render-object element itself, even when the view adds platform wrappers.
final canvasSurface = find.byElementPredicate(
  (element) => element is RenderObjectElement && element.renderObject is RenderNvCanvas,
  description: 'NativeView canvas surface',
);

int slotByTestId(NvSceneTree t, String testId) {
  final table = t.s.findTable(DebugIdTable.key);
  for (var i = 1; i < t.s.nodeCapacity; i++) {
    if (!t.s.isLive(i)) continue;
    final r = t.s.rowOf(table, i);
    if (r >= 0 && t.s.str(table!, r, DebugIdTable.testId) == testId) return i;
  }
  return 0;
}

int liveSlot(NvSceneTree t, String testId) {
  final slot = slotByTestId(t, testId);
  expect(slot, isNot(0), reason: '$testId must be mounted');
  return slot;
}

int liveNode(NvCanvasController c, String testId) => c.withTree((t) => t.s.nodeId(liveSlot(t, testId)));

String liveText(NvCanvasController c, String testId) => c.withTree((t) {
      final slot = liveSlot(t, testId);
      final table = t.s.findTable(TextTable.key);
      final row = t.s.rowOf(table, slot);
      expect(row, greaterThanOrEqualTo(0), reason: '$testId must have text');
      return t.s.str(table!, row, TextTable.text);
    });

/// Native timers and the runtime wake callback run outside the widget test's fake clock.
/// Stop at the requested native animation sample or as soon as [until] holds.
Future<void> pumpNative(WidgetTester tester, NvCanvasController c,
    {required int ms, bool Function()? until, int stepMs = 30}) async {
  final delay = Duration(milliseconds: stepMs);
  for (var elapsed = 0; elapsed < ms && !(until?.call() ?? false); elapsed += stepMs) {
    await tester.runAsync(() => Future<void>.delayed(delay));
    await tester.pump(const Duration(milliseconds: 16));
    expect(c.lastError, isNull);
  }
  if (until != null) expect(until(), isTrue, reason: 'the native animation did not settle');
}

Future<void> pressLive(WidgetTester tester, NvCanvasController c, String testId, {int frames = 6}) async {
  final timestamp = tester.binding.currentSystemFrameTimeStamp.inMicroseconds;
  c.dispatch([RuntimeEvent.press(liveNode(c, testId), 1, 1, timestampUs: timestamp)]);
  await settle(tester, c, frames: frames);
}

/// The main scroll view may have earlier cards taller than the viewport.
Future<Rect> revealInGallery(WidgetTester tester, NvCanvasController c, String testId) async {
  final scroller = liveNode(c, 'ks-main-scroll');
  Rect viewport() => c.withTree((t) => t.visualRect(t.s.indexOf(scroller)));
  Rect target() => c.withTree((t) => t.visualRect(liveSlot(t, testId)));
  final view = viewport();
  final rect = target();
  if (!view.contains(rect.center)) {
    final dy = rect.center.dy - view.center.dy;
    expect(c.dispatchWheel(scroller, Offset(0, dy)), isTrue);
    await settle(tester, c);
  }
  final visible = target();
  expect(visible.isEmpty, isFalse, reason: '$testId must have a layout box');
  expect(viewport().contains(visible.center), isTrue, reason: '$testId at $visible outside ${viewport()}');
  return visible;
}

Future<void> captureLive(WidgetTester tester, GlobalKey key, String name, {String? path}) async {
  final dir = Platform.environment['NV_SHOTS_DIR'];
  final output = path ?? (dir == null || dir.isEmpty ? null : '$dir/$name.png');
  if (output == null || output.isEmpty) return;
  await tester.runAsync(() async {
    final boundary = key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
    final image = await boundary.toImage();
    try {
      final png = await image.toByteData(format: ui.ImageByteFormat.png);
      final file = File(output);
      file.parent.createSync(recursive: true);
      file.writeAsBytesSync(png!.buffer.asUint8List(png.offsetInBytes, png.lengthInBytes));
    } finally {
      image.dispose();
    }
  });
}

Future<void> settle(WidgetTester tester, NvCanvasController c, {int frames = 6}) async {
  for (var i = 0; i < frames; i++) {
    await tester.pump(const Duration(milliseconds: 16));
  }
  expect(c.lastError, isNull);
}
