// Live `libnv_runtime` + Kitchen Sink "Image Framing" card through `NvCanvasView` with
// `NvImageTablePainter`: sprite-sheet frames, a cropped avatar, positions and a view box wider than
// the image are painted by `NvImageTablePainter` from the shared placement. `NV_SHOTS_DIR` saves
// PNGs of the card before and after stepping the sprite frame.
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';

String _lib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty) return fromEnv;
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  final path = '${Directory.current.path}/../../../../target/debug/$name';
  if (!File(path).existsSync()) {
    throw StateError('$name not found: set $env or run `cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink`');
  }
  return path;
}

int _slot(NvSceneTree t, String testId) {
  final table = t.s.findTable(DebugIdTable.key);
  for (var i = 1; i < t.s.nodeCapacity; i++) {
    final r = t.s.rowOf(table, i);
    if (r >= 0 && t.s.str(table!, r, DebugIdTable.testId) == testId) return i;
  }
  return 0;
}

int _byTestId(NvCanvasController c, String testId) => c.withTree((t) {
      final slot = _slot(t, testId);
      return slot == 0 ? 0 : t.s.nodeId(slot);
    });

/// The `nv.image` row's framing of `testId`, as published by the runtime.
NvFraming _framing(NvCanvasController c, String testId) => c.withTree((t) {
      final idx = _slot(t, testId);
      expect(idx, isNot(0), reason: '$testId must be mounted');
      final table = t.s.findTable(ImageTable.key)!;
      return readImageFraming(table, t.s.rowOf(table, idx));
    });

Future<void> _frames(WidgetTester tester, NvCanvasController c, int n) async {
  for (var i = 0; i < n; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 5)));
    await tester.pump(const Duration(milliseconds: 16));
  }
  expect(c.lastError, isNull);
}

Future<void> _shot(WidgetTester tester, GlobalKey key, String name) async {
  final dir = Platform.environment['NV_SHOTS_DIR'];
  if (dir == null || dir.isEmpty) return;
  await tester.runAsync(() async {
    final boundary = key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
    final image = await boundary.toImage();
    final png = await image.toByteData(format: ui.ImageByteFormat.png);
    File('$dir/$name.png').writeAsBytesSync(png!.buffer.asUint8List());
  });
}

void main() {
  testWidgets('Kitchen Sink image framing card paints view boxes and positions on libnv_runtime', (tester) async {
    final c = NvCanvasController.open(
      runtimeLibrary: _lib('NV_RUNTIME_LIB', 'nv_runtime'),
      app: ffi.DynamicLibrary.open(_lib('NV_KITCHEN_SINK_LIB', 'nativeview_example_kitchen_sink')),
    );
    final painters = <NvTablePainter>[NvImageTablePainter()];
    final key = GlobalKey();
    tester.view.physicalSize = const Size(1200, 3000);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: RepaintBoundary(
          key: key,
          child: SizedBox(width: 1200, height: 3000, child: NvCanvasView(controller: c, tablePainters: painters)),
        ),
      ),
    ));
    await _frames(tester, c, 6);
    expect(c.setProps({'section': 'vector'}), isTrue);
    await _frames(tester, c, 40);

    expect(_framing(c, 'ks-framing-sheet').isPlain, isTrue);
    expect(_framing(c, 'ks-framing-sprite').viewBox, const NvViewBox(0.25, 0.5, 0.25, 0.5), reason: 'frame 6 of 4x2');
    expect(_framing(c, 'ks-framing-pos-right').position, const NvObjectPosition(1, 0.5));
    expect(_framing(c, 'ks-framing-past').viewBox, const NvViewBox(-0.25, 0, 1.5, 1));
    await _shot(tester, key, 'flutter-image-framing');

    final next = _byTestId(c, 'ks-framing-next');
    expect(next, isNot(0));
    c.dispatch([RuntimeEvent.press(next, 1.0, 1.0, timestampUs: 1_000_000)]);
    await _frames(tester, c, 10);
    expect(_framing(c, 'ks-framing-sprite').viewBox, const NvViewBox(0.5, 0.5, 0.25, 0.5), reason: 'frame 7');
    await _shot(tester, key, 'flutter-image-framing-next');

    await tester.pumpWidget(const SizedBox());
    c.dispose();
    // The transport closes its callables one turn of the event loop later.
    await tester.pump(Duration.zero);
  });
}
