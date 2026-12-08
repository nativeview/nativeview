import 'dart:async';
import 'dart:io';

import 'package:filesystem_showcase_flutter/main.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_filesystem_dart/nativeview_filesystem_dart.dart';

void main() {
  testWidgets('standard paths, pickers, sandbox file CRUD, and validation probes work in widget UI',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1200, 2000);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final driver = InMemoryFilesystemDriver();
    final controller = FilesystemShowcaseController(
      driver: driver,
      initialMode: FilesystemDriverMode.inMemory,
    );
    addTearDown(controller.dispose);

    await tester.pumpWidget(FilesystemShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    // All 6 standard directories resolved on startup.
    for (final kind in StandardPathKind.values) {
      expect(controller.standardPaths[kind], isNotNull);
      expect(find.byKey(Key('readout-path-${kind.name}')), findsOneWidget);
    }

    // Tap Single Document picker preset.
    final singleDocBtn = find.byKey(const Key('preset-single-doc'));
    await tester.ensureVisible(singleDocBtn);
    await tester.tap(singleDocBtn);
    await tester.pumpAndSettle();
    expect(controller.lastError, isNull);
    expect(controller.pickedPaths, hasLength(1));

    // Tap Select Directory picker preset.
    final dirBtn = find.byKey(const Key('preset-directory'));
    await tester.ensureVisible(dirBtn);
    await tester.tap(dirBtn);
    await tester.pumpAndSettle();
    expect(controller.pickedPaths, <String>[driver.workspaceRoot]);
    expect(driver.recordedPickOptions.last.pickDirectories, isTrue);

    // Tap Save File.
    final saveBtn = find.byKey(const Key('btn-save-file'));
    await tester.ensureVisible(saveBtn);
    await tester.tap(saveBtn);
    await tester.pumpAndSettle();
    expect(controller.savedPath, '${driver.workspaceRoot}/export.txt');

    // Write, read, stat, and delete inside sandbox via UI buttons.
    final writeBtn = find.byKey(const Key('btn-write-file'));
    await tester.ensureVisible(writeBtn);
    await tester.tap(writeBtn);
    await tester.pumpAndSettle();
    expect(controller.lastError, isNull);
    expect(controller.workspaceEntries.any((e) => e.relativePath == 'notes/demo.txt'), isTrue);

    final readBtn = find.byKey(const Key('btn-read-file'));
    await tester.ensureVisible(readBtn);
    await tester.tap(readBtn);
    await tester.pumpAndSettle();
    expect(controller.selectedFileContent, contains('nativeview_filesystem_dart'));

    final deleteBtn = find.byKey(const Key('btn-delete-file'));
    await tester.ensureVisible(deleteBtn);
    await tester.tap(deleteBtn);
    await tester.pumpAndSettle();
    expect(controller.workspaceEntries.any((e) => e.relativePath == 'notes/demo.txt'), isFalse);

    // Trigger all policy validation probes and confirm structured rejection errors.
    for (final probe in FilesystemValidationProbe.values) {
      final probeBtn = find.byKey(Key(probe.keyName));
      await tester.ensureVisible(probeBtn);
      await tester.tap(probeBtn);
      await tester.pumpAndSettle();
      expect(controller.validationErrors, isNotEmpty, reason: 'Expected validation error for $probe');
      expect(controller.lastError, isNotNull);
      expect(find.byKey(const Key('status-error-banner')), findsOneWidget);
    }

    // Clear operation log cleanly.
    final clearLogBtn = find.byKey(const Key('btn-clear-log'));
    await tester.ensureVisible(clearLogBtn);
    await tester.tap(clearLogBtn);
    await tester.pumpAndSettle();
    expect(controller.operationLog, isEmpty);
    expect(find.byKey(const Key('log-empty')), findsOneWidget);
  });

  test('NativeFilesystemDriver exercises real DartFilesystemHost I/O, cancellation, and cleanup',
      () async {
    final pendingGate = Completer<List<String>?>();
    final delegate = ShowcaseFilePickerDelegate(
      defaultPathsProvider: () => const <String>[],
      onPick: (_, __) => pendingGate.future,
      onSave: (opts, _) async => '${opts.initialDir}/${opts.defaultName}',
    );
    final driver = NativeFilesystemDriver(pickerDelegate: delegate);
    final rootPath = driver.workspaceRoot;
    final controller = FilesystemShowcaseController(
      driver: driver,
      initialMode: FilesystemDriverMode.nativeDart,
    );
    addTearDown(() {
      controller.dispose();
      driver.dispose();
    });

    // Real DartFilesystemHost resolves live temp directory.
    expect(Directory(controller.standardPaths[StandardPathKind.temp]!).existsSync(), isTrue);

    // Real atomic write, read, stat, mkdir, list, delete inside isolated sandbox.
    controller.writeFile('sub/native.txt', 'hello dart:io');
    expect(controller.lastError, isNull);
    controller.readFile('sub/native.txt');
    expect(controller.selectedFileContent, 'hello dart:io');
    controller.createDirectory('nested/dir');
    controller.statEntry('nested/dir');
    expect(controller.selectedEntryStat?.isDirectory, isTrue);
    controller.deleteEntry('sub/native.txt');
    expect(controller.workspaceEntries.any((e) => e.relativePath == 'sub/native.txt'), isFalse);

    // Real DartFilesystemHost saveFile + explicit cancel(requestId) on pending pickFiles.
    await controller.saveFile(defaultName: 'snapshot.txt');
    expect(controller.savedPath, '$rootPath/snapshot.txt');

    final pickFuture = controller.pickFiles(kFilesystemPickerPresets.first);
    expect(controller.pendingRequestId, isNotNull);
    final reqId = controller.pendingRequestId!;
    controller.cancelPendingPicker();
    await pickFuture;
    expect(delegate.cancelledRequestIds, contains(reqId));
    expect(controller.lastError, contains('cancelled'));
    pendingGate.complete(null);

    // Disposal cleans up the temporary sandbox directory cleanly.
    driver.dispose();
    expect(Directory(rootPath).existsSync(), isFalse);
  });
}
