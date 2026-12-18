import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_clipboard_dart/nativeview_clipboard_dart.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

/// In-memory wire-level [NvServiceTransport] implementing the Clipboard wire contract to verify
/// `ClipboardClient.transport(...)` end-to-end without FFI.
final class _MemoryClipboardTransport implements NvServiceTransport {
  String? _text;
  RichClipboardPayload? _rich;
  Uint8List? _png;
  List<String>? _files;
  int calls = 0;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != ClipboardDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    calls += 1;
    switch (methodId) {
      case ClipboardDirectConstants.methodReadText:
      case ClipboardDirectConstants.methodReadTextAsync:
        final t = _text;
        if (t == null) return Uint8List.fromList(const <int>[0]);
        final b = encodeUtf8Strict(t);
        return Uint8List(1 + b.length)
          ..[0] = 1
          ..setRange(1, 1 + b.length, b);
      case ClipboardDirectConstants.methodWriteText:
      case ClipboardDirectConstants.methodWriteTextAsync:
        final t = decodeUtf8PreserveBom(request);
        if (t.codeUnits.contains(0)) {
          throw DirectException(ModStatus.invalidArg.code, 'embedded NUL');
        }
        _text = t;
        _rich = null;
        _png = null;
        _files = null;
        return Uint8List(0);
      case ClipboardDirectConstants.methodHasText:
        final w = WireWriter()..putBool(_text != null && _text!.isNotEmpty);
        return w.toBytes();
      case ClipboardDirectConstants.methodClear:
        _text = null;
        _rich = null;
        _png = null;
        _files = null;
        return Uint8List(0);
      case ClipboardDirectConstants.methodReadRich:
      case ClipboardDirectConstants.methodReadRichAsync:
        final w = WireWriter();
        if (_rich == null) {
          w.putBool(false);
        } else {
          w.putBool(true);
          _rich!.encodeWire(w);
        }
        return w.toBytes();
      case ClipboardDirectConstants.methodWriteRich:
      case ClipboardDirectConstants.methodWriteRichAsync:
        final r = WireReader(request);
        final payload = RichClipboardPayload.decodeWire(r);
        r.requireEnd();
        _rich = payload;
        _text = payload.plainText;
        return Uint8List(0);
      case ClipboardDirectConstants.methodHasFormat:
        final r = WireReader(request);
        final fmt = ClipboardFormat.fromRaw(r.readU8());
        r.requireEnd();
        final ok = switch (fmt) {
          ClipboardFormat.plainText => _text != null || _rich?.plainText != null,
          ClipboardFormat.html => _rich?.html != null,
          ClipboardFormat.rtf => _rich?.rtf != null,
          ClipboardFormat.imagePng => _png != null,
          ClipboardFormat.fileList => _files != null,
        };
        return (WireWriter()..putBool(ok)).toBytes();
      case ClipboardDirectConstants.methodReadImagePng:
      case ClipboardDirectConstants.methodReadImagePngAsync:
        final p = _png;
        if (p == null) return Uint8List.fromList(const <int>[0]);
        return Uint8List(1 + p.length)
          ..[0] = 1
          ..setRange(1, 1 + p.length, p);
      case ClipboardDirectConstants.methodWriteImagePng:
      case ClipboardDirectConstants.methodWriteImagePngAsync:
        _png = Uint8List.fromList(request);
        return Uint8List(0);
      case ClipboardDirectConstants.methodReadFiles:
      case ClipboardDirectConstants.methodReadFilesAsync:
        final w = WireWriter();
        if (_files == null) {
          w.putBool(false);
        } else {
          w.putBool(true);
          w.putU32(_files!.length);
          for (final f in _files!) {
            w.putStr(f);
          }
        }
        return w.toBytes();
      case ClipboardDirectConstants.methodWriteFiles:
      case ClipboardDirectConstants.methodWriteFilesAsync:
        final r = WireReader(request);
        final n = r.readU32();
        final out = <String>[for (var i = 0; i < n; i++) r.readStr()];
        r.requireEnd();
        if (out.isEmpty) throw DirectException(ModStatus.invalidArg.code, 'empty files');
        _files = out;
        return Uint8List(0);
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    if (cancelToken?.isCancelled ?? false) {
      throw DirectException(ModStatus.cancelled.code, 'cancelled');
    }
    return invokeSync(serviceId, methodId, request);
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  test('DartClipboardHost.toClient() calls in-process with zero FFI hop', () async {
    final host = DartClipboardHost(adapter: InMemoryClipboardAdapter());
    final client = host.toClient();

    expect(client.hasText(), isFalse);
    expect(client.readText(), isNull);

    client.writeText('hello from Dart ClipboardClient 🚀');
    expect(client.hasText(), isTrue);
    expect(client.readText(), 'hello from Dart ClipboardClient 🚀');

    await client.writeTextAsync('async dart client');
    expect(await client.readTextAsync(), 'async dart client');

    const rich = RichClipboardPayload(plainText: 'p', html: '<b>p</b>', rtf: null);
    client.writeRich(rich);
    expect(client.hasFormat(ClipboardFormat.html), isTrue);
    expect(client.readRich()?.html, '<b>p</b>');

    final png = Uint8List.fromList(NvClipboardPolicy.clipboardPngSignature);
    client.writeImagePng(png);
    expect(client.readImagePng(), png);

    client.clear();
    expect(client.hasText(), isFalse);
  });

  test('ClipboardClient.transport over mock transport round-trips wire payloads and errors', () async {
    final transport = _MemoryClipboardTransport();
    final client = ClipboardClient.transport(transport);

    expect(client.hasText(), isFalse);
    client.writeText('wire-\uFEFF-dart');
    expect(client.readText(), 'wire-\uFEFF-dart');
    expect(await client.readTextAsync(), 'wire-\uFEFF-dart');

    const rich = RichClipboardPayload(plainText: 'a', html: '<i>b</i>', rtf: '{\\rtf1 c}');
    await client.writeRichAsync(rich);
    expect(client.hasFormat(ClipboardFormat.rtf), isTrue);
    final gotRich = await client.readRichAsync();
    expect(gotRich?.html, '<i>b</i>');
    expect(gotRich?.rtf, '{\\rtf1 c}');

    final png = Uint8List.fromList(<int>[0x89, 0x50, 0x4E, 0x47, 1, 2, 3]);
    await client.writeImagePngAsync(png);
    expect(await client.readImagePngAsync(), png);

    client.writeFiles(const <String>['/tmp/x.txt', '/tmp/y.png']);
    expect(await client.readFilesAsync(), const <String>['/tmp/x.txt', '/tmp/y.png']);

    expect(
      () => client.writeText('bad\u0000nul'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    client.clear();
    expect(client.hasText(), isFalse);
    expect(transport.calls, greaterThan(10));
  });

  test('ClipboardClient.transport over live libnv_runtime NvRuntimeRouterTransport round-trips large text and errors', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final host = DartClipboardHost(adapter: InMemoryClipboardAdapter());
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
        if (serviceId != ClipboardDirectConstants.serviceId) return HostStatus.unsupported.code;
        final reqBytes = (request.len > 0 && request.ptr.address != 0)
            ? Uint8List.fromList(request.ptr.asTypedList(request.len))
            : Uint8List(0);
        try {
          late final Uint8List reply;
          final surface = nvSurfaceToken();
          switch (methodId) {
            case ClipboardDirectConstants.methodReadText:
            case ClipboardDirectConstants.methodReadTextAsync:
              reply = nvEncodeOptRawStr(host.readText(surface));
            case ClipboardDirectConstants.methodWriteText:
            case ClipboardDirectConstants.methodWriteTextAsync:
              host.writeText(surface, nvDecodeRawStr(reqBytes));
              reply = Uint8List(0);
            case ClipboardDirectConstants.methodHasText:
              reply = (WireWriter()..putBool(host.hasText(surface))).toBytes();
            case ClipboardDirectConstants.methodClear:
              host.clear(surface);
              reply = Uint8List(0);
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
      exceptionalReturn: -8, // HostStatus.internalError
    );
    final hcb = NativeHeap.zeroed<NvHostCallbacks>(ffi.sizeOf<NvHostCallbacks>());
    final transport = session.routerTransport();
    try {
      hcb.ref
        ..hostCtx = ffi.nullptr
        ..invoke = invokeCallable.nativeFunction
        ..channelPublish = ffi.nullptr;
      session.setHostCallbacks(hcb);

      final client = ClipboardClient.transport(transport);
      expect(client.hasText(), isFalse);

      final bigText = List<String>.filled(800, 'DartLiveRouter🚀').join();
      client.writeText(bigText);
      expect(client.hasText(), isTrue);
      expect(client.readText(), bigText);
      expect(await client.readTextAsync(), bigText);

      expect(
        () => client.writeText('bad\u0000nul'),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
      client.clear();
      expect(client.hasText(), isFalse);
    } finally {
      transport.dispose();
      session.setHostCallbacks(ffi.nullptr);
      session.dispose();
      NativeHeap.free(hcb);
      invokeCallable.close();
    }
  });
}
