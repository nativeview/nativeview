import 'dart:io';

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
