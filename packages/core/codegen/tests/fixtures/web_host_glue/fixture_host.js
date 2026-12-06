// Mock hosts of the `glue_fixture` spec, driven by `driver.mjs` through `globalThis.__nvProbe`.
import { DEFAULT_COUNT } from './fixture_extra.js';

export function createProbeHost(events, status, config) {
  const state = { kept: null, ret: {}, events, status, config };
  globalThis.__nvProbe = state;
  const pick = (k, fallback) => (k in state.ret ? state.ret[k] : fallback);
  return {
    keepBytes: (_surface, data) => { state.kept = data; },
    keptSum: () => state.kept.reduce((a, b) => a + b, 0),
    volume: (_surface, v) => v,
    count: () => pick('count', DEFAULT_COUNT),
    configScale: () => config.scale,
    label: () => pick('label', 'ok'),
    maybe: () => pick('maybe', null),
    flag: () => pick('flag', true),
  };
}

export function createFaultyHost(_events, status) {
  throw Object.assign(new Error('factory failed'), { code: status.Unsupported });
}

export function createBatcherHost() {
  let total = 0;
  return { add: (v) => { total += v; }, total: () => total };
}
