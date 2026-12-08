import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

String? _findLib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty && File(fromEnv).existsSync()) return fromEnv;
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      final path = '${dir.path}/target/debug/$name';
      return File(path).existsSync() ? path : null;
    }
  }
  return null;
}

void main() {
  group('NvLeafMeasureInput (pure Dart)', () {
    test('rowBits and rowStr decode packed words and UTF-8 slab safely', () {
      final slab = Uint8List.fromList(utf8.encode('Hello World'));
      final words = Uint32List.fromList(<int>[0, 5, 6, 5, 0x0000_000A]);
      final input = NvLeafMeasureInput(
        nodeId: 7,
        flags: nvLeafMeasureFontSizeExplicit | nvLeafMeasureFontWeightExplicit,
        fontSize: 16.0,
        fontWeight: 700,
        rowWords: words,
        textSlab: slab,
      );
      final labelSpec = FieldSpec(0, FieldKind.str, shift: 0, bits: 32, opt: OptEncoding.required, valWord: 0xFF, explicitBit: 0xFF, inherits: false);
      final secondSpec = FieldSpec(2, FieldKind.str, shift: 0, bits: 32, opt: OptEncoding.required, valWord: 0xFF, explicitBit: 0xFF, inherits: false);
      final oobStrSpec = FieldSpec(9, FieldKind.str, shift: 0, bits: 32, opt: OptEncoding.required, valWord: 0xFF, explicitBit: 0xFF, inherits: false);
      final bitsSpec = FieldSpec(4, FieldKind.enumeration, shift: 1, bits: 3, opt: OptEncoding.required, valWord: 0xFF, explicitBit: 0xFF, inherits: false);

      expect(input.hasVisualChildren, isFalse);
      expect(input.hasExplicitFontSize, isTrue);
      expect(input.hasExplicitFontWeight, isTrue);
      expect(input.rowStr(labelSpec), 'Hello');
      expect(input.rowStr(secondSpec), 'World');
      expect(input.rowStr(oobStrSpec), '');
      expect(input.rowBits(bitsSpec), 5);
    });

    test('measureFixedBox and measureClampedBox honor visual children, padding/border, known & avail space', () {
      final withKids = NvLeafMeasureInput(flags: nvLeafMeasureHasVisualChildren);
      expect(withKids.measureFixedBox(44.0, 24.0), isNull);
      expect(withKids.measureClampedBox(160.0, 36.0, minWidth: 100.0), isNull);

      final padded = NvLeafMeasureInput(paddingX: 8.0, paddingY: 4.0, borderWidth: 1.0);
      expect(padded.measureFixedBox(44.0, 24.0), const NvLeafMeasureSize(34.0, 18.0));

      final known = NvLeafMeasureInput(knownWidth: 120.0, knownHeight: 40.0);
      expect(known.measureFixedBox(44.0, 24.0), const NvLeafMeasureSize(120.0, 40.0));

      final clampedDef = NvLeafMeasureInput(availWidthKind: nvAvailSpaceDefinite, availWidth: 110.0);
      expect(clampedDef.measureClampedBox(180.0, 36.0, minWidth: 64.0), const NvLeafMeasureSize(110.0, 36.0));

      final clampedMin = NvLeafMeasureInput(availWidthKind: nvAvailSpaceMinContent);
      expect(clampedMin.measureClampedBox(180.0, 36.0, minWidth: 64.0), const NvLeafMeasureSize(64.0, 36.0));

      final clampedMax = NvLeafMeasureInput(availWidthKind: nvAvailSpaceMaxContent);
      expect(clampedMax.measureClampedBox(180.0, 36.0, minWidth: 64.0), const NvLeafMeasureSize(180.0, 36.0));
    });
  });

  group('RuntimeSession.setLeafMeasurer / clearLeafMeasurer FFI round-trip', () {
    test('registers, invokes, replaces, catches exceptions, clears, and disposes cleanly', () {
      final rtPath = _findLib('NV_RUNTIME_LIB', 'nv_runtime');
      final ksPath = _findLib('NV_KITCHEN_SINK_LIB', 'nativeview_example_kitchen_sink');
      if (rtPath == null || ksPath == null) {
        markTestSkipped('libnv_runtime / libnativeview_example_kitchen_sink not built');
        return;
      }

      final api = RuntimeApi.open(rtPath);
      final session = RuntimeSession(api, width: 900, height: 800, scaleFactor: 1.0);
      try {
        // Key64 with high bit set (`nv.button` = Key64(0xE2F32791, 0xF49B26AF)) verifies 64-bit key marshaling.
        final buttonKey = Key64.of('nv.button');
        expect(buttonKey.hi >= 0x80000000, isTrue);
        var measureCalls = 0;
        var textMeasured = false;
        NvLeafTextMeasurer? escapedTextMeasurer;
        session.setLeafMeasurer(buttonKey, (input, textMeasurer) {
          measureCalls++;
          escapedTextMeasurer = textMeasurer;
          if (input.hasVisualChildren) return null;
          final s = textMeasurer('Click', fontSize: 14.0, fontWeight: 600);
          if (s.width > 0 && s.height > 0) textMeasured = true;
          return const NvLeafMeasureSize(123.0, 41.0);
        });

        session.attachAppLibrary(ffi.DynamicLibrary.open(ksPath));
        session.tick(0.0);

        // Navigate Kitchen Sink to Forms tab so NativeButton is mounted and measured.
        int? formsNode;
        session.withScene((scene) {
          final text = scene.findTable(TextTable.key);
          for (var i = 1; i < scene.nodeCapacity; i++) {
            if (!scene.isLive(i)) continue;
            final r = scene.rowOf(text, i);
            if (r >= 0 && scene.str(text!, r, TextTable.text) == 'Forms') {
              formsNode = scene.nodeId(i);
              break;
            }
          }
        });
        expect(formsNode, isNotNull, reason: 'Kitchen Sink Forms nav item must exist');
        session.dispatchEvents(<RuntimeEvent>[RuntimeEvent.press(formsNode!, 40, 40)]);
        session.tick(0.0);

        expect(measureCalls, greaterThan(0), reason: 'setLeafMeasurer callback must run during Taffy layout');
        expect(textMeasured, isTrue, reason: 'measureText trampoline inside leaf measurer must return non-zero dimensions');
        // Escaped textMeasurer invoked after trampoline exit must return zero safely (no UAF).
        expect(escapedTextMeasurer, isNotNull);
        final afterExit = escapedTextMeasurer!('stale', fontSize: 14.0);
        expect(afterExit.width, 0.0);
        expect(afterExit.height, 0.0);

        // Replace with throwing callback: exception must be caught at FFI boundary (never unwind/crash).
        var throwingCalls = 0;
        session.setLeafMeasurer(buttonKey, (input, textMeasurer) {
          throwingCalls++;
          throw StateError('intentional test throw across FFI');
        });
        session.setViewport(901, 800, 1.0);
        session.tick(0.0);
        expect(throwingCalls, greaterThan(0));

        // Clear leaf measurer and re-tick without invoking old callback.
        final beforeClear = throwingCalls;
        session.clearLeafMeasurer(buttonKey);
        session.setViewport(902, 800, 1.0);
        session.tick(0.0);
        expect(throwingCalls, beforeClear);
      } finally {
        session.dispose();
      }
    });
  });
}
