import 'dart:typed_data';

import 'package:nativeview_gpu_canvas_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

final class _DemoGpuSurfaceProvider implements GpuSurfaceLocalProvider {
  final Map<int, CpuFrameDescriptor> frames = {};

  @override
  GpuSurfaceCapabilities capabilities() => const GpuSurfaceCapabilities(
        supported: true,
        supportsIosurface: false,
        supportsD3d11SharedHandle: false,
        supportsDmabuf: false,
        supportsAhardwareBuffer: false,
        supportsCpuFallback: true,
        preferredBacking: GpuSurfaceBackingKind.cpuBuffer,
        reserved0: 0,
      );

  @override
  void publishGpuFrame(GpuFrameDescriptor frame) {}

  @override
  void publishCpuFrame(CpuFrameDescriptor frame, Uint8List pixels) {
    frames[frame.surfaceId] = frame;
  }

  @override
  void removeSurface(int surfaceId) {
    frames.remove(surfaceId);
  }
}

void main() {
  final provider = _DemoGpuSurfaceProvider();
  NvServiceRegistry.registerProvider(
    GpuSurfaceDirectConstants.serviceId,
    provider,
  );
  try {
    // #region quickstart
    final gpu = GpuSurfaceClient();

    final caps = gpu.capabilities();
    if (!caps.supported) return;

    const frame = CpuFrameDescriptor(
      surfaceId: 1,
      width: 2,
      height: 2,
      strideBytes: 8,
      pixelFormat: GpuSurfacePixelFormat.rgba8,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
      frameSeq: 1,
    );
    final pixels = Uint8List.fromList(List<int>.filled(16, 0xFF));
    gpu.publishCpuFrame(frame, pixels);
    gpu.removeSurface(1);
    // #endregion quickstart

    if (provider.frames.isNotEmpty) {
      throw StateError('expected frames to be cleared');
    }
    print('Dart GpuSurfaceClient example passed: preferred=${caps.preferredBacking}');
  } finally {
    NvServiceRegistry.clear();
  }
}
