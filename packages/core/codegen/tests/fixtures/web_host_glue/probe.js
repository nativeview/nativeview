// Mock hosts of the `glue_fixture` spec, driven by `driver.mjs` through `globalThis.__nvProbe`.
import { DEFAULT_COUNT } from './extra.js';

export function createProbeHost(events, status, config) {
  const state = { inputs: [], kept: null, ret: {}, events, status, config };
  globalThis.__nvProbe = state;
  const pick = (k, fallback) => (k in state.ret ? state.ret[k] : fallback);
  return {
    submit: (_surface, input) => { state.inputs.push(input); },
    keepBytes: (_surface, data) => { state.kept = data; },
    keptSum: () => state.kept.reduce((a, b) => a + b, 0),
    volume: (_surface, v) => v,
    count: () => pick('count', DEFAULT_COUNT),
    configScale: () => config.scale,
    echoMix: (_surface, cfg, list, opt, big) => `${cfg.name}:${cfg.scale}|${list.join(',')}|${String(opt)}|${typeof big}:${String(big)}`,
    reinstallInside: () => globalThis.__nvProbeReinstall(),
    slow: (_surface, settle, _requestId) => settle ? Promise.resolve({ name: 'late', scale: 9 }) : new Promise(() => {}),
    label: () => pick('label', 'ok'),
    maybe: () => pick('maybe', null),
    flag: () => pick('flag', true),
  };
}

export function createNestedHost() {
  globalThis.__nvNestedInner = globalThis.__nvNestedInstall();
  return { ping: () => true };
}

export function createFaultyHost(_events, status) {
  throw Object.assign(new Error('factory failed'), { code: status.Unsupported });
}

export function createBatcherHost() {
  let total = 0;
  return { add: (v) => { total += v; }, total: () => total };
}
