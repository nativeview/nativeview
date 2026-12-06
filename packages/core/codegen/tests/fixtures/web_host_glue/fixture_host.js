// Mock hosts of the `glue_fixture` spec, driven by `driver.mjs` through `globalThis.__nvProbe`.
export function createProbeHost(events, status) {
  const state = { kept: null, ret: {}, events, status };
  globalThis.__nvProbe = state;
  const pick = (k, fallback) => (k in state.ret ? state.ret[k] : fallback);
  return {
    keepBytes: (_surface, data) => { state.kept = data; },
    keptSum: () => state.kept.reduce((a, b) => a + b, 0),
    volume: (_surface, v) => v,
    count: () => pick('count', 7),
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
