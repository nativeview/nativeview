import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  FocusDirection,
  RemoteAction,
  TextInputContext,
  TvClient,
  WebTvPlatform,
  loadTvWasm,
  type SpatialFocusNode,
} from '../index.ts';

function makeNode(id: number, x: number, y: number, groupId = 0): SpatialFocusNode {
  return {
    id,
    rect: { x, y, width: 200, height: 120 },
    groupId,
    disabled: false,
    trapsFocus: false,
    nextUp: 0,
    nextDown: 0,
    nextLeft: 0,
    nextRight: 0,
  };
}

test('TvClient.fromWasm + WasmServiceRouter execute live Rust DirectTvEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_TV_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_tv.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(`WASM module not built (${wasmPath}); run cargo xtask module build tv --target wasm32-unknown-unknown`);
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadTvWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = TvClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      client.clear();
      client.registerNodes([makeNode(1, 0, 0, 10), makeNode(2, 240, 0, 20), makeNode(3, 240, 160, 20)]);
      assert.equal(client.setFocus(1), true);

      // EXT-5 FocusOutcome discriminated union
      assert.deepEqual(
        client.handleInput({ action: RemoteAction.MoveRight, timestampUs: 1_000_000n, repeat: false }),
        { tag: 'Moved', value: 2 },
      );
      assert.deepEqual(
        client.handleInput({ action: RemoteAction.MoveRight, timestampUs: 1_005_000n, repeat: true }),
        { tag: 'Throttled' },
      );
      assert.deepEqual(
        client.handleInput({ action: RemoteAction.MoveRight, timestampUs: 2_000_000n, repeat: false }),
        { tag: 'Blocked' },
      );
      assert.deepEqual(
        client.handleInput({ action: RemoteAction.Select, timestampUs: 2_100_000n, repeat: false }),
        { tag: 'Action', value: RemoteAction.Select },
      );

      assert.equal(client.moveFocus(FocusDirection.Down), 3);
      assert.equal(client.lastFocusedInGroup(20), 3);

      const insets = client.overscanForViewport(960, 540, 0.05);
      assert.ok(Math.abs(insets.left - 48) < 1e-3);
      const safe = client.overscanSafeRect(insets, 960, 540);
      assert.ok(Math.abs(safe.width - 864) < 1e-3 && Math.abs(safe.height - 486) < 1e-3);

      assert.equal(
        client.detectWebTvPlatform('Mozilla/5.0 (SMART-TV; Linux; Tizen 7.0)'),
        WebTvPlatform.Tizen,
      );
      assert.equal(
        client.mapWebTvKey(WebTvPlatform.Tizen, {
          key: 'Unidentified',
          code: '',
          keyCode: 10009,
          isComposing: false,
          commandModifier: false,
          textInput: TextInputContext.None,
        }),
        RemoteAction.Back,
      );

      const gp = client.pollGamepad({ pressed: 1 << 15, axisX: 0, axisY: 0 }, 1_000_000n);
      assert.equal(gp.length, 1);
      assert.equal(gp[0].action, RemoteAction.MoveRight);
      client.clear();
    }
  } finally {
    loaded.dispose();
  }
});
