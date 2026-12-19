import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  DragAxis,
  MotionClient,
  loadMotionWasm,
  type DecaySpec,
  type RubberBandSpec,
} from '../index.ts';

test('MotionClient.fromWasm + WasmServiceRouter execute live Rust DirectMotionEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_MOTION_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_motion.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(`WASM module not built (${wasmPath}); run cargo xtask module build motion --target wasm32-unknown-unknown`);
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadMotionWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = MotionClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      client.clear();
      const spring = client.springFromDurationBounce(0.5, 0.25);
      assert.ok(spring.stiffness > 0);

      client.animateSpring('x', spring, 0, 100, 0);
      assert.equal(client.hasActive(), true);
      const t1 = client.tick(0.1);
      assert.equal(t1.active, true);
      assert.ok(t1.samples[0].value > 0);

      const tEnd = client.tick(5.0);
      assert.equal(tEnd.active, false);
      assert.deepEqual(tEnd.completed, ['x']);
      const vx = client.value('x');
      assert.ok(vx !== null && Math.abs(vx - 100) < 1e-2);

      const eased = client.evalEasing({ tag: 'CubicBezier', x1: 0.42, y1: 0, x2: 0.58, y2: 1 }, 0.5);
      assert.ok(Math.abs(eased - 0.5) < 1e-3);

      assert.deepEqual(client.computeStagger(5, 40, 0, { tag: 'Center' }), [80, 40, 0, 40, 80]);

      const tl = client.evaluateTimeline(
        [{ track: 'alpha', startMs: 0, durationMs: 200, from: 0, to: 1, easing: { tag: 'Linear' } }],
        100,
      );
      assert.equal(tl.length, 1);
      assert.ok(Math.abs(tl[0].value - 0.5) < 1e-3);

      const decay: DecaySpec = { decelerationPerMs: 0.998, stopVelocityEps: 0.5, maxVelocity: 20_000 };
      assert.ok(client.decayProjectedDistance(decay, 1000) > 400);

      const rb: RubberBandSpec = { c: 0.55, minViewport: 200 };
      const vis = client.evalRubberBand(rb, 100, 400);
      assert.ok(vis > 0 && vis < 100);
      assert.ok(Math.abs(client.evalRubberBandInverse(rb, vis, 400) - 100) < 1e-2);

      client.dragConfigure(
        {
          axis: DragAxis.X,
          bounds: { minX: 0, maxX: 300, minY: 0, maxY: 0 },
          elastic: rb,
          elasticViewport: 400,
          momentum: decay,
          spring,
          snapPointsX: [0, 150, 300],
          snapPointsY: [],
        },
        0,
        0,
      );
      client.dragBegin();
      const upd = client.dragUpdate(120, 0);
      assert.equal(upd.dragging, true);
      const rel = client.dragRelease(600, 0);
      assert.equal(rel.dragging, false);
      assert.equal(rel.settling, true);
      assert.ok(Math.abs(rel.targetX - 300) < 1e-3);
      client.clear();
    }
  } finally {
    loaded.dispose();
  }
});
