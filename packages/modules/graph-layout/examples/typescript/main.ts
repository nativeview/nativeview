import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  GraphLayoutClient,
  GraphLayoutMethods,
  decodeGraphInputWire,
  decodeOverviewParamsWire,
  encodeOverviewLayoutWire,
  encodeOverviewParamsWire,
  encodePathStepWire,
  type GraphInput,
} from '../../js/index.ts';

/**
 * Minimal wire `NvServiceTransport` for standalone execution.
 * In web/WASM apps, call `await loadGraphLayoutWasm(wasmBytes)` to run the compiled Rust module.
 */
class LocalGraphLayoutTransport implements NvServiceTransport {
  private _nextId = 1n;
  private _graphs = new Map<bigint, GraphInput>();

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== GraphLayoutClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === GraphLayoutMethods.createGraph) {
      const r = new _nv.WireReader(request);
      const input = decodeGraphInputWire(r);
      r.requireEnd();
      const id = this._nextId++;
      this._graphs.set(id, input);
      w.putU64(id);
      return w.toBytes();
    }
    if (methodId === GraphLayoutMethods.destroyGraph) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      r.requireEnd();
      if (!this._graphs.delete(id)) {
        throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed handle');
      }
      return new Uint8Array(0);
    }
    if (methodId === GraphLayoutMethods.defaultOverviewParams) {
      encodeOverviewParamsWire(w, {
        leafRadius: 1.0,
        leafGap: 0.8,
        clusterPad: 1.5,
        force: {
          iterations: 300,
          theta: 0.9,
          charge: 0.3,
          linkGap: 5.0,
          gravity: 0.1,
          velocityDecay: 0.4,
          padding: 1.0,
          seed: 1n,
        },
      });
      return w.toBytes();
    }
    if (methodId === GraphLayoutMethods.computeOverview) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      decodeOverviewParamsWire(r);
      r.requireEnd();
      const g = this._graphs.get(id);
      if (!g) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed handle');
      encodeOverviewLayoutWire(w, {
        pos: g.parents.map((_, i) => ({ x: i * 2, y: 0 })),
        radius: g.parents.map((p) => (p === 0xffffffff ? 4 : 1)),
      });
      return w.toBytes();
    }
    if (methodId === GraphLayoutMethods.shortestPath) {
      const r = new _nv.WireReader(request);
      const id = r.readU64();
      const from = r.readU32();
      const to = r.readU32();
      r.readBool();
      const n = r.readU32();
      for (let i = 0; i < n; i++) r.readU32();
      r.requireEnd();
      if (!this._graphs.has(id)) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'closed handle');
      w.putBool(true);
      w.putU32(2);
      encodePathStepWire(w, { node: from, edge: null });
      encodePathStepWire(w, { node: to, edge: 2 });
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
  _nv.NvServiceRegistry.setDefaultTransport(new LocalGraphLayoutTransport());
  // #region quickstart
  const layouts = new GraphLayoutClient();
  const NO_PARENT = 0xffffffff;

  const graph = layouts.createGraph({
    parents: [NO_PARENT, NO_PARENT, 0, 0, 1],
    orders: [0n, 1n, 10n, 20n, 0n],
    edgeFrom: [2, 3, 2],
    edgeTo: [3, 4, 4],
    edgeKind: [1, 2, 1],
  });
  try {
    const params = layouts.defaultOverviewParams();
    const overview = layouts.computeOverview(graph, params);
    if (overview.pos.length !== 5) throw new Error('expected 5 laid-out nodes');

    const path = layouts.shortestPath(graph, 2, 4, true, []);
    if (!path || path.length !== 2) throw new Error('expected 2-step shortest path');
    // #endregion quickstart
    console.log(`TypeScript GraphLayoutClient example passed: ${overview.pos.length} nodes`);
  } finally {
    graph.close();
  }
}

main();
