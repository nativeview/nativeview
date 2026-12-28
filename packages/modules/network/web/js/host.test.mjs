import test from 'node:test';
import assert from 'node:assert/strict';
import { createNetworkHost } from './host.js';

test('interface and cost changes, offline flaps and teardown', () => {
  const events = new EventTarget();
  const connection = Object.assign(new EventTarget(), { type: 'wifi', saveData: false });
  const nav = { onLine: true, connection };
  Object.defineProperty(globalThis, 'navigator', { value: nav, configurable: true });
  globalThis.window = events;
  const seen = [];
  const host = createNetworkHost({ changed: status => seen.push(status) });
  const initial = host.status();
  assert.equal(initial.online, true);
  assert.strictEqual(host.status(), initial);
  connection.saveData = true;
  connection.dispatchEvent(new Event('change'));
  assert.equal(host.status().constrained, true);
  assert.equal(host.status().metered, false);
  connection.type = 'cellular';
  connection.dispatchEvent(new Event('change'));
  assert.notEqual(initial.link, host.status().link);
  for (const online of [false, false, true]) {
    nav.onLine = online;
    events.dispatchEvent(new Event(online ? 'online' : 'offline'));
  }
  assert.deepEqual(seen.map(s => s.online), [true, true, true, false, true]);
  assert.equal(seen[3].expensive, false);
  host.dispose();
  nav.onLine = false;
  events.dispatchEvent(new Event('offline'));
  assert.equal(seen.length, 5);
});
