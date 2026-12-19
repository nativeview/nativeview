import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  ImageFit,
  ImageSampling,
  MediaFitClient,
  MediaFitMethods,
  ResolvedSampling,
  decodeFramingWire,
  encodeImagePlacementWire,
  encodeScaledDimensionsWire,
  type Framing,
} from '../../js/index.ts';

/**
 * Minimal wire `NvServiceTransport` for standalone execution.
 * In web/WASM apps, call `await loadMediaFitWasm(wasmBytes)` to run the compiled Rust module.
 */
class LocalMediaFitTransport implements NvServiceTransport {
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== MediaFitClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === MediaFitMethods.computePlacement) {
      const r = new _nv.WireReader(request);
      const dx = r.readF32(), dy = r.readF32(), dw = r.readF32(), dh = r.readF32();
      const iw = r.readF32(), ih = r.readF32();
      const framing = decodeFramingWire(r);
      r.requireEnd();
      const scale = Math.max(dw / iw, dh / ih);
      const fw = iw * scale, fh = ih * scale;
      const ix = dx + (dw - fw) * framing.position.x;
      const iy = dy + (dh - fh) * framing.position.y;
      w.putBool(true);
      encodeImagePlacementWire(w, {
        srcX: (dx - ix) / scale, srcY: (dy - iy) / scale,
        srcW: dw / scale, srcH: dh / scale,
        dstX: dx, dstY: dy, dstW: dw, dstH: dh,
        imageX: ix, imageY: iy, imageW: fw, imageH: fh,
      });
      return w.toBytes();
    }
    if (methodId === MediaFitMethods.computeScaledDimensions) {
      const r = new _nv.WireReader(request);
      const nw = r.readU32(), nh = r.readU32(), maxEdge = r.readU32();
      r.requireEnd();
      const height = Math.max(1, Math.floor((nh * maxEdge + Math.floor(nw / 2)) / nw));
      encodeScaledDimensionsWire(w, { width: maxEdge, height });
      return w.toBytes();
    }
    if (methodId === MediaFitMethods.resolveSamplingMode) {
      const r = new _nv.WireReader(request);
      r.readU32();
      const isExact = r.readBool(), isMinifying = r.readBool();
      r.requireEnd();
      const out = isExact
        ? ResolvedSampling.Nearest
        : isMinifying
          ? ResolvedSampling.Trilinear
          : ResolvedSampling.Linear;
      w.putU32(out);
      return w.toBytes();
    }
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function main(): void {
  _nv.NvServiceRegistry.setDefaultTransport(new LocalMediaFitTransport());
  // #region quickstart
  const mediaFit = new MediaFitClient();

  const framing: Framing = {
    fit: ImageFit.Cover,
    position: { x: 0.5, y: 0.5 },
    viewBox: { x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
  };
  const placement = mediaFit.computePlacement(0, 0, 100, 100, 200, 100, framing);
  if (!placement || placement.srcX !== 50 || placement.srcW !== 100) {
    throw new Error('expected Cover placement crop');
  }

  const scaled = mediaFit.computeScaledDimensions(4000, 2000, 512);
  if (scaled.width !== 512 || scaled.height !== 256) {
    throw new Error('expected 512x256 scaled dimensions');
  }

  const sampling = mediaFit.resolveSamplingMode(ImageSampling.Auto, false, true);
  if (sampling !== ResolvedSampling.Trilinear) {
    throw new Error('expected Trilinear sampling');
  }
  // #endregion quickstart
  console.log(`TypeScript MediaFitClient example passed: ${scaled.width}x${scaled.height}`);
}

main();
