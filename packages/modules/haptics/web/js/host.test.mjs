// Behaviour of `host.js` on Node with a stubbed `navigator.vibrate` (run by
// `nativeview-codegen`'s `web_host_js_typecheck`); the Rust <-> JS boundary itself is covered on
// real `wasm-bindgen` output by `hybrid_web_host_glue`.
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';

import { createHapticsHost } from './host.js';
import { NvHapticsWebPolicy } from './nv_haptics_web_policy.generated.js';

// The `fail` of the generated status table: an `Error` carrying `code`.
const status = Object.freeze({
  Unsupported: -2,
  InvalidArg: -4,
  fail: (code, message) => Object.assign(new Error(message), { code }),
});
const original = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
/** @param {unknown} value */
const setNavigator = (value) => Object.defineProperty(globalThis, 'navigator', { value, configurable: true, writable: true });
/** @param {(pattern: number[]) => unknown} vibrate */
const stub = (vibrate) => {
  const calls = [];
  setNavigator({ vibrate: (p) => { calls.push(Array.from(p)); return vibrate(p); } });
  return calls;
};
const code = (fn) => {
  try {
    fn();
  } catch (e) {
    assert.ok(e instanceof Error, 'hosts throw Errors');
    return e.code;
  }
  return 0;
};

afterEach(() => (original ? Object.defineProperty(globalThis, 'navigator', original) : delete globalThis.navigator));

test('every style plays its single-sourced PWM pattern', () => {
  const calls = stub(() => true);
  const host = createHapticsHost(undefined, status);
  for (const s of [1, 2, 3, 4, 5]) assert.equal(code(() => host.impact(s)), 0);
  for (const k of [1, 2, 3]) assert.equal(code(() => host.notification(k)), 0);
  assert.equal(code(() => host.selection()), 0);
  for (const k of [1, 2, 3]) assert.equal(code(() => host.interaction(k)), 0);
  assert.deepEqual(calls, [
    Array.from(NvHapticsWebPolicy.impactLightMs),
    Array.from(NvHapticsWebPolicy.impactMediumMs),
    Array.from(NvHapticsWebPolicy.impactHeavyMs),
    Array.from(NvHapticsWebPolicy.impactSoftMs),
    Array.from(NvHapticsWebPolicy.impactRigidMs),
    Array.from(NvHapticsWebPolicy.notificationSuccessMs),
    Array.from(NvHapticsWebPolicy.notificationWarningMs),
    Array.from(NvHapticsWebPolicy.notificationErrorMs),
    Array.from(NvHapticsWebPolicy.selectionMs),
    Array.from(NvHapticsWebPolicy.interactionToggleOnMs),
    Array.from(NvHapticsWebPolicy.interactionToggleOffMs),
    Array.from(NvHapticsWebPolicy.interactionLongPressMs),
  ]);
});

test('prepare checks vibrate availability without vibrating', () => {
  const calls = stub(() => true);
  const host = createHapticsHost(undefined, status);
  for (let s = 1; s <= 12; s += 1) assert.equal(code(() => host.prepare(s)), 0);
  assert.deepEqual(calls, [], 'prepare must never trigger a vibration');
  setNavigator({});
  assert.equal(code(() => host.prepare(1)), status.Unsupported);
});

test('a refused, throwing or missing Vibration API is Unsupported', () => {
  const host = createHapticsHost(undefined, status);
  stub(() => false);
  assert.equal(code(() => host.selection()), status.Unsupported);
  stub(() => { throw new DOMException('blocked', 'NotAllowedError'); });
  assert.equal(code(() => host.notification(3)), status.Unsupported);
  for (const nav of [{}, { vibrate: 1 }, null, undefined]) {
    setNavigator(nav);
    assert.equal(code(() => host.impact(1)), status.Unsupported, `navigator = ${JSON.stringify(nav)}`);
    assert.equal(code(() => host.interaction(1)), status.Unsupported, `navigator = ${JSON.stringify(nav)}`);
  }
  stub(() => true);
  assert.equal(code(() => host.impact(1)), 0, 'recovers once the API answers');
});

test('the Unsupported error is built once, not per call', () => {
  setNavigator({});
  const host = createHapticsHost(undefined, status);
  let first;
  let second;
  try { host.selection(); } catch (e) { first = e; }
  try { host.impact(2); } catch (e) { second = e; }
  assert.equal(first, second);
});

test('an unknown discriminant is InvalidArg and never vibrates', () => {
  const calls = stub(() => true);
  const host = createHapticsHost(undefined, status);
  for (const bad of [0, 6, -1, 1.5, undefined]) assert.equal(code(() => host.impact(/** @type {any} */ (bad))), status.InvalidArg);
  for (const bad of [0, 4]) assert.equal(code(() => host.notification(/** @type {any} */ (bad))), status.InvalidArg);
  for (const bad of [0, 4]) assert.equal(code(() => host.interaction(/** @type {any} */ (bad))), status.InvalidArg);
  for (const bad of [0, 13, 1.5, undefined]) assert.equal(code(() => host.prepare(/** @type {any} */ (bad))), status.InvalidArg);
  assert.deepEqual(calls, []);
});

test('a vibrate that mutates its argument cannot corrupt the pattern table', () => {
  setNavigator({ vibrate: (p) => { p[0] = 999; return true; } });
  const host = createHapticsHost(undefined, status);
  assert.equal(code(() => host.selection()), status.Unsupported, 'a mutating polyfill fails on the frozen pattern');
  const calls = stub(() => true);
  host.selection();
  assert.deepEqual(calls, [Array.from(NvHapticsWebPolicy.selectionMs)]);
});
