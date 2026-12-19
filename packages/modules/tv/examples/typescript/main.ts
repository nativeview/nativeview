import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  RemoteAction,
  TvClient,
  TvMethods,
  decodeRemoteInputWire,
  decodeTvOverscanInsetsWire,
  encodeFocusOutcomeWire,
  encodeSpatialRectWire,
  encodeTvOverscanInsetsWire,
} from '../../js/index.ts';

class LocalTvTransport implements NvServiceTransport {
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== TvClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === TvMethods.registerNodes) return new Uint8Array(0);
    if (methodId === TvMethods.setFocus) {
      w.putBool(true);
      return w.toBytes();
    }
    if (methodId === TvMethods.handleInput) {
      const r = new _nv.WireReader(request);
      const inp = decodeRemoteInputWire(r);
      r.requireEnd();
      encodeFocusOutcomeWire(
        w,
        inp.action === RemoteAction.MoveRight
          ? { tag: 'Moved', value: 2 }
          : { tag: 'Action', value: inp.action },
      );
      return w.toBytes();
    }
    if (methodId === TvMethods.overscanForViewport) {
      const r = new _nv.WireReader(request);
      const width = r.readF32(), height = r.readF32(), ratio = r.readF32();
      r.requireEnd();
      encodeTvOverscanInsetsWire(w, {
        top: height * ratio, right: width * ratio, bottom: height * ratio, left: width * ratio,
      });
      return w.toBytes();
    }
    if (methodId === TvMethods.overscanSafeRect) {
      const r = new _nv.WireReader(request);
      const ins = decodeTvOverscanInsetsWire(r);
      const width = r.readF32(), height = r.readF32();
      r.requireEnd();
      encodeSpatialRectWire(w, {
        x: ins.left, y: ins.top, width: width - ins.left - ins.right, height: height - ins.top - ins.bottom,
      });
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
  _nv.NvServiceRegistry.setDefaultTransport(new LocalTvTransport());
  // #region quickstart
  const tv = new TvClient();

  tv.registerNodes([
    { id: 1, rect: { x: 0, y: 0, width: 200, height: 120 }, groupId: 0, disabled: false, trapsFocus: false, nextUp: 0, nextDown: 0, nextLeft: 0, nextRight: 0 },
    { id: 2, rect: { x: 240, y: 0, width: 200, height: 120 }, groupId: 0, disabled: false, trapsFocus: false, nextUp: 0, nextDown: 0, nextLeft: 0, nextRight: 0 },
  ]);
  if (!tv.setFocus(1)) throw new Error('setFocus failed');

  const outcome = tv.handleInput({ action: RemoteAction.MoveRight, timestampUs: 1_000_000n, repeat: false });
  if (outcome.tag !== 'Moved' || outcome.value !== 2) {
    throw new Error('expected Moved(2)');
  }

  const insets = tv.overscanForViewport(960, 540, 0.05);
  const safe = tv.overscanSafeRect(insets, 960, 540);
  if (Math.abs(safe.width - 864) > 1e-3 || Math.abs(safe.height - 486) > 1e-3) {
    throw new Error('unexpected safe rect');
  }
  // #endregion quickstart
  console.log(`TypeScript TvClient example passed: safe=${safe.width}x${safe.height}`);
}

main();
