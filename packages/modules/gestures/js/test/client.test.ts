import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  Composition,
  GesturePhase,
  GesturesClient,
  PointerKind,
  PointerPhase,
  TreePriority,
  loadGesturesWasm,
  type GestureSpecNode,
} from '../index.ts';

const defaultFilter = {
  pointerKindsMask: 7,
  buttonMask: 1,
  minPointers: 1,
  maxPointers: 10,
};

test('GesturesClient.fromWasm + WasmServiceRouter execute live Rust DirectGesturesEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_GESTURES_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_gestures.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build gestures --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadGesturesWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = GesturesClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      const arena = client.createArena(800, 600);
      try {
        assert.equal(client.liveArenaCount(), 1);
        assert.equal(client.isIdle(arena), true);
        assert.equal(client.demand(arena, 0n).tag, 'Idle');

        const group: GestureSpecNode = {
          tag: 'Group',
          composition: Composition.Exclusive,
          children: [
            {
              tag: 'Tap',
              config: { count: 2, maxDurationMs: 0, maxDelayMs: 250, maxDistanceDp: 0, maxSpacingDp: 0, filter: defaultFilter },
              handleId: 10,
              relations: [],
            },
            {
              tag: 'Tap',
              config: { count: 1, maxDurationMs: 0, maxDelayMs: 0, maxDistanceDp: 0, maxSpacingDp: 0, filter: defaultFilter },
              handleId: 11,
              relations: [],
            },
          ],
          handleId: 0,
          relations: [],
        };
        const target = client.addTarget(arena, null, TreePriority.Default, group);

        let sawDoubleTap = false;
        const seq: Array<[PointerPhase, bigint]> = [
          [PointerPhase.Down, 10_000n],
          [PointerPhase.Up, 40_000n],
          [PointerPhase.Down, 100_000n],
          [PointerPhase.Up, 130_000n],
        ];
        for (const [phase, ts] of seq) {
          const step = client.onPointer(arena, {
            pointerKind: PointerKind.Touch,
            pointerId: 1,
            phase,
            button: 0,
            buttons: phase === PointerPhase.Down ? 1 : 0,
            x: 120,
            y: 120,
            primary: true,
            modifiersMask: 0,
            timestampUs: ts,
            hitTarget: target,
            scrollPending: false,
          });
          if (step.outcomes.some((o) => o.tag === 'Tap' && o.phase === GesturePhase.End && o.tapCount === 2)) {
            sawDoubleTap = true;
          }
        }
        assert.equal(sawDoubleTap, true);

        const lpTarget = client.addTarget(arena, null, TreePriority.Default, {
          tag: 'LongPress',
          config: { minDurationMs: 400, maxDistanceDp: 10, filter: defaultFilter },
          handleId: 20,
          relations: [],
        });
        const down = client.onPointer(arena, {
          pointerKind: PointerKind.Touch,
          pointerId: 2,
          phase: PointerPhase.Down,
          button: 0,
          buttons: 1,
          x: 200,
          y: 200,
          primary: true,
          modifiersMask: 0,
          timestampUs: 1_000_000n,
          hitTarget: lpTarget,
          scrollPending: false,
        });
        assert.notEqual(down.nextDemand.tag, 'Idle');
        client.tick(arena, 1000n);
        const fired = client.tick(arena, 1450n);
        assert.equal(
          fired.outcomes.some((o) => o.tag === 'LongPress' && o.phase === GesturePhase.Active),
          true,
        );
      } finally {
        arena.close();
      }
      assert.equal(client.liveArenaCount(), 0);
    }
  } finally {
    loaded.dispose();
  }
});
