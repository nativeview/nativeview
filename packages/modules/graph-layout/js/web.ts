import * as _nv from '@nativeview/host';
import {
  GraphHandle,
  GraphLayoutClient,
  GraphLayoutMethods,
  decodeFocusParamsWire,
  decodeGraphInputWire,
  decodeOverviewLayoutWire,
  decodeOverviewParamsWire,
  encodeDecodedOverviewWire,
  encodeEdgeBundleWire,
  encodeFocusLayoutWire,
  encodeFocusParamsWire,
  encodeGraphStatsWire,
  encodeNeighbourhoodWire,
  encodeOverviewLayoutWire,
  encodeOverviewParamsWire,
  encodePathStepWire,
  type GraphLayoutDirectWasmExports,
} from './graph_layout_hybrid.generated.ts';

export * from './graph_layout_hybrid.generated.ts';

export interface LoadedGraphLayoutModule {
  readonly client: GraphLayoutClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

function readU32Vec(r: _nv.WireReader): Array<number> {
  const n = r.readU32();
  if (n > _nv.MAX_WIRE_VEC_ITEMS) throw new _nv.WireCodecError('lenOverflow', String(n));
  const out: Array<number> = [];
  for (let i = 0; i < n; i++) out.push(r.readU32());
  return out;
}

function readHandle(r: _nv.WireReader): GraphHandle {
  const id = r.readU64();
  if (id === 0n) throw new _nv.WireCodecError('invalidHandle', 'zero GraphHandle on wire');
  return new GraphHandle(id);
}

/**
 * Loads the standalone `nativeview_graph_layout.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `GraphLayoutClient.SERVICE_ID` on a shared
 * `WasmServiceRouter`.
 */
export async function loadGraphLayoutWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedGraphLayoutModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as GraphLayoutDirectWasmExports;
  const client = GraphLayoutClient.fromWasm(exports, host);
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
    unregister = router.register(GraphLayoutClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case GraphLayoutMethods.createGraph: {
            const r = new _nv.WireReader(request);
            const input = decodeGraphInputWire(r);
            r.requireEnd();
            const out = client.createGraph(input);
            const w = new _nv.WireWriter();
            w.putU64(out.takeRawValue());
            return w.toBytes();
          }
          case GraphLayoutMethods.destroyGraph: {
            const r = new _nv.WireReader(request);
            const h = readHandle(r);
            r.requireEnd();
            client.destroyGraph(h);
            return new Uint8Array(0);
          }
          case GraphLayoutMethods.graphStats: {
            const r = new _nv.WireReader(request);
            const h = readHandle(r);
            r.requireEnd();
            const out = client.graphStats(h);
            const w = new _nv.WireWriter();
            encodeGraphStatsWire(w, out);
            return w.toBytes();
          }
          case GraphLayoutMethods.liveGraphCount: {
            if (request.length !== 0) throw new _nv.DirectError(_nv.ModStatus.Codec, 'unexpected args');
            const out = client.liveGraphCount();
            const w = new _nv.WireWriter();
            w.putU32(out);
            return w.toBytes();
          }
          case GraphLayoutMethods.defaultOverviewParams: {
            if (request.length !== 0) throw new _nv.DirectError(_nv.ModStatus.Codec, 'unexpected args');
            const out = client.defaultOverviewParams();
            const w = new _nv.WireWriter();
            encodeOverviewParamsWire(w, out);
            return w.toBytes();
          }
          case GraphLayoutMethods.defaultFocusParams: {
            if (request.length !== 0) throw new _nv.DirectError(_nv.ModStatus.Codec, 'unexpected args');
            const out = client.defaultFocusParams();
            const w = new _nv.WireWriter();
            encodeFocusParamsWire(w, out);
            return w.toBytes();
          }
          case GraphLayoutMethods.computeOverview: {
            const r = new _nv.WireReader(request);
            const h = readHandle(r);
            const params = decodeOverviewParamsWire(r);
            r.requireEnd();
            const out = client.computeOverview(h, params);
            const w = new _nv.WireWriter();
            encodeOverviewLayoutWire(w, out);
            return w.toBytes();
          }
          case GraphLayoutMethods.computeFocus: {
            const r = new _nv.WireReader(request);
            const h = readHandle(r);
            const center = r.readU32();
            const params = decodeFocusParamsWire(r);
            const allowed = readU32Vec(r);
            r.requireEnd();
            const out = client.computeFocus(h, center, params, allowed);
            const w = new _nv.WireWriter();
            encodeFocusLayoutWire(w, out);
            return w.toBytes();
          }
          case GraphLayoutMethods.neighbourhood: {
            const r = new _nv.WireReader(request);
            const h = readHandle(r);
            const center = r.readU32();
            const hops = r.readU32();
            const cap = r.readU32();
            const allowed = readU32Vec(r);
            r.requireEnd();
            const out = client.neighbourhood(h, center, hops, cap, allowed);
            const w = new _nv.WireWriter();
            encodeNeighbourhoodWire(w, out);
            return w.toBytes();
          }
          case GraphLayoutMethods.shortestPath: {
            const r = new _nv.WireReader(request);
            const h = readHandle(r);
            const from = r.readU32();
            const to = r.readU32();
            const directed = r.readBool();
            const allowed = readU32Vec(r);
            r.requireEnd();
            const out = client.shortestPath(h, from, to, directed, allowed);
            const w = new _nv.WireWriter();
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              w.putU32(out.length);
              for (const step of out) encodePathStepWire(w, step);
            }
            return w.toBytes();
          }
          case GraphLayoutMethods.computeBundles: {
            const r = new _nv.WireReader(request);
            const h = readHandle(r);
            r.requireEnd();
            const out = client.computeBundles(h);
            const w = new _nv.WireWriter();
            w.putU32(out.length);
            for (const b of out) encodeEdgeBundleWire(w, b);
            return w.toBytes();
          }
          case GraphLayoutMethods.encodeLayout: {
            const r = new _nv.WireReader(request);
            const key = r.readStr();
            const layout = decodeOverviewLayoutWire(r);
            r.requireEnd();
            return client.encodeLayout(key, layout);
          }
          case GraphLayoutMethods.decodeLayout: {
            const out = client.decodeLayout(request);
            const w = new _nv.WireWriter();
            encodeDecodedOverviewWire(w, out);
            return w.toBytes();
          }
          case GraphLayoutMethods.layoutDigest: {
            const r = new _nv.WireReader(request);
            const layout = decodeOverviewLayoutWire(r);
            r.requireEnd();
            const out = client.layoutDigest(layout);
            const w = new _nv.WireWriter();
            w.putU64(out);
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown graph-layout method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
