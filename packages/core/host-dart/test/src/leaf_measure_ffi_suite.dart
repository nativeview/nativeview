// VM-only (imports `dart:ffi`): exercises `RuntimeSession.setLeafMeasurer` / `clearLeafMeasurer`
// against live `libnv_runtime` + `libnativeview_example_kitchen_sink`.
import 'dart:ffi' as ffi;

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

void runLeafMeasureFfi(Check c, RuntimeApi api, String kitchenSinkPath) {
  final session = RuntimeSession(api, width: 900, height: 800, scaleFactor: 1.0);
  try {
    // Key64 with high bit set (`nv.button` = Key64(0xE2F32791, 0xF49B26AF)) verifies 64-bit key marshaling.
    final buttonKey = Key64.of('nv.button');
    c.that(buttonKey.hi >= 0x80000000, 'nv.button Key64 high bit set');
    var measureCalls = 0;
    var textMeasured = false;
    NvLeafTextMeasurer? escapedTextMeasurer;
    session.setLeafMeasurer(buttonKey, (input, textMeasurer) {
      measureCalls++;
      escapedTextMeasurer = textMeasurer;
      if (input.hasVisualChildren) {
        return null;
      }
      final s = textMeasurer('Click', fontSize: 14.0, fontWeight: 600);
      if (s.width > 0 && s.height > 0) {
        textMeasured = true;
      }
      return const NvLeafMeasureSize(123.0, 41.0);
    });

    session.attachAppLibrary(ffi.DynamicLibrary.open(kitchenSinkPath));
    session.tick(0.0);

    // Navigate Kitchen Sink to Forms tab so NativeButton is mounted and measured.
    int? formsNode;
    session.withScene((scene) {
      final text = scene.findTable(TextTable.key);
      for (var i = 1; i < scene.nodeCapacity; i++) {
        if (!scene.isLive(i)) {
          continue;
        }
        final r = scene.rowOf(text, i);
        if (r >= 0 && scene.str(text!, r, TextTable.text) == 'Forms') {
          formsNode = scene.nodeId(i);
          break;
        }
      }
    });
    c.that(formsNode != null, 'Kitchen Sink Forms nav item must exist');
    if (formsNode != null) {
      session.dispatchEvents(<RuntimeEvent>[RuntimeEvent.press(formsNode!, 40, 40)]);
      session.tick(0.0);
    }

    c.that(measureCalls > 0, 'setLeafMeasurer callback must run during Taffy layout');
    c.that(textMeasured, 'measureText trampoline inside leaf measurer must return non-zero dimensions');
    // Escaped textMeasurer invoked after trampoline exit must return zero safely (no UAF).
    c.that(escapedTextMeasurer != null, 'escaped textMeasurer captured');
    if (escapedTextMeasurer != null) {
      final afterExit = escapedTextMeasurer!('stale', fontSize: 14.0);
      c.eq(afterExit.width, 0.0, 'stale textMeasurer width == 0');
      c.eq(afterExit.height, 0.0, 'stale textMeasurer height == 0');
    }

    // Replace with throwing callback: exception must be caught at FFI boundary (never unwind/crash).
    var throwingCalls = 0;
    session.setLeafMeasurer(buttonKey, (input, textMeasurer) {
      throwingCalls++;
      throw StateError('intentional test throw across FFI');
    });
    session.setViewport(901, 800, 1.0);
    session.tick(0.0);
    c.that(throwingCalls > 0, 'throwing leaf measurer invoked and caught cleanly');

    // Clear leaf measurer and re-tick without invoking old callback.
    final beforeClear = throwingCalls;
    session.clearLeafMeasurer(buttonKey);
    session.setViewport(902, 800, 1.0);
    session.tick(0.0);
    c.eq(throwingCalls, beforeClear, 'cleared leaf measurer not invoked');
  } finally {
    session.dispose();
  }
}
