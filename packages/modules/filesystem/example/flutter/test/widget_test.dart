import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:filesystem_showcase_flutter/main.dart';
import 'package:filesystem_showcase_flutter/src/driver_stub.dart' as web_stub;
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_filesystem_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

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

  test('disposes lazily created NativeFilesystemDriver when switching from caller-owned InMemory driver',
      () {
    final callerMemory = InMemoryFilesystemDriver();
    final controller = FilesystemShowcaseController(
      driver: callerMemory,
      initialMode: FilesystemDriverMode.inMemory,
    );
    controller.switchMode(FilesystemDriverMode.nativeDart);
    final nativeRoot = controller.workspaceRoot;
    expect(Directory(nativeRoot).existsSync(), isTrue);

    controller.dispose();
    expect(Directory(nativeRoot).existsSync(), isFalse);
  });

  testWidgets('disables picker buttons while pending, cancels prior request on concurrent call, and shows honest log count',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1200, 2000);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final firstGate = Completer<List<String>?>();
    final secondGate = Completer<List<String>?>();
    var callCount = 0;
    final driver = InMemoryFilesystemDriver(
      onPick: (_, __) => ++callCount == 1 ? firstGate.future : secondGate.future,
    );
    final controller = FilesystemShowcaseController(
      driver: driver,
      initialMode: FilesystemDriverMode.inMemory,
    );
    addTearDown(controller.dispose);

    await tester.pumpWidget(FilesystemShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    // Start first pick -> UI picker and save triggers disable while dialog is active.
    final pick1 = controller.pickFiles(kFilesystemPickerPresets.first);
    await tester.pump();
    final req1 = controller.pendingRequestId;
    expect(req1, isNotNull);

    final singleBtn = tester.widget<FilledButton>(find.byKey(const Key('preset-single-doc')));
    expect(singleBtn.onPressed, isNull);
    final saveBtn = tester.widget<FilledButton>(find.byKey(const Key('btn-save-file')));
    expect(saveBtn.onPressed, isNull);

    // Programmatic second pick cancels the first pending request instead of overwriting silently.
    final pick2 = controller.pickFiles(kFilesystemPickerPresets[1]);
    await tester.pump();
    expect(driver.cancelledRequestIds, contains(req1));
    expect(controller.pendingRequestId, isNot(req1));

    secondGate.complete(<String>['/mem/sandbox/welcome.txt']);
    await Future.wait<void>(<Future<void>>[pick1, pick2]);
    await tester.pump();
    expect(controller.pendingRequestId, isNull);
    expect(controller.pickedPaths, <String>['/mem/sandbox/welcome.txt']);

    // Drive > 10 log entries and verify log header accurately labels "Latest 10 of N".
    for (var i = 0; i < 12; i++) {
      controller.queryStandardPath(StandardPathKind.data);
    }
    await tester.pump();
    final total = controller.operationLog.length;
    expect(total, greaterThan(10));
    expect(find.text('Operation Log (Latest 10 of $total)'), findsOneWidget);
  });

  test('rejects leading/trailing whitespace paths and reports ModStatus.unsupported on web stub',
      () async {
    for (final badPath in <String>[' welcome.txt', 'welcome.txt ', '\nwelcome.txt', 'notes/demo.txt\t']) {
      expect(validateWorkspaceRelativePath(badPath), isNotNull, reason: 'Expected rejection for "$badPath"');
    }

    final driver = InMemoryFilesystemDriver();
    expect(
      () => driver.writeFileBytes(' padded.txt', Uint8List(0)),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.invalidArg.code)),
    );

    // Verify web stub reports ModStatus.unsupported cleanly across all operations.
    final stub = web_stub.NativeFilesystemDriver();
    expect(stub.workspaceRoot, '<unsupported on web>');
    expect(
      () => stub.standardPath(StandardPathKind.data),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.unsupported.code)),
    );
    expect(
      () => stub.listWorkspace(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.unsupported.code)),
    );
    await expectLater(
      stub.pickFiles(const FilePickerOptions(
        title: 'Open',
        initialDir: null,
        filters: <FileFilter>[],
        allowMultiple: false,
        pickDirectories: false,
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.unsupported.code)),
    );
    await expectLater(
      stub.saveFile(const SaveFileOptions(
        title: 'Save',
        defaultName: 'out.txt',
        initialDir: null,
        filters: <FileFilter>[],
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.unsupported.code)),
    );
    stub.cancelPicker(1);
    stub.dispose();

    // Audit web-reachable showcase files for zero unconditional dart:io / dart:ffi imports.
    for (final rel in <String>[
      'lib/main.dart',
      'lib/src/controller.dart',
      'lib/src/driver.dart',
      'lib/src/driver_stub.dart',
      'lib/src/presets.dart',
      'lib/src/screen.dart',
      'lib/src/validation.dart',
    ]) {
      final source = File(rel).readAsStringSync();
      expect(source, isNot(contains("import 'dart:io'")), reason: '$rel must stay web-safe');
      expect(source, isNot(contains("import 'dart:ffi'")), reason: '$rel must stay web-safe');
      expect(
        source,
        isNot(contains('nativeview_filesystem_dart/nativeview_filesystem_dart.dart')),
        reason: '$rel must import web.dart only',
      );
      expect(source, isNot(contains('nativeview_host/ffi.dart')), reason: '$rel must not import ffi.dart');
    }
  });
}
