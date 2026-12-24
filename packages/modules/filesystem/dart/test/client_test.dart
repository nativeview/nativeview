import 'dart:async';
import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_filesystem_dart/nativeview_filesystem_dart.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

final class _StubPicker implements FilePickerDelegate {
  _StubPicker({this.hang = false});
  final bool hang;
  final List<int> cancelledIds = <int>[];

  @override
  Future<List<String>?> pickFiles(FilePickerOptions options, {int requestId = 0}) {
    if (hang) return Completer<List<String>?>().future;
    if (options.pickDirectories) return Future<List<String>?>.value(<String>[options.initialDir ?? '/mem/dir']);
    return Future<List<String>?>.value(const <String>['/mem/a.txt', '/mem/b.md']);
  }

  @override
  Future<String?> saveFile(SaveFileOptions options, {int requestId = 0}) {
    if (options.defaultName == null) return Future<String?>.value(null);
    return Future<String?>.value('${options.initialDir ?? '/mem'}/${options.defaultName}');
  }

  @override
  void cancel(int requestId) => cancelledIds.add(requestId);
}

final class _MockFilesystemTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    expect(serviceId, FilesystemDirectConstants.serviceId);
    if (methodId == FilesystemDirectConstants.methodCapabilities) {
      final w = WireWriter();
      const FilesystemCapabilities(
        supportsAppStorage: true,
        supportsUserDirs: true,
        supportsPickFiles: true,
        supportsPickDirectories: true,
        supportsSaveInPlace: true,
        supportsFileIo: true,
        supportsPersistableGrants: true,
        supportsRawPaths: true,
      ).encodeWire(w);
      return w.toBytes();
    }
    if (methodId == FilesystemDirectConstants.methodStandardPath) {
      final r = WireReader(request);
      final kind = StandardPathKind.fromRaw(r.readU8());
      r.requireEnd();
      return Uint8List.fromList(utf8.encode('/mock/${kind.name}'));
    }
    throw DirectException(ModStatus.unsupported.code, 'unknown sync');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    expect(serviceId, FilesystemDirectConstants.serviceId);
    if (cancelToken?.isCancelled ?? false) {
      throw DirectException(ModStatus.cancelled.code, 'cancelled');
    }
    if (methodId == FilesystemDirectConstants.methodPickFiles) {
      final w = WireWriter()
        ..putU32(1)
        ..putStr('/mock/picked.txt');
      return w.toBytes();
    }
    if (methodId == FilesystemDirectConstants.methodSaveFile) {
      final r = WireReader(request);
      final opts = SaveFileOptions.decodeWire(r);
      r.requireEnd();
      if (opts.defaultName == null) return Uint8List.fromList(<int>[0]);
      final pathBytes = utf8.encode('/mock/${opts.defaultName}');
      return Uint8List.fromList(<int>[1, ...pathBytes]);
    }
    throw DirectException(ModStatus.unsupported.code, 'unknown async');
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  tearDown(NvServiceRegistry.clear);

  test('DartFilesystemHost and default registry FilesystemClient work in-process with cancel', () async {
    final picker = _StubPicker();
    final host = DartFilesystemHost(pickerDelegate: picker);
    host.registerDefault();

    final client = FilesystemClient();
    expect(client.standardPath(StandardPathKind.temp), isNotEmpty);

    final picked = await client.pickFiles(
      const FilePickerOptions(filters: <FileFilter>[], allowMultiple: true, pickDirectories: false),
    );
    expect(picked, const <String>['/mem/a.txt', '/mem/b.md']);

    final saved = await client.saveFile(
      const SaveFileOptions(defaultName: 'notes.txt', initialDir: '/mem/out', filters: <FileFilter>[]),
    );
    expect(saved, '/mem/out/notes.txt');

    final dismissed = await client.saveFile(const SaveFileOptions(filters: <FileFilter>[]));
    expect(dismissed, isNull);

    final hangPicker = _StubPicker(hang: true);
    final hangClient = DartFilesystemHost(pickerDelegate: hangPicker).toClient();
    final token = NvCancelToken();
    final fut = hangClient.pickFiles(
      const FilePickerOptions(filters: <FileFilter>[], allowMultiple: false, pickDirectories: false),
      cancelToken: token,
    );
    token.cancel();
    await expectLater(
      fut,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.cancelled.code)),
    );
    expect(hangPicker.cancelledIds.length, 1);
  });

  test('FilesystemClient.transport over mock transport round-trips and cancels', () async {
    final client = FilesystemClient.transport(_MockFilesystemTransport());
    expect(client.capabilities().supportsFileIo, isTrue);
    expect(client.standardPath(StandardPathKind.documents), '/mock/documents');
    expect(
      await client.pickFiles(
        const FilePickerOptions(filters: <FileFilter>[], allowMultiple: false, pickDirectories: false),
      ),
      const <String>['/mock/picked.txt'],
    );
    expect(await client.saveFile(const SaveFileOptions(filters: <FileFilter>[])), isNull);

    final preCancelled = NvCancelToken()..cancel();
    await expectLater(
      client.pickFiles(
        const FilePickerOptions(filters: <FileFilter>[], allowMultiple: false, pickDirectories: false),
        cancelToken: preCancelled,
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.cancelled.code)),
    );
  });

  test('FilesystemClient.transport over live libnv_runtime router round-trips', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final invokeCallable = ffi.NativeCallable<NvHostInvokeNative>.isolateLocal(
      (
        ffi.Pointer<ffi.Void> hostCtx,
        int serviceId,
        int methodId,
        int requestId,
        NvBufferSlice request,
        ffi.Pointer<ffi.Uint8> outBuf,
        int outCap,
        ffi.Pointer<ffi.Size> outLen,
      ) {
        if (outLen.address != 0) outLen.value = 0;
        if (serviceId != FilesystemDirectConstants.serviceId) return HostStatus.unsupported.code;
        final reqBytes = (request.len > 0 && request.ptr.address != 0)
            ? Uint8List.fromList(request.ptr.asTypedList(request.len))
            : Uint8List(0);
        try {
          late final Uint8List reply;
          switch (methodId) {
            case FilesystemDirectConstants.methodStandardPath:
              reply = Uint8List.fromList(utf8.encode('/live/cache'));
            case FilesystemDirectConstants.methodPickFiles:
              final w = WireWriter()
                ..putU32(1)
                ..putStr('/live/file.txt');
              reply = w.toBytes();
            case FilesystemDirectConstants.methodSaveFile:
              final r = WireReader(reqBytes);
              final opts = SaveFileOptions.decodeWire(r);
              r.requireEnd();
              final p = utf8.encode('/live/${opts.defaultName ?? 'out.txt'}');
              reply = Uint8List.fromList(<int>[1, ...p]);
            default:
              return HostStatus.unsupported.code;
          }
          if (outLen.address != 0) outLen.value = reply.length;
          if (reply.length > outCap) return HostStatus.bufferTooSmall.code;
          if (reply.isNotEmpty && outBuf.address != 0) {
            outBuf.asTypedList(reply.length).setAll(0, reply);
          }
          return HostStatus.ok.code;
        } on DirectException catch (e) {
          return e.statusCode;
        }
      },
      exceptionalReturn: -8,
    );

    final hcb = NativeHeap.zeroed<NvHostCallbacks>(ffi.sizeOf<NvHostCallbacks>());
    final transport = session.routerTransport();
    try {
      hcb.ref
        ..hostCtx = ffi.nullptr
        ..invoke = invokeCallable.nativeFunction
        ..channelPublish = ffi.nullptr;
      session.setHostCallbacks(hcb);

      final client = FilesystemClient.transport(transport);
      expect(client.standardPath(StandardPathKind.cache), '/live/cache');
      expect(
        await client.pickFiles(
          const FilePickerOptions(filters: <FileFilter>[], allowMultiple: false, pickDirectories: false),
        ),
        const <String>['/live/file.txt'],
      );
      expect(
        await client.saveFile(const SaveFileOptions(defaultName: 'report.pdf', filters: <FileFilter>[])),
        '/live/report.pdf',
      );
    } finally {
      transport.dispose();
      session.setHostCallbacks(ffi.nullptr);
      session.dispose();
      NativeHeap.free(hcb);
      invokeCallable.close();
    }
  });
}
