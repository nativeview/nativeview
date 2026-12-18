import { NvServiceRegistry } from '@nativeview/host';
import {
  GpuSurfaceBackingKind,
  GpuSurfaceClient,
  GpuSurfacePixelFormat,
  type CpuFrameDescriptor,
  type GpuFrameDescriptor,
  type GpuSurfaceCapabilities,
  type GpuSurfaceProvider,
} from '../../js/index.ts';

class DemoGpuSurfaceProvider implements GpuSurfaceProvider {
  readonly frames = new Map<number, CpuFrameDescriptor>();

  capabilities(_surface: bigint): GpuSurfaceCapabilities {
    return {
      supported: true,
      supportsIosurface: false,
      supportsD3d11SharedHandle: false,
      supportsDmabuf: false,
      supportsAhardwareBuffer: false,
      supportsCpuFallback: true,
      preferredBacking: GpuSurfaceBackingKind.CpuBuffer,
      reserved0: 0,
    };
  }

  publishGpuFrame(_surface: bigint, _frame: GpuFrameDescriptor): void {}

  publishCpuFrame(_surface: bigint, frame: CpuFrameDescriptor, _pixels: Uint8Array): void {
    this.frames.set(frame.surfaceId, frame);
  }

  removeSurface(_surface: bigint, surfaceId: number): void {
    this.frames.delete(surfaceId);
  }
}

const provider = new DemoGpuSurfaceProvider();
NvServiceRegistry.registerProvider(GpuSurfaceClient.SERVICE_ID, provider);

try {
  // #region quickstart
  const gpu = new GpuSurfaceClient();

  const caps = gpu.capabilities();
  if (!caps.supported) throw new Error('GpuSurface unsupported');

  const frame: CpuFrameDescriptor = {
    surfaceId: 1,
    width: 2,
    height: 2,
    strideBytes: 8,
    pixelFormat: GpuSurfacePixelFormat.Rgba8,
    reserved0: 0,
    reserved1: 0,
    reserved2: 0,
    frameSeq: 1n,
  };
  const pixels = new Uint8Array(16).fill(0xff);
  gpu.publishCpuFrame(frame, pixels);
  gpu.removeSurface(1);
  // #endregion quickstart

  if (provider.frames.size !== 0) throw new Error('expected frames cleared');
  console.log(`TypeScript GpuSurfaceClient example passed: preferred=${caps.preferredBacking}`);
} finally {
  NvServiceRegistry.clear();
}
