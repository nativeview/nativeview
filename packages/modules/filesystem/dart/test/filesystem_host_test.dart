import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nve_filesystem_dart/nve_filesystem_dart.dart';
import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';
import 'package:test/test.dart';

final class _FakePickerDelegate implements FilePickerDelegate {
  Future<List<String>?> Function(FilePickerOptions opts, int reqId)? onPick;
  Future<String?> Function(SaveFileOptions opts, int reqId)? onSave;
  final List<int> cancelledIds = <int>[];

  @override
  Future<List<String>?> pickFiles(FilePickerOptions options, {int requestId = 0}) =>
      onPick != null ? onPick!(options, requestId) : Future<List<String>?>.value(null);

  @override
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0}) =>
      onSave != null ? onSave!(options, requestId) : Future<String?>.value(null);

  @override
  void cancel(int requestId) => cancelledIds.add(requestId);
}

typedef _StandardPathDart = int Function(
  ffi.Pointer<ffi.Void>,
  NveSurfaceToken,
  int,
  ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _PickFilesDart = int Function(
  ffi.Pointer<ffi.Void>,
  NveSurfaceToken,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.NativeFunction<NveAsyncBytesDoneNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _SaveFileDart = int Function(
  ffi.Pointer<ffi.Void>,
  NveSurfaceToken,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.NativeFunction<NveAsyncBytesDoneNative>>,
  ffi.Pointer<ffi.Void>,
);

void main() {
  test('resolveNativeStandardPath resolves macOS, Linux XDG, Windows, iOS, and Android honestly', () {
    expect(
      resolveNativeStandardPath(
        StandardPathKind.data,
        operatingSystem: 'macos',
        environment: const <String, String>{'HOME': '/Users/Shared/demo/'},
      ),
      '/Users/Shared/demo/Library/Application Support',
    );
    expect(
      resolveNativeStandardPath(
        StandardPathKind.config,
        operatingSystem: 'linux',
        environment: const <String, String>{'HOME': '/srv/app', 'XDG_CONFIG_HOME': '/etc/custom/'},
      ),
      '/etc/custom',
    );
    expect(
      resolveNativeStandardPath(
        StandardPathKind.documents,
        operatingSystem: 'windows',
        environment: const <String, String>{'USERPROFILE': r'C:\DemoUser'},
      ),
      r'C:\DemoUser\Documents',
    );
    expect(
      () => resolveNativeStandardPath(
        StandardPathKind.downloads,
        operatingSystem: 'ios',
        environment: const <String, String>{'HOME': '/var/mobile/Container'},
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => resolveNativeStandardPath(
        StandardPathKind.data,
        operatingSystem: 'android',
        environment: const <String, String>{},
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    // Live host temp directory must resolve to an existing path.
    final liveTemp = DartFilesystemHost().standardPath(nveSurfaceToken(), StandardPathKind.temp);
    expect(Directory(liveTemp).existsSync(), isTrue);
  });

  test('real dart:io file/dir helpers write atomically, read, list, and delete cleanly', () {
    final host = DartFilesystemHost();
    final root = Directory.systemTemp.createTempSync('nve_fs_dart_test_');
    try {
      final sub = '${root.path}/nested/sub';
      host.ensureDirectorySync(sub);
      expect(host.existsSync(sub), isTrue);

      final filePath = '$sub/data.bin';
      final payload = Uint8List.fromList(<int>[0, 1, 2, 254, 255]);
      host.writeFileBytesAtomicSync(filePath, payload);
      expect(host.readFileBytesSync(filePath), payload);
      expect(host.listDirectorySync(sub), [filePath]);

      // Symlinks (file & directory) delete via Link.deleteSync without deleting their targets.
      final fileLink = '$sub/data.link';
      Link(fileLink).createSync(filePath);
      expect(host.deleteEntrySync(fileLink), isTrue);
      expect(host.existsSync(filePath), isTrue);

      final dirTarget = '${root.path}/dir_target';
      host.ensureDirectorySync(dirTarget);
      final dirLink = '$sub/dir.link';
      Link(dirLink).createSync(dirTarget);
      expect(host.deleteEntrySync(dirLink), isTrue);
      expect(host.existsSync(dirTarget), isTrue);

      expect(host.deleteEntrySync(filePath), isTrue);
      expect(host.deleteEntrySync(filePath), isFalse);
      expect(
        () => host.readFileBytesSync(filePath),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.notFound.code)),
      );
      expect(
        () => host.readFileBytesSync(''),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
    } finally {
      root.deleteSync(recursive: true);
    }
  });

  test('picker operations return Unsupported unbound, Ok([]/None) on user cancel, Cancelled on cancel(id)', () async {
    final host = DartFilesystemHost();
    const pickOpts = FilePickerOptions(
      title: 'Open',
      initialDir: null,
      filters: <FileFilter>[FileFilter(name: 'Docs', extensions: <String>['txt'])],
      allowMultiple: true,
      pickDirectories: false,
    );
    const saveOpts = SaveFileOptions(
      title: 'Save',
      defaultName: 'note.txt',
      initialDir: null,
      filters: <FileFilter>[],
    );

    // No delegate attached -> honest Unsupported.
    await expectLater(
      host.pickFiles(nveSurfaceToken(), pickOpts, requestId: 1),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      host.saveFile(nveSurfaceToken(), saveOpts, requestId: 2),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    // Delegate returns null -> user dismissed dialog -> Ok(vec![]) / Ok(None) per filesystem.nve.rs.
    final delegate = _FakePickerDelegate();
    host.attachPicker(delegate);
    expect(await host.pickFiles(nveSurfaceToken(), pickOpts, requestId: 3), isEmpty);
    expect(await host.saveFile(nveSurfaceToken(), saveOpts, requestId: 4), isNull);

    // Delegate returns chosen paths -> succeeds.
    delegate.onPick = (opts, _) async => <String>['/tmp/a.txt', '/tmp/b.txt'];
    delegate.onSave = (opts, _) async => '/tmp/${opts.defaultName}';
    expect(await host.pickFiles(nveSurfaceToken(), pickOpts, requestId: 5), ['/tmp/a.txt', '/tmp/b.txt']);
    expect(await host.saveFile(nveSurfaceToken(), saveOpts, requestId: 6), '/tmp/note.txt');

    // Explicit cancel(requestId) notifies delegate and cancels pending future.
    final pendingGate = Completer<List<String>?>();
    delegate.onPick = (_, __) => pendingGate.future;
    final fut = host.pickFiles(nveSurfaceToken(), pickOpts, requestId: 77);
    expect(host.pendingRequestCount, 1);
    host.cancel(77);
    expect(delegate.cancelledIds, [77]);
    expect(host.pendingRequestCount, 0);
    await expectLater(
      fut,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );
    pendingGate.complete(const <String>['/late']);
  });

  test('FilesystemHostRegistration FFI thunks round-trip standardPath and async pickFiles', () async {
    final delegate = _FakePickerDelegate()..onPick = (_, __) async => <String>['/picked/one.png'];
    final host = DartFilesystemHost(pickerDelegate: delegate);
    final reg = FilesystemHostRegistration(host);
    final replies = <(int, int, Uint8List)>[];
    final doneCallable = ffi.NativeCallable<NveAsyncBytesDoneNative>.isolateLocal(
      (ffi.Pointer<ffi.Void> _, int reqId, int status, ffi.Pointer<ffi.Uint8> ptr, int len) {
        replies.add((reqId, status, directTryReadBorrowedBytes(ptr, len) ?? Uint8List(0)));
      },
    );
    try {
      final ops = reg.opsPointer.ref;
      final stdFn = ops.standardPath.asFunction<_StandardPathDart>();
      final pickFn = ops.pickFiles.asFunction<_PickFilesDart>();
      final saveFn = ops.saveFile.asFunction<_SaveFileDart>();
      final surface = nveSurfaceToken(surfaceId: 2, reloadGen: 1);

      final sink = DirectBytesSink();
      try {
        expect(
          stdFn(ops.hostCtx, surface, StandardPathKind.temp.rawValue, sink.nativeFunction, sink.context),
          ModStatus.ok.code,
        );
        expect(sink.takeString(), isNotEmpty);
      } finally {
        sink.close();
      }

      const opts = FilePickerOptions(
        title: 'Pick',
        initialDir: null,
        filters: <FileFilter>[],
        allowMultiple: false,
        pickDirectories: false,
      );
      final w = WireWriter();
      opts.encodeWire(w);
      HybridArena.using<void>((arena) {
        final slice = arena.bufferSlice(w.toBytes());
        expect(
          pickFn(ops.hostCtx, surface, 201, slice.ptr, slice.len, doneCallable.nativeFunction, ffi.nullptr),
          ModStatus.ok.code,
        );
      });
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(replies.length, 1);
      expect(replies.single.$1, 201);
      expect(replies.single.$2, ModStatus.ok.code);
      final reader = WireReader(replies.single.$3);
      expect(reader.readU32(), 1);
      expect(reader.readStr(), '/picked/one.png');
      reader.requireEnd();

      // User-dismissed saveFile completes with ModStatus.okNone (1) and empty payload.
      const saveOpts = SaveFileOptions(
        title: 'Save',
        defaultName: 'doc.txt',
        initialDir: null,
        filters: <FileFilter>[],
      );
      final sw = WireWriter();
      saveOpts.encodeWire(sw);
      HybridArena.using<void>((arena) {
        final slice = arena.bufferSlice(sw.toBytes());
        expect(
          saveFn(ops.hostCtx, surface, 202, slice.ptr, slice.len, doneCallable.nativeFunction, ffi.nullptr),
          ModStatus.ok.code,
        );
      });
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(replies.length, 2);
      expect(replies.last.$1, 202);
      expect(replies.last.$2, ModStatus.okNone.code);
      expect(replies.last.$3, isEmpty);
    } finally {
      reg.close();
      doneCallable.close();
    }
  });
}
