import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  MathClient,
  MathDisplayMode,
  MathMethods,
  loadMathWasm,
  type MathSvgConfig,
} from '../index.ts';

test('MathClient.fromWasm + WasmServiceRouter execute live Rust DirectMathEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_MATH_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_math.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build math --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadMathWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = MathClient.fromTransport(router);

  try {
    const cfg: MathSvgConfig = {
      display: MathDisplayMode.Display,
      fontSize: 20.0,
      color: '#1e293b',
      padding: 4.0,
    };

    for (const client of [direct, routed]) {
      const rendered = client.texToSvg(String.raw`x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}`, cfg);
      assert.ok(rendered.svg.startsWith('<svg '));
      assert.ok(rendered.svg.endsWith('</svg>'));
      assert.ok(rendered.width > 0 && rendered.height > 0 && rendered.baseline > 0);
      assert.ok(rendered.spoken.includes('square root of'));
      assert.equal(rendered.diagnostics.length, 0);

      const inlineRendered = client.texToSvg(String.raw`\frac{a}{b}`, {
        ...cfg,
        display: MathDisplayMode.Inline,
      });
      const displayRendered = client.texToSvg(String.raw`\frac{a}{b}`, cfg);
      assert.ok(inlineRendered.height <= displayRendered.height);

      const spoken = client.texToSpokenText(String.raw`e^{i\pi} + 1 = 0`);
      assert.ok(spoken.includes('pi'));

      assert.deepEqual(client.validateTex(String.raw`\sum_{i=1}^{n} i^2`), []);
      const bad = client.validateTex(String.raw`\frac{1`);
      assert.ok(bad.length > 0);
    }

    assert.throws(() => {
      router.invokeSync(MathClient.SERVICE_ID, MathMethods.texToSvg, new Uint8Array([0xff, 0xff]));
    });
    assert.throws(() => {
      router.invokeSync(MathClient.SERVICE_ID, 9999, new Uint8Array(0));
    });
  } finally {
    loaded.dispose();
  }
});
