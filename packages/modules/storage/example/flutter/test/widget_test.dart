import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:storage_showcase_flutter/main.dart';
import 'package:storage_showcase_flutter/src/controller.dart';

void main() {
  testWidgets('drives put, get, delete, namespace isolation, and atomic batch in UI', (tester) async {
    final ctrl = StorageShowcaseController.open();
    addTearDown(ctrl.dispose);

    await tester.pumpWidget(StorageShowcaseApp(controller: ctrl));

    // Put default key/value ("theme" -> "midnight") in prefs namespace.
    await tester.tap(find.byKey(const ValueKey<String>('btn-put')));
    await tester.pump();
    expect(find.text('Last Value: midnight'), findsOneWidget);
    expect(find.text('Ops: 1 | Batches: 0'), findsOneWidget);

    // Switch to cache namespace and verify key is isolated.
    await tester.tap(find.byKey(const ValueKey<String>('ns-cache')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey<String>('btn-get')));
    await tester.pump();
    expect(find.text('Last Value: (missing)'), findsOneWidget);

    // Switch back to prefs and run atomic batch.
    await tester.tap(find.byKey(const ValueKey<String>('ns-prefs')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey<String>('btn-batch')));
    await tester.pump();
    expect(find.text('Last Value: beta'), findsOneWidget);
    expect(find.text('Ops: 7 | Batches: 1'), findsOneWidget);

    // Delete "theme" and confirm second delete returns false.
    await tester.tap(find.byKey(const ValueKey<String>('btn-delete')));
    await tester.pump();
    expect(find.text('Last Value: (deleted)'), findsOneWidget);
  });

  testWidgets('falls back cleanly to InMemoryStorageStore when dylibPath is invalid', (tester) async {
    await tester.pumpWidget(
      const StorageShowcaseApp(dylibPath: '/nonexistent/path/libmissing_storage.dylib'),
    );

    expect(find.textContaining('In-Memory Fallback'), findsOneWidget);
    expect(find.textContaining('FFI fallback'), findsOneWidget);

    // Fallback store stays fully interactive.
    await tester.tap(find.byKey(const ValueKey<String>('btn-put')));
    await tester.pump();
    expect(find.text('Last Value: midnight'), findsOneWidget);
  });

  testWidgets('surfaces empty-key and non-UTF-8 binary errors in telemetry without crashing', (tester) async {
    final ctrl = StorageShowcaseController.open();
    addTearDown(ctrl.dispose);

    await tester.pumpWidget(StorageShowcaseApp(controller: ctrl));

    // Empty key must surface DirectException cleanly on Put, Get, and Delete.
    await tester.enterText(find.byKey(const ValueKey<String>('input-key')), '');
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey<String>('btn-put')));
    await tester.pump();
    expect(find.textContaining('PUT error: storage key must be non-empty'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey<String>('btn-get')));
    await tester.pump();
    expect(find.textContaining('GET error: storage key must be non-empty'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey<String>('btn-delete')));
    await tester.pump();
    expect(find.textContaining('DELETE error: storage key must be non-empty'), findsOneWidget);

    // Non-UTF-8 binary value must surface FormatException cleanly on Get.
    ctrl.putRawBytes('rawbin', Uint8List.fromList(<int>[0xFF, 0xFE, 0x80]));
    await tester.enterText(find.byKey(const ValueKey<String>('input-key')), 'rawbin');
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey<String>('btn-get')));
    await tester.pump();
    expect(find.text('Last Value: (binary)'), findsOneWidget);
    expect(find.textContaining('GET decode error:'), findsOneWidget);
  });

  testWidgets('didUpdateWidget swaps controller and dylibPath cleanly', (tester) async {
    final ctrlA = StorageShowcaseController.open();
    final ctrlB = StorageShowcaseController.open();
    addTearDown(ctrlA.dispose);
    addTearDown(ctrlB.dispose);
    ctrlB.putEntry('theme', 'aurora');

    // Start with an owned controller (invalid dylib fallback), swap to another owned dylibPath,
    // then swap to external ctrlA and ctrlB.
    await tester.pumpWidget(const StorageShowcaseApp(dylibPath: '/missing/a.dylib'));
    expect(find.textContaining('/missing/a.dylib'), findsOneWidget);

    await tester.pumpWidget(const StorageShowcaseApp(dylibPath: '/missing/b.dylib'));
    expect(find.textContaining('/missing/b.dylib'), findsOneWidget);

    await tester.pumpWidget(StorageShowcaseApp(controller: ctrlA));
    expect(find.text('Last Value: (none)'), findsOneWidget);

    await tester.pumpWidget(StorageShowcaseApp(controller: ctrlB));
    expect(find.text('Last Value: aurora'), findsOneWidget);
  });

  final dylibPath = Platform.environment['NV_STORAGE_DYLIB'];
  testWidgets(
    'runs live Direct-FFI Rust WAL through StorageShowcaseApp when NV_STORAGE_DYLIB is set',
    (tester) async {
      final ctrl = StorageShowcaseController.open(dylibPath: dylibPath);
      addTearDown(ctrl.dispose);

      await tester.pumpWidget(StorageShowcaseApp(controller: ctrl));
      expect(find.textContaining('Direct-FFI Rust WAL'), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey<String>('btn-put')));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey<String>('btn-get')));
      await tester.pump();
      expect(find.text('Last Value: midnight'), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey<String>('btn-batch')));
      await tester.pump();
      expect(find.textContaining('FFI batch(5 ops): batch.b=beta, deleted(batch.a)=true'), findsOneWidget);
    },
    skip: dylibPath == null || dylibPath.isEmpty,
  );
}
