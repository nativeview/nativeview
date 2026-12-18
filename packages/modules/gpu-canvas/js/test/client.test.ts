import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  DirectError,
  ModStatus,
  NvServiceRegistry,
  WireReader,
  WireWriter,
  type NvRawHostEvent,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  GpuSurfaceBackingKind,
  GpuSurfaceClient,
  GpuSurfaceMethods,
  GpuSurfacePixelFormat,
  decodeCpuFrameDescriptorWire,
  decodeGpuFrameDescriptorWire,
  encodeGpuSurfaceCapabilitiesWire,
  type CpuFrameDescriptor,
  type GpuFrameDescriptor,
  type GpuSurfaceCapabilities,
  type GpuSurfaceProvider,
} from '../index.ts';

class MemoryGpuSurfaceProvider implements GpuSurfaceProvider {
  readonly cpuFrames = new Map<number, { frame: CpuFrameDescriptor; pixels: Uint8Array }>();
  readonly gpuFrames = new Map<number, GpuFrameDescriptor>();
  readonly removedSurfaces: number[] = [];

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

  publishGpuFrame(_surface: bigint, frame: GpuFrameDescriptor): void {
    if (frame.surfaceId === 0 || frame.width === 0 || frame.height === 0) {
      throw new DirectError(ModStatus.InvalidArg, 'invalid GPU frame descriptor');
    }
    if (frame.backingKind !== GpuSurfaceBackingKind.CpuBuffer) {
      throw new DirectError(ModStatus.Unsupported, 'GPU handle import unsupported on web');
    }
    this.gpuFrames.set(frame.surfaceId, frame);
  }

  publishCpuFrame(_surface: bigint, frame: CpuFrameDescriptor, pixels: Uint8Array): void {
    if (frame.surfaceId === 0 || frame.width === 0 || frame.height === 0) {
      throw new DirectError(ModStatus.InvalidArg, 'invalid CPU frame descriptor');
    }
    if (frame.strideBytes < frame.width * 4 || pixels.byteLength < frame.strideBytes * frame.height) {
      throw new DirectError(ModStatus.InvalidArg, 'pixel buffer shorter than stride * height');
    }
    this.cpuFrames.set(frame.surfaceId, { frame, pixels: new Uint8Array(pixels) });
  }

  removeSurface(_surface: bigint, surfaceId: number): void {
    if (surfaceId === 0) {
      throw new DirectError(ModStatus.InvalidArg, 'surfaceId must be non-zero');
    }
    this.cpuFrames.delete(surfaceId);
    this.gpuFrames.delete(surfaceId);
    this.removedSurfaces.push(surfaceId);
  }
}

class WireGpuSurfaceTransport implements NvServiceTransport {
  readonly backend = new MemoryGpuSurfaceProvider();

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== GpuSurfaceClient.SERVICE_ID) {
      throw new DirectError(ModStatus.Unsupported, 'wrong service');
    }
    switch (methodId) {
      case GpuSurfaceMethods.capabilities: {
        const w = new WireWriter();
        encodeGpuSurfaceCapabilitiesWire(w, this.backend.capabilities(0n));
        return w.toBytes();
      }
      case GpuSurfaceMethods.publishGpuFrame: {
        const r = new WireReader(request);
        const frame = decodeGpuFrameDescriptorWire(r);
        r.requireEnd();
        this.backend.publishGpuFrame(0n, frame);
        return new Uint8Array(0);
      }
      case GpuSurfaceMethods.publishCpuFrame: {
        const r = new WireReader(request);
        const frame = decodeCpuFrameDescriptorWire(r);
        const pixels = r.readBytes();
        r.requireEnd();
        this.backend.publishCpuFrame(0n, frame, pixels);
        return new Uint8Array(0);
      }
      case GpuSurfaceMethods.removeSurface: {
        const r = new WireReader(request);
        const sid = r.readU32();
        r.requireEnd();
        this.backend.removeSurface(0n, sid);
        return new Uint8Array(0);
      }
      default:
        throw new DirectError(ModStatus.Unsupported, 'unknown method');
    }
  }

  async invokeAsync(): Promise<Uint8Array> {
    throw new DirectError(ModStatus.Unsupported, 'no async methods');
  }

  async *events(_serviceId: number, _signal?: AbortSignal): AsyncIterable<NvRawHostEvent> {}
}

test('GpuSurfaceClient default registry and in-process provider', () => {
  NvServiceRegistry.clear();
  try {
    assert.throws(() => new GpuSurfaceClient().capabilities(), DirectError);

    const provider = new MemoryGpuSurfaceProvider();
    NvServiceRegistry.registerProvider(GpuSurfaceClient.SERVICE_ID, provider);

    const client = new GpuSurfaceClient();
    const caps = client.capabilities();
    assert.equal(caps.supported, true);
    assert.equal(caps.supportsCpuFallback, true);
    assert.equal(caps.preferredBacking, GpuSurfaceBackingKind.CpuBuffer);

    const frame: CpuFrameDescriptor = {
      surfaceId: 7,
      width: 2,
      height: 2,
      strideBytes: 8,
      pixelFormat: GpuSurfacePixelFormat.Rgba8,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
      frameSeq: 1n,
    };
    const pixels = new Uint8Array(16).fill(0xab);
    client.publishCpuFrame(frame, pixels);
    assert.equal(provider.cpuFrames.get(7)?.frame.frameSeq, 1n);

    assert.throws(
      () =>
        client.publishGpuFrame({
          surfaceId: 7,
          width: 16,
          height: 16,
          strideBytes: 64,
          backingKind: GpuSurfaceBackingKind.Iosurface,
          pixelFormat: GpuSurfacePixelFormat.Bgra8,
          flags: 0,
          reserved: 0,
          frameSeq: 2n,
          rawHandle: 0n,
          auxHandle: 0n,
        }),
      (err: unknown) => err instanceof DirectError && err.code === ModStatus.Unsupported,
    );

    client.removeSurface(7);
    assert.equal(provider.cpuFrames.size, 0);
    assert.deepEqual(provider.removedSurfaces, [7]);
  } finally {
    NvServiceRegistry.clear();
  }
});

test('GpuSurfaceClient wire transport round-trip and error propagation', () => {
  const tx = new WireGpuSurfaceTransport();
  const client = GpuSurfaceClient.fromTransport(tx);

  assert.equal(client.capabilities().supported, true);

  client.publishCpuFrame(
    {
      surfaceId: 12,
      width: 2,
      height: 2,
      strideBytes: 8,
      pixelFormat: GpuSurfacePixelFormat.Bgra8,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
      frameSeq: 5n,
    },
    new Uint8Array(16).fill(0x55),
  );
  assert.equal(tx.backend.cpuFrames.get(12)?.frame.frameSeq, 5n);

  assert.throws(
    () => client.removeSurface(0),
    (err: unknown) => err instanceof DirectError && err.code === ModStatus.InvalidArg,
  );
  client.removeSurface(12);
  assert.equal(tx.backend.cpuFrames.size, 0);
});
