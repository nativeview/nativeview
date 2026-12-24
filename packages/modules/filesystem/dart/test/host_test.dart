import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_filesystem_dart/nativeview_filesystem_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';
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
  NvSurfaceToken,
  int,
  ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _PickFilesDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _SaveFileDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>>,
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
    final liveTemp = DartFilesystemHost().standardPath(nvSurfaceToken(), StandardPathKind.temp);
    expect(Directory(liveTemp).existsSync(), isTrue);
  });

  test('real dart:io file/dir helpers write atomically, read, list, and delete cleanly', () {
    final host = DartFilesystemHost();
    final root = Directory.systemTemp.createTempSync('nv_fs_dart_test_');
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
      host.pickFiles(nvSurfaceToken(), pickOpts, requestId: 1),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      host.saveFile(nvSurfaceToken(), saveOpts, requestId: 2),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    // Delegate returns null -> user dismissed dialog -> Ok(vec![]) / Ok(None) per filesystem.nv.rs.
    final delegate = _FakePickerDelegate();
    host.attachPicker(delegate);
    expect(await host.pickFiles(nvSurfaceToken(), pickOpts, requestId: 3), isEmpty);
    expect(await host.saveFile(nvSurfaceToken(), saveOpts, requestId: 4), isNull);

    // Delegate returns chosen paths -> succeeds.
    delegate.onPick = (opts, _) async => <String>['/tmp/a.txt', '/tmp/b.txt'];
    delegate.onSave = (opts, _) async => '/tmp/${opts.defaultName}';
    expect(await host.pickFiles(nvSurfaceToken(), pickOpts, requestId: 5), ['/tmp/a.txt', '/tmp/b.txt']);
    expect(await host.saveFile(nvSurfaceToken(), saveOpts, requestId: 6), '/tmp/note.txt');

    // Explicit cancel(requestId) notifies delegate and cancels pending future.
    final pendingGate = Completer<List<String>?>();
    delegate.onPick = (_, __) => pendingGate.future;
    final fut = host.pickFiles(nvSurfaceToken(), pickOpts, requestId: 77);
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
    final doneCallable = ffi.NativeCallable<NvAsyncBytesDoneNative>.isolateLocal(
      (ffi.Pointer<ffi.Void> _, int reqId, int status, ffi.Pointer<ffi.Uint8> ptr, int len) {
        replies.add((reqId, status, directTryReadBorrowedBytes(ptr, len) ?? Uint8List(0)));
      },
    );
    try {
      final ops = reg.opsPointer.ref;
      final stdFn = ops.standardPath.asFunction<_StandardPathDart>();
      final pickFn = ops.pickFiles.asFunction<_PickFilesDart>();
      final saveFn = ops.saveFile.asFunction<_SaveFileDart>();
      final surface = nvSurfaceToken(surfaceId: 2, reloadGen: 1);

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

  test('DartFilesystemHost implements v2 capabilities, async file I/O, and grant lifecycle', () async {
    final host = DartFilesystemHost();
    final client = host.toClient();

    final caps = client.capabilities();
    expect(caps.supportsAppStorage, isTrue);
    expect(caps.supportsFileIo, isTrue);
    expect(caps.supportsPersistableGrants, isTrue);
    expect(caps.supportsRawPaths, isTrue);
    expect(caps.supportsPickFiles, isFalse);

    final root = Directory.systemTemp.createTempSync('nv_fs_dart_v2_');
    try {
      final path = '${root.path}/sample.bin';
      final fileUri = Uri.file(path).toString();
      final payload = Uint8List.fromList(<int>[0x4E, 0x56, 0x00, 0x7F, 0xFF]);

      await expectLater(
        client.readFile(path),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.notFound.code)),
      );
      await expectLater(
        client.writeFile('', payload),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.invalidArg.code)),
      );

      await client.writeFile(path, payload);
      expect(await client.readFile(path), payload);
      expect(await client.readFile(fileUri), payload);

      expect(await client.checkGrant(path, AccessMode.readWrite), GrantState.granted);
      expect(await client.requestGrant(fileUri, AccessMode.read), GrantState.granted);
      final token = await client.persistGrant(fileUri, AccessMode.readWrite);
      expect(await client.resolveGrant(token), File(path).resolveSymbolicLinksSync());
      await client.releaseGrant(token);

      await client.deleteFile(path);
      expect(await client.checkGrant(path, AccessMode.read), GrantState.denied);
    } finally {
      root.deleteSync(recursive: true);
    }
  });

  test('review regressions: RFC 8089 URI, directory delete/grant, errno 5, and cancelToken', () async {
    final host = DartFilesystemHost();
    final client = host.toClient();

    // Finding 10: POSIX errno 5 (EIO) maps to ioError, not permissionDenied.
    if (!Platform.isWindows) {
      expect(
        mapFileSystemExceptionStatus(
          const FileSystemException('i/o error', '/tmp/x', OSError('EIO', 5)),
        ),
        ModStatus.ioError,
      );
    }

    final root = Directory.systemTemp.createTempSync('nv_fs_dart_reg_');
    try {
      final spaced = File('${root.path}/hello world.txt')..writeAsStringSync('ok');
      final encoded = spaced.path.replaceAll(' ', '%20');
      expect(await client.readFile('FILE://LOCALHOST$encoded'), Uint8List.fromList('ok'.codeUnits));

      // Finding 6: reject non-local host on POSIX, localhost boundary, %00, %ZZ, %2, invalid UTF-8.
      final badUris = <String>[
        if (!Platform.isWindows) 'file://evil.com/etc/passwd',
        if (!Platform.isWindows) 'file://localhostfoo/etc/passwd',
        'file:///tmp/a%00b',
        'file:///tmp/a%ZZb',
        'file:///tmp/a%2',
        'file:///tmp/%FF',
        'file://localhost',
      ];
      for (final bad in badUris) {
        await expectLater(
          client.readFile(bad),
          throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.invalidArg.code)),
        );
      }
      await expectLater(
        client.readFile('https://example.com/a.txt'),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.unsupported.code)),
      );
      // Raw path containing `://` must not be rejected as unsupported scheme.
      await expectLater(
        client.readFile('${root.path}/raw://missing.txt'),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.notFound.code)),
      );

      // Finding 3: deleteFile/readFile/writeFile reject directory with ioError without deleting it.
      for (final op in <Future<Object?> Function()>[
        () => client.readFile(root.path),
        () => client.writeFile(root.path, Uint8List(1)),
        () => client.deleteFile(root.path),
      ]) {
        await expectLater(
          op(),
          throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.ioError.code)),
        );
      }
      expect(spaced.existsSync(), isTrue);

      // Finding 7: checkGrant on missing path never creates file; read-only dir denies ReadWrite on POSIX.
      final ghost = '${root.path}/must_not_be_created.bin';
      expect(await client.checkGrant(ghost, AccessMode.readWrite), GrantState.denied);
      expect(File(ghost).existsSync(), isFalse);
      if (!Platform.isWindows) {
        final roDir = Directory('${root.path}/ro_dir')..createSync();
        Process.runSync('chmod', <String>['0555', roDir.path]);
        try {
          expect(await client.checkGrant(roDir.path, AccessMode.read), GrantState.granted);
          final uid = int.tryParse(Process.runSync('id', <String>['-u']).stdout.toString().trim()) ?? -1;
          if (uid != 0) {
            expect(await client.checkGrant(roDir.path, AccessMode.readWrite), GrantState.denied);
          }
        } finally {
          Process.runSync('chmod', <String>['0755', roDir.path]);
        }
      }

      // Finding 9: pre-cancelled NvCancelToken rejects async file I/O with cancelled.
      final cancelled = NvCancelToken()..cancel();
      await expectLater(
        client.readFile(spaced.path, cancelToken: cancelled),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.cancelled.code)),
      );
    } finally {
      root.deleteSync(recursive: true);
    }
  });
}
