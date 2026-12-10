// VM-only (imports `dart:ffi`): exercises `RuntimeSession.setParagraphMeasurer` against live
// `libnv_runtime` + `libnativeview_example_kitchen_sink`.
import 'dart:ffi' as ffi;

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

int _textNode(SceneReader scene, String label) {
  final text = scene.findTable(TextTable.key);
  for (var i = 1; i < scene.nodeCapacity; i++) {
    final r = scene.rowOf(text, i);
    if (r >= 0 && scene.isLive(i) && scene.str(text!, r, TextTable.text) == label) return i;
  }
  return 0;
}

void runParagraphMeasureFfi(Check c, RuntimeApi api, String kitchenSinkPath) {
  final session = RuntimeSession(api, width: 900, height: 800, scaleFactor: 1.0);
  try {
    c.throwsA<ArgumentError>(
        () => session.setParagraphMeasurer(null, hitTest: (_, __, ___, ____) => 0), 'hitTest without measure');

    // 10 pt per UTF-16 unit, 20 pt per line: every laid-out text box reports exactly these sizes.
    var calls = 0;
    var runsCoverText = true;
    var sawConstrained = false;
    String? titleText;
    session.setParagraphMeasurer((p, maxWidth) {
      calls++;
      final whole = decodeUtf8PreserveBom(p.text);
      final joined = p.runs.map(p.runText).join();
      if (joined != whole) runsCoverText = false;
      if (p.runs.any((r) => !(r.fontSize > 0))) runsCoverText = false;
      if (maxWidth.isFinite) sawConstrained = true;
      if (whole == 'NV Kitchen Sink') titleText = whole;
      final width = whole.length * 10.0;
      final lines = maxWidth.isFinite && maxWidth > 0 ? (width / maxWidth).ceil().clamp(1, 1 << 20) : 1;
      return NvLeafMeasureSize(maxWidth.isFinite ? width.clamp(0.0, maxWidth) : width, lines * 20.0);
    });
    session.attachAppLibrary(ffi.DynamicLibrary.open(kitchenSinkPath));
    session.tick(0.0);

    c.that(calls > 0, 'paragraph measurer runs during layout');
    c.that(runsCoverText, 'runs tile the paragraph text and carry resolved font sizes');
    c.that(sawConstrained, 'wrapping paragraphs are measured against a finite max width');
    c.eq(titleText, 'NV Kitchen Sink', 'title "NV Kitchen Sink" measured');
    session.withScene((scene) {
      final title = _textNode(scene, 'NV Kitchen Sink');
      c.that(title > 0, 'title text node exists');
      if (title > 0) {
        // The flex row may stretch the box wider, never narrower than the measured line.
        c.that(scene.width(title) >= 150.0, 'title box holds the host-measured line (${scene.width(title)})');
        c.eq(scene.height(title), 20.0, 'title box height comes from the host measurer');
      }
    });

    // A throwing measurer is contained at the FFI boundary and reports an empty box.
    var throwing = 0;
    session.setParagraphMeasurer((p, maxWidth) {
      throwing++;
      throw StateError('intentional test throw across FFI');
    });
    session.setViewport(901, 800, 1.0);
    session.tick(0.0);
    c.that(throwing > 0, 'throwing paragraph measurer invoked and caught');
    session.withScene((scene) {
      final title = _textNode(scene, 'NV Kitchen Sink');
      c.that(title > 0 && scene.height(title) == 0.0, 'throwing measurer yields an empty text box');
    });

    // `null` restores the built-in measurer; the replaced callbacks never run again.
    final before = throwing;
    session.setParagraphMeasurer(null);
    session.setViewport(902, 800, 1.0);
    session.tick(0.0);
    c.eq(throwing, before, 'cleared paragraph measurer not invoked');
    session.withScene((scene) {
      final title = _textNode(scene, 'NV Kitchen Sink');
      c.that(title > 0 && scene.height(title) > 0 && scene.height(title) != 20.0, 'built-in measurer restored (${scene.height(title)})');
    });
  } finally {
    session.dispose();
  }
}
