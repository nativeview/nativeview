import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_gpu_canvas_dart/nativeview_gpu_canvas_dart.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

final class _MemoryGpuSurfaceProvider implements GpuSurfaceLocalProvider, GpuSurfaceProvider {
  final Map<int, (CpuFrameDescriptor, Uint8List)> cpuFrames = {};
  final Map<int, GpuFrameDescriptor> gpuFrames = {};
  final List<int> removedSurfaces = [];

  GpuSurfaceCapabilities _capabilities() => const GpuSurfaceCapabilities(
        supported: true,
        supportsIosurface: true,
        supportsD3d11SharedHandle: false,
        supportsDmabuf: false,
        supportsAhardwareBuffer: false,
        supportsCpuFallback: true,
        preferredBacking: GpuSurfaceBackingKind.iosurface,
        reserved0: 0,
      );

  void _publishGpu(GpuFrameDescriptor frame) {
    if (frame.surfaceId == 0 || frame.width == 0 || frame.height == 0) {
      throw DirectException(ModStatus.invalidArg.code, 'invalid GPU frame descriptor');
    }
    if (frame.backingKind != GpuSurfaceBackingKind.iosurface) {
      throw DirectException(ModStatus.unsupported.code, 'unsupported GPU backing kind');
    }
    gpuFrames[frame.surfaceId] = frame;
  }

  void _publishCpu(CpuFrameDescriptor frame, Uint8List pixels) {
    if (frame.surfaceId == 0 || frame.width == 0 || frame.height == 0) {
      throw DirectException(ModStatus.invalidArg.code, 'invalid CPU frame descriptor');
    }
    if (frame.strideBytes < frame.width * 4 || pixels.length < frame.strideBytes * frame.height) {
      throw DirectException(ModStatus.invalidArg.code, 'pixel buffer too small');
    }
    cpuFrames[frame.surfaceId] = (frame, Uint8List.fromList(pixels));
  }

  void _remove(int surfaceId) {
    if (surfaceId == 0) {
      throw DirectException(ModStatus.invalidArg.code, 'surfaceId must be non-zero');
    }
    cpuFrames.remove(surfaceId);
    gpuFrames.remove(surfaceId);
    removedSurfaces.add(surfaceId);
  }

  // GpuSurfaceLocalProvider + GpuSurfaceProvider
  @override
  GpuSurfaceCapabilities capabilities([NvSurfaceToken? surface]) => _capabilities();

  @override
  void publishGpuFrame(Object surfaceOrFrame, [GpuFrameDescriptor? maybeFrame]) {
    _publishGpu(maybeFrame ?? surfaceOrFrame as GpuFrameDescriptor);
  }

  @override
  void publishCpuFrame(
    Object surfaceOrFrame,
    Object frameOrPixels, [
    Uint8List? maybePixels,
  ]) {
    if (maybePixels != null) {
      _publishCpu(frameOrPixels as CpuFrameDescriptor, maybePixels);
    } else {
      _publishCpu(surfaceOrFrame as CpuFrameDescriptor, frameOrPixels as Uint8List);
    }
  }

  @override
  void removeSurface(Object surfaceOrId, [int? maybeId]) {
    _remove(maybeId ?? surfaceOrId as int);
  }

  @override
  void onSurfaceTeardown(NvSurfaceToken surface) {}
}

final class _WireGpuSurfaceTransport implements NvServiceTransport {
  final _MemoryGpuSurfaceProvider backend = _MemoryGpuSurfaceProvider();

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != GpuSurfaceDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'wrong service');
    }
    switch (methodId) {
      case GpuSurfaceDirectConstants.methodCapabilities:
        final w = WireWriter();
        backend._capabilities().encodeWire(w);
        return w.toBytes();
      case GpuSurfaceDirectConstants.methodPublishGpuFrame:
        final r = WireReader(request);
        final frame = GpuFrameDescriptor.decodeWire(r);
        r.requireEnd();
        backend._publishGpu(frame);
        return Uint8List(0);
      case GpuSurfaceDirectConstants.methodPublishCpuFrame:
        final r = WireReader(request);
        final frame = CpuFrameDescriptor.decodeWire(r);
        final pixels = r.readBytes();
        r.requireEnd();
        backend._publishCpu(frame, pixels);
        return Uint8List(0);
      case GpuSurfaceDirectConstants.methodRemoveSurface:
        final r = WireReader(request);
        final sid = r.readU32();
        r.requireEnd();
        backend._remove(sid);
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
    throw DirectException(ModStatus.unsupported.code, 'no async methods');
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  tearDown(NvServiceRegistry.clear);

  test('GpuSurfaceClient in-process and default registry', () {
    NvServiceRegistry.clear();
    expect(() => GpuSurfaceClient().capabilities(), throwsA(isA<DirectException>()));

    final provider = _MemoryGpuSurfaceProvider();
    NvServiceRegistry.registerProvider(
      GpuSurfaceDirectConstants.serviceId,
      provider,
    );

    final client = GpuSurfaceClient();
    final caps = client.capabilities();
    expect(caps.supported, isTrue);
    expect(caps.supportsIosurface, isTrue);
    expect(caps.preferredBacking, GpuSurfaceBackingKind.iosurface);

    const cpuFrame = CpuFrameDescriptor(
      surfaceId: 7,
      width: 2,
      height: 2,
      strideBytes: 8,
      pixelFormat: GpuSurfacePixelFormat.rgba8,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
      frameSeq: 1,
    );
    client.publishCpuFrame(cpuFrame, Uint8List.fromList(List<int>.filled(16, 0xAB)));
    expect(provider.cpuFrames[7]?.$1.frameSeq, 1);

    const gpuFrame = GpuFrameDescriptor(
      surfaceId: 7,
      width: 1920,
      height: 1080,
      strideBytes: 0,
      backingKind: GpuSurfaceBackingKind.iosurface,
      pixelFormat: GpuSurfacePixelFormat.bgra8,
      flags: 0,
      reserved: 0,
      frameSeq: 2,
      rawHandle: 0x1F40,
      auxHandle: 99,
    );
    client.publishGpuFrame(gpuFrame);
    expect(provider.gpuFrames[7]?.auxHandle, 99);

    expect(
      () => client.publishGpuFrame(
        const GpuFrameDescriptor(
          surfaceId: 7,
          width: 16,
          height: 16,
          strideBytes: 64,
          backingKind: GpuSurfaceBackingKind.dmaBuf,
          pixelFormat: GpuSurfacePixelFormat.bgra8,
          flags: 0,
          reserved: 0,
          frameSeq: 3,
          rawHandle: 0,
          auxHandle: 0,
        ),
      ),
      throwsA(
        isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code),
      ),
    );

    client.removeSurface(7);
    expect(provider.cpuFrames, isEmpty);
    expect(provider.gpuFrames, isEmpty);
    expect(provider.removedSurfaces, [7]);
  });

  test('GpuSurfaceClient wire transport round-trip', () {
    final tx = _WireGpuSurfaceTransport();
    final client = GpuSurfaceClient.transport(tx);

    expect(client.capabilities().supported, isTrue);

    const frame = CpuFrameDescriptor(
      surfaceId: 9,
      width: 2,
      height: 2,
      strideBytes: 8,
      pixelFormat: GpuSurfacePixelFormat.bgra8,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
      frameSeq: 44,
    );
    client.publishCpuFrame(frame, Uint8List.fromList(List<int>.filled(16, 0x55)));
    expect(tx.backend.cpuFrames[9]?.$1.frameSeq, 44);

    expect(() => client.removeSurface(0), throwsA(isA<DirectException>()));
    client.removeSurface(9);
    expect(tx.backend.cpuFrames, isEmpty);
  });

  test('GpuSurfaceClient round-trips through live libnv_runtime router transport', () {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }
    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final backend = _MemoryGpuSurfaceProvider();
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
        if (serviceId != GpuSurfaceDirectConstants.serviceId) return HostStatus.unsupported.code;
        final reqBytes = (request.len > 0 && request.ptr.address != 0)
            ? Uint8List.fromList(request.ptr.asTypedList(request.len))
            : Uint8List(0);
        try {
          late final Uint8List reply;
          switch (methodId) {
            case GpuSurfaceDirectConstants.methodCapabilities:
              final w = WireWriter();
              backend._capabilities().encodeWire(w);
              reply = w.toBytes();
            case GpuSurfaceDirectConstants.methodPublishGpuFrame:
              final r = WireReader(reqBytes);
              final frame = GpuFrameDescriptor.decodeWire(r);
              r.requireEnd();
              backend._publishGpu(frame);
              reply = Uint8List(0);
            case GpuSurfaceDirectConstants.methodPublishCpuFrame:
              final r = WireReader(reqBytes);
              final frame = CpuFrameDescriptor.decodeWire(r);
              final pixels = r.readBytes();
              r.requireEnd();
              backend._publishCpu(frame, pixels);
              reply = Uint8List(0);
            case GpuSurfaceDirectConstants.methodRemoveSurface:
              final r = WireReader(reqBytes);
              final sid = r.readU32();
              r.requireEnd();
              backend._remove(sid);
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

      final client = GpuSurfaceClient.transport(transport);
      expect(client.capabilities().supported, isTrue);

      const frame = CpuFrameDescriptor(
        surfaceId: 21,
        width: 2,
        height: 2,
        strideBytes: 8,
        pixelFormat: GpuSurfacePixelFormat.rgba8,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
        frameSeq: 77,
      );
      client.publishCpuFrame(frame, Uint8List.fromList(List<int>.filled(16, 0xEE)));
      expect(backend.cpuFrames[21]?.$1.frameSeq, 77);

      client.removeSurface(21);
      expect(backend.cpuFrames, isEmpty);
    } finally {
      transport.dispose();
      session.setHostCallbacks(ffi.nullptr);
      session.dispose();
      NativeHeap.free(hcb);
      invokeCallable.close();
    }
  });
}
