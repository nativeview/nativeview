import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  GraphLayoutClient,
  GraphLayoutMethods,
  loadGraphLayoutWasm,
  type GraphInput,
} from '../index.ts';

const NO_PARENT = 0xffffffff;

function sampleGraph(): GraphInput {
  return {
    parents: [NO_PARENT, NO_PARENT, 0, 0, 1],
    orders: [0n, 1n, 10n, 20n, 0n],
    edgeFrom: [2, 3, 2],
    edgeTo: [3, 4, 4],
    edgeKind: [1, 2, 1],
  };
}

test('GraphLayoutClient.fromWasm + WasmServiceRouter execute live Rust DirectGraphLayoutEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_GRAPH_LAYOUT_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_graph_layout.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build graph-layout --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadGraphLayoutWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = GraphLayoutClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      const graph = client.createGraph(sampleGraph());
      try {
        assert.equal(client.liveGraphCount(), 1);
        assert.deepEqual(client.graphStats(graph), { nodeCount: 5, edgeCount: 3, rootCount: 2 });

        const ovParams = client.defaultOverviewParams();
        const layout = client.computeOverview(graph, ovParams);
        assert.equal(layout.pos.length, 5);
        assert.ok(layout.radius[0]! > layout.radius[2]!);

        const digest = client.layoutDigest(layout);
        assert.notEqual(digest, 0n);

        const encoded = client.encodeLayout('ts-demo', layout);
        const decoded = client.decodeLayout(encoded);
        assert.equal(decoded.key, 'ts-demo');
        assert.equal(client.layoutDigest(decoded.layout), digest);

        const corrupt = new Uint8Array(encoded);
        corrupt[0] = (corrupt[0]! ^ 0xff) & 0xff;
        assert.throws(() => client.decodeLayout(corrupt));

        const focParams = client.defaultFocusParams();
        const focus = client.computeFocus(graph, 2, focParams, [1]);
        assert.equal(focus.focus, 2);
        assert.equal(focus.edges.length, 2);
        assert.ok(focus.edges.every((e) => e.kind === 1));

        const nb = client.neighbourhood(graph, 2, 1, 10, [2]);
        assert.deepEqual(nb.nodes, [2]);

        const path = client.shortestPath(graph, 2, 4, true, []);
        assert.ok(path !== null);
        assert.equal(path.length, 2);
        assert.deepEqual(path[0], { node: 2, edge: null });
        assert.deepEqual(path[1], { node: 4, edge: 2 });

        const bundles = client.computeBundles(graph);
        assert.equal(bundles.length, 2);
        assert.equal(bundles[0]!.fromCluster, 0);
        assert.equal(bundles[0]!.toCluster, 1);
      } finally {
        graph.close();
      }
      assert.equal(client.liveGraphCount(), 0);
      assert.throws(() => client.graphStats(graph));
    }

    assert.throws(() => {
      router.invokeSync(GraphLayoutClient.SERVICE_ID, GraphLayoutMethods.createGraph, new Uint8Array([1, 2, 3]));
    });
    assert.throws(() => {
      router.invokeSync(GraphLayoutClient.SERVICE_ID, 9999, new Uint8Array(0));
    });
  } finally {
    loaded.dispose();
  }
});
