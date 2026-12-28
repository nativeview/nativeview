import test from 'node:test';
import assert from 'node:assert/strict';
import { createPermissionsHost } from './host.js';

test('shared camera prompt, one cancelled caller, stopped tracks and revocation', async () => {
  const status = { state: 'prompt', onchange: null };
  let prompts = 0, stopped = 0;
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: {
    permissions: { query: async ({ name }) => {
      assert.equal(name, 'camera');
      return status;
    } },
    mediaDevices: { getUserMedia: async () => {
      prompts++;
      return { getTracks: () => [{ stop() { stopped++ } }] };
    } },
  } });
  const changes = [];
  const host = createPermissionsHost({ changed: (...args) => changes.push(args) },
    { fail: code => new Error(String(code)), Cancelled: -6 });
  const camera = 0;
  const initial = await host.check(camera, 1);
  const a = host.request(camera, 2);
  const b = host.request(camera, 3);
  host.cancel(2);
  await assert.rejects(a, /-6/);
  const granted = await b;
  assert.notEqual(granted, initial);
  assert.equal(prompts, 1);
  assert.equal(stopped, 1);
  status.state = 'denied';
  status.onchange?.();
  assert.notEqual(changes.at(-1)[1], granted);
  host.dispose();
  const n = changes.length;
  status.state = 'prompt';
  status.onchange?.();
  assert.equal(changes.length, n);
});
