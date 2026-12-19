import * as _nv from '@nativeview/host';
import {
  FocusDirection,
  RemoteAction,
  TextInputContext,
  TvClient,
  TvMethods,
  WebTvPlatform,
  decodeFocusDirectionWire,
  decodeGamepadFrameWire,
  decodeRemoteInputWire,
  decodeScrollRegionWire,
  decodeSpatialFocusNodeWire,
  decodeSpatialRectWire,
  decodeTvOverscanInsetsWire,
  decodeWebKeyInputWire,
  decodeWebTvPlatformWire,
  encodeFocusOutcomeWire,
  encodeRemoteInputWire,
  encodeScrollAdjustmentWire,
  encodeSpatialRectWire,
  encodeTvOverscanInsetsWire,
  type TvDirectWasmExports,
} from '../web/ts/tv_hybrid.generated.ts';

export * from '../web/ts/tv_hybrid.generated.ts';

export interface LoadedTvModule {
  readonly client: TvClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_tv.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost`, and optionally registers `TvClient.SERVICE_ID` on a shared
 * `WasmServiceRouter` so `TvClient.fromTransport(router)` and `TvClient.fromWasm(...)`
 * execute the exact same Rust `DirectTvEngine`.
 */
export async function loadTvWasm(
  source: _nv.WasmModuleSource,
  router: _nv.WasmServiceRouter | null = _nv.getDefaultWasmRouter(),
): Promise<LoadedTvModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as TvDirectWasmExports;
  const client = TvClient.fromWasm(exports, host);
  let unregister: (() => void) | null = null;
  let disposed = false;

  const dispose = (): void => {
    if (disposed) return;
    disposed = true;
    const unreg = unregister;
    unregister = null;
    if (unreg) {
      unreg();
    } else {
      client.dispose();
    }
  };

  if (router) {
    unregister = router.register(TvClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        const w = new _nv.WireWriter();
        switch (methodId) {
          case TvMethods.setWrapAxis: {
            const r = new _nv.WireReader(request);
            const wrap = r.readBool();
            r.requireEnd();
            client.setWrapAxis(wrap);
            return new Uint8Array(0);
          }
          case TvMethods.wrapAxis: {
            w.putBool(client.wrapAxis());
            return w.toBytes();
          }
          case TvMethods.setViewport: {
            const r = new _nv.WireReader(request);
            const vp = r.readBool() ? decodeSpatialRectWire(r) : null;
            r.requireEnd();
            client.setViewport(vp);
            return new Uint8Array(0);
          }
          case TvMethods.registerNodes: {
            const r = new _nv.WireReader(request);
            const n = r.readU32();
            const nodes = [];
            for (let i = 0; i < n; i++) nodes.push(decodeSpatialFocusNodeWire(r));
            r.requireEnd();
            client.registerNodes(nodes);
            return new Uint8Array(0);
          }
          case TvMethods.replaceNodes: {
            const r = new _nv.WireReader(request);
            const n = r.readU32();
            const nodes = [];
            for (let i = 0; i < n; i++) nodes.push(decodeSpatialFocusNodeWire(r));
            r.requireEnd();
            client.replaceNodes(nodes);
            return new Uint8Array(0);
          }
          case TvMethods.unregisterNode: {
            const r = new _nv.WireReader(request);
            const id = r.readU32();
            r.requireEnd();
            w.putBool(client.unregisterNode(id));
            return w.toBytes();
          }
          case TvMethods.clear: {
            client.clear();
            return new Uint8Array(0);
          }
          case TvMethods.focused: {
            const cur = client.focused();
            if (cur === null) w.putBool(false);
            else { w.putBool(true); w.putU32(cur); }
            return w.toBytes();
          }
          case TvMethods.setFocus: {
            const r = new _nv.WireReader(request);
            const id = r.readU32();
            r.requireEnd();
            w.putBool(client.setFocus(id));
            return w.toBytes();
          }
          case TvMethods.clearFocus: {
            client.clearFocus();
            return new Uint8Array(0);
          }
          case TvMethods.moveFocus: {
            const r = new _nv.WireReader(request);
            const dir = decodeFocusDirectionWire(r);
            r.requireEnd();
            const next = client.moveFocus(dir);
            if (next === null) w.putBool(false);
            else { w.putBool(true); w.putU32(next); }
            return w.toBytes();
          }
          case TvMethods.handleInput: {
            const r = new _nv.WireReader(request);
            const inp = decodeRemoteInputWire(r);
            r.requireEnd();
            encodeFocusOutcomeWire(w, client.handleInput(inp));
            return w.toBytes();
          }
          case TvMethods.lastFocusedInGroup: {
            const r = new _nv.WireReader(request);
            const gid = r.readU32();
            r.requireEnd();
            const last = client.lastFocusedInGroup(gid);
            if (last === null) w.putBool(false);
            else { w.putBool(true); w.putU32(last); }
            return w.toBytes();
          }
          case TvMethods.computeScrollIntoView: {
            const r = new _nv.WireReader(request);
            const nodeId = r.readU32();
            const region = decodeScrollRegionWire(r);
            r.requireEnd();
            const adj = client.computeScrollIntoView(nodeId, region);
            if (adj === null) w.putBool(false);
            else { w.putBool(true); encodeScrollAdjustmentWire(w, adj); }
            return w.toBytes();
          }
          case TvMethods.overscanForViewport: {
            const r = new _nv.WireReader(request);
            const width = r.readF32(), height = r.readF32(), ratio = r.readF32();
            r.requireEnd();
            encodeTvOverscanInsetsWire(w, client.overscanForViewport(width, height, ratio));
            return w.toBytes();
          }
          case TvMethods.overscanSafeRect: {
            const r = new _nv.WireReader(request);
            const insets = decodeTvOverscanInsetsWire(r);
            const width = r.readF32(), height = r.readF32();
            r.requireEnd();
            encodeSpatialRectWire(w, client.overscanSafeRect(insets, width, height));
            return w.toBytes();
          }
          case TvMethods.detectWebTvPlatform: {
            w.putU32(client.detectWebTvPlatform(_nv.decodeUtf8Strict(request)));
            return w.toBytes();
          }
          case TvMethods.mapWebTvKey: {
            const r = new _nv.WireReader(request);
            const plat = decodeWebTvPlatformWire(r);
            const inp = decodeWebKeyInputWire(r);
            r.requireEnd();
            const act = client.mapWebTvKey(plat, inp);
            if (act === null) w.putBool(false);
            else { w.putBool(true); w.putU32(act); }
            return w.toBytes();
          }
          case TvMethods.pollGamepad: {
            const r = new _nv.WireReader(request);
            const frame = decodeGamepadFrameWire(r);
            const nowUs = r.readU64();
            r.requireEnd();
            const events = client.pollGamepad(frame, nowUs);
            w.putU32(events.length);
            for (const ev of events) encodeRemoteInputWire(w, ev);
            return w.toBytes();
          }
          case TvMethods.resetGamepad: {
            client.resetGamepad();
            return new Uint8Array(0);
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown tv method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}

export { FocusDirection, RemoteAction, TextInputContext, WebTvPlatform };
