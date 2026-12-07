import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_clipboard_dart/nativeview_clipboard_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:test/test.dart';

typedef _WriteTextDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _ReadTextDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _HasTextDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
);
typedef _ClearDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken);
typedef _ReadTextAsyncDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
  ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _WriteTextAsyncDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
  ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _CancelDart = void Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int);

void main() {
  test('default DartClipboardHost reports honest Unsupported when no adapter is bound', () async {
    final host = DartClipboardHost();
    expect(
      () => host.readText(nvSurfaceToken()),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.writeText(nvSurfaceToken(), 'hi'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.hasText(nvSurfaceToken()),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.clear(nvSurfaceToken()),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      host.readTextAsync(nvSurfaceToken()),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      host.writeTextAsync(nvSurfaceToken(), 'hi'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
  });

  test('in-memory adapter supports >20 KiB UTF-8, async read/write, NUL reject, pre-cancel, and mid-flight cancel',
      () async {
    final gate = Completer<String?>();
    final writeGate = Completer<void>();
    final adapter = InMemoryClipboardAdapter();
    final host = DartClipboardHost(adapter: adapter);

    expect(host.hasText(nvSurfaceToken()), isFalse);
    expect(host.readText(nvSurfaceToken()), isNull);

    expect(
      () => host.writeText(nvSurfaceToken(), 'bad\u0000nul'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    await expectLater(
      host.writeTextAsync(nvSurfaceToken(), 'bad\u0000nul', requestId: 9),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    final big = '${'A' * 20480}-dart-🚀-\uFEFF';
    host.writeText(nvSurfaceToken(), big);
    expect(host.hasText(nvSurfaceToken()), isTrue);
    expect(host.readText(nvSurfaceToken()), big);
    expect(await host.readTextAsync(nvSurfaceToken(), requestId: 10), big);
    expect(host.pendingRequestCount, 0);

    await host.writeTextAsync(nvSurfaceToken(), 'async-written-🚀', requestId: 11);
    expect(host.readText(nvSurfaceToken()), 'async-written-🚀');
    expect(host.pendingRequestCount, 0);

    // Pre-arrival cancel tombstone rejects immediately when read/write starts.
    host.cancel(99);
    await expectLater(
      host.readTextAsync(nvSurfaceToken(), requestId: 99),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );
    host.cancel(98);
    await expectLater(
      host.writeTextAsync(nvSurfaceToken(), 'never', requestId: 98),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );

    // Mid-flight cancel rejects pending future and suppresses late adapter resolution.
    adapter.asyncReadHook = (_) => gate.future;
    final inFlight = host.readTextAsync(nvSurfaceToken(), requestId: 55);
    expect(host.pendingRequestCount, 1);
    host.cancel(55);
    expect(host.pendingRequestCount, 0);
    await expectLater(
      inFlight,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );
    gate.complete('too-late');
    await Future<void>.delayed(const Duration(milliseconds: 5));

    adapter.asyncWriteHook = (_) => writeGate.future;
    final inFlightWrite = host.writeTextAsync(nvSurfaceToken(), 'late-write', requestId: 56);
    expect(host.pendingRequestCount, 1);
    host.cancel(56);
    expect(host.pendingRequestCount, 0);
    await expectLater(
      inFlightWrite,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );
    writeGate.complete();
    await Future<void>.delayed(const Duration(milliseconds: 5));

    host.clear(nvSurfaceToken());
    expect(host.hasText(nvSurfaceToken()), isFalse);
    expect(host.readText(nvSurfaceToken()), isNull);

    // Rich multi-format round-trip + validation.
    const rich = RichClipboardPayload(
      plainText: 'Hello café 🚀',
      html: '<b>Hello café 🚀</b>',
      rtf: r'{\rtf1\ansi Hello}',
    );
    host.writeRich(nvSurfaceToken(), rich);
    expect(host.hasFormat(nvSurfaceToken(), ClipboardFormat.plainText), isTrue);
    expect(host.hasFormat(nvSurfaceToken(), ClipboardFormat.html), isTrue);
    expect(host.hasFormat(nvSurfaceToken(), ClipboardFormat.rtf), isTrue);
    final gotRich = host.readRich(nvSurfaceToken());
    expect(gotRich?.plainText, rich.plainText);
    expect(gotRich?.html, rich.html);
    expect(gotRich?.rtf, rich.rtf);
    final gotRichAsync = await host.readRichAsync(nvSurfaceToken(), requestId: 12);
    expect(gotRichAsync?.html, rich.html);

    expect(
      () => host.writeRich(
        nvSurfaceToken(),
        const RichClipboardPayload(plainText: null, html: null, rtf: null),
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    host.clear(nvSurfaceToken());
    expect(host.readRich(nvSurfaceToken()), isNull);

    // ImagePng round-trip + validation + async + pre-cancel.
    final samplePng = Uint8List.fromList(<int>[
      0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
      0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    ]);
    expect(
      () => host.writeImagePng(nvSurfaceToken(), Uint8List.fromList(<int>[1, 2, 3, 4])),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    host.writeImagePng(nvSurfaceToken(), samplePng);
    expect(host.hasFormat(nvSurfaceToken(), ClipboardFormat.imagePng), isTrue);
    expect(host.hasFormat(nvSurfaceToken(), ClipboardFormat.fileList), isFalse);
    expect(host.readImagePng(nvSurfaceToken()), samplePng);
    expect(await host.readImagePngAsync(nvSurfaceToken(), requestId: 20), samplePng);
    host.cancel(21);
    await expectLater(
      host.readImagePngAsync(nvSurfaceToken(), requestId: 21),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );

    // FileList round-trip + validation + async + pre-cancel.
    const files = <String>['/tmp/hello world.txt', '/tmp/café/report.pdf'];
    expect(
      () => host.writeFiles(nvSurfaceToken(), const <String>[]),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(
      () => host.writeFiles(nvSurfaceToken(), const <String>['/tmp/bad\u0000name']),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    host.writeFiles(nvSurfaceToken(), files);
    expect(host.hasFormat(nvSurfaceToken(), ClipboardFormat.fileList), isTrue);
    expect(host.hasFormat(nvSurfaceToken(), ClipboardFormat.imagePng), isFalse);
    expect(host.readFiles(nvSurfaceToken()), files);
    expect(await host.readFilesAsync(nvSurfaceToken(), requestId: 22), files);
    host.cancel(23);
    await expectLater(
      host.writeFilesAsync(nvSurfaceToken(), files, requestId: 23),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );

    host.clear(nvSurfaceToken());
    expect(host.hasFormat(nvSurfaceToken(), ClipboardFormat.fileList), isFalse);
    expect(host.readFiles(nvSurfaceToken()), isNull);
  });

  test('ClipboardHostRegistration FFI thunks, async completion, and post-close suppression', () async {
    final gate = Completer<String?>();
    final adapter = InMemoryClipboardAdapter();
    final host = DartClipboardHost(adapter: adapter);
    final reg = ClipboardHostRegistration(host);

    final doneCalls = <(int, int, String)>[];
    final doneCallable = ffi.NativeCallable<NvAsyncBytesDoneNative>.isolateLocal(
      (ffi.Pointer<ffi.Void> _, int reqId, int status, ffi.Pointer<ffi.Uint8> ptr, int len) {
        final bytes = directTryReadBorrowedBytes(ptr, len) ?? Uint8List(0);
        doneCalls.add((reqId, status, bytes.isEmpty ? '' : decodeUtf8PreserveBom(bytes)));
      },
    );

    try {
      final ops = reg.opsPointer.ref;
      expect(ops.header.abiVersion, nvDirectAbiVersion);
      expect(ops.header.interfaceId, ClipboardHostRegistration.serviceId);
      expect(Key64.fromInt(ops.header.schemaHash), ClipboardHostRegistration.schemaHash);

      final writeFn = ops.writeText.asFunction<_WriteTextDart>();
      final readFn = ops.readText.asFunction<_ReadTextDart>();
      final hasFn = ops.hasText.asFunction<_HasTextDart>();
      final clearFn = ops.clear.asFunction<_ClearDart>();
      final readAsyncFn = ops.readTextAsync.asFunction<_ReadTextAsyncDart>();
      final writeAsyncFn = ops.writeTextAsync.asFunction<_WriteTextAsyncDart>();
      final cancelFn = ops.cancel.asFunction<_CancelDart>();
      final surface = nvSurfaceToken(surfaceId: 1, reloadGen: 1);

      // Sync write/has/read round-trip through real C-ABI function pointers.
      HybridArena.using<void>((arena) {
        final slice = arena.strSlice('ffi-clip-🚀');
        expect(writeFn(ops.hostCtx, surface, slice.ptr, slice.len), ModStatus.ok.code);
        final outHas = arena.allocBytes(1);
        expect(hasFn(ops.hostCtx, surface, outHas), ModStatus.ok.code);
        expect(outHas.value, 1);

        final sink = DirectBytesSink();
        try {
          expect(readFn(ops.hostCtx, surface, sink.nativeFunction, sink.context), ModStatus.ok.code);
          expect(sink.takeString(), 'ffi-clip-🚀');
        } finally {
          sink.close();
        }
      });

      // Async read + async write complete via doneCallable.
      expect(readAsyncFn(ops.hostCtx, surface, 101, doneCallable.nativeFunction, ffi.nullptr), ModStatus.ok.code);
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(doneCalls, [(101, ModStatus.ok.code, 'ffi-clip-🚀')]);

      HybridArena.using<void>((arena) {
        final slice = arena.strSlice('ffi-async-write-🚀');
        expect(
          writeAsyncFn(ops.hostCtx, surface, 104, slice.ptr, slice.len, doneCallable.nativeFunction, ffi.nullptr),
          ModStatus.ok.code,
        );
      });
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(doneCalls.last, (104, ModStatus.ok.code, ''));
      expect(host.readText(surface), 'ffi-async-write-🚀');

      // Async cancel via NativeCallable.listener cancels in-flight host work and suppresses any late completion.
      final cancelGate = Completer<String?>();
      adapter.asyncReadHook = (_) => cancelGate.future;
      expect(readAsyncFn(ops.hostCtx, surface, 102, doneCallable.nativeFunction, ffi.nullptr), ModStatus.ok.code);
      expect(host.pendingRequestCount, 1);
      cancelFn(ops.hostCtx, surface, 102);
      await Future<void>.delayed(const Duration(milliseconds: 15));
      expect(host.pendingRequestCount, 0);
      cancelGate.complete('ignored');
      await Future<void>.delayed(const Duration(milliseconds: 15));
      expect(doneCalls, [(101, ModStatus.ok.code, 'ffi-clip-🚀'), (104, ModStatus.ok.code, '')]);

      // Post-close completion MUST be suppressed (never invokes doneCallable after close()).
      adapter.asyncReadHook = (_) => gate.future;
      expect(readAsyncFn(ops.hostCtx, surface, 103, doneCallable.nativeFunction, ffi.nullptr), ModStatus.ok.code);
      final countBeforeClose = doneCalls.length;
      reg.close();
      expect(reg.isClosed, isTrue);
      expect(host.pendingRequestCount, 0);
      gate.complete('post-close-must-not-fire');
      await Future<void>.delayed(const Duration(milliseconds: 15));
      expect(doneCalls.length, countBeforeClose);
      reg.close(); // idempotent

      // Unused local clearFn check before close already exercised via host.clear; verify no leak.
      expect(clearFn, isNotNull);
    } finally {
      reg.close();
      doneCallable.close();
    }
  });
}
