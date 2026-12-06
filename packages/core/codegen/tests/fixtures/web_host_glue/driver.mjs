import { readFileSync } from 'node:fs';
const listeners = {};
let systemText = 'from-system';
let readMode = 'ok';
globalThis.window = { addEventListener: (t, f) => { listeners[t] = f; }, getSelection: () => '' };
globalThis.document = { activeElement: null };
globalThis.HTMLInputElement = class {}; globalThis.HTMLTextAreaElement = class {};
Object.defineProperty(globalThis, 'navigator', { value: { clipboard: {
  readText: async () => { if (readMode === 'deny') throw Object.assign(new Error('x'), { name: 'NotAllowedError' }); if (readMode === 'hang') return new Promise(() => {}); return systemText; },
  writeText: async (t) => { if (t === 'fail') throw Object.assign(new Error('x'), { name: 'DataError' }); systemText = t; },
} }, configurable: true });
const m = await import('./pkg/nv_glue_e2e.js');
m.initSync({ module: readFileSync(new URL('./pkg/nv_glue_e2e_bg.wasm', import.meta.url)) });
const tick = () => new Promise((r) => setTimeout(r, 0));
const ok = (c, msg) => { if (!c) { console.log('FAIL', msg); process.exitCode = 1; } };
ok(m.clip_read() === 'Ok(None)', 'empty read ' + m.clip_read());
ok(m.clip_has() === 'Ok(false)', 'has false');
ok(m.clip_write('héllo 🚀') === 0, 'write');
ok(m.clip_read() === 'Ok(Some("héllo 🚀"))', 'read back ' + m.clip_read());
ok(m.clip_has() === 'Ok(true)', 'has true');
ok(m.clip_write('a\0b') === -4, 'NUL -> InvalidArg');
listeners.paste({ clipboardData: { getData: () => 'pasted' } });
ok(m.clip_read() === 'Ok(Some("pasted"))', 'paste listener');
const id = m.clip_read_async();
ok(typeof id === 'number' && m.pending() === 1, 'async pending');
await tick();
readMode = 'deny'; m.clip_read_async(); await tick();
readMode = 'hang'; const hung = m.clip_read_async(); m.clip_cancel(hung); await tick();
m.clip_write_async('fail'); await tick();
m.clip_write_async('w2'); await tick();
ok(m.pending() === 0, 'no pending after settle/cancel: ' + m.pending());
const log = m.take_log();
console.log(log.join('\n'));
ok(log[0] === 'read_async Ok(Some("héllo 🚀"))', 'async read returns the text written through navigator.clipboard');
ok(log[1] === 'read_async Err(PermissionDenied)', 'async deny');
ok(log[2] === 'read_async Err(Cancelled)', 'cancel');
ok(log[3] === 'write_async Err(IoError)', 'write fail');
ok(log[4] === 'write_async Ok(())', 'write ok');
m.env_install();
console.log(m.env_theme()); console.log(m.env_locale());
ok(m.env_theme().includes('accent_rgba: 287454020') && m.env_theme().includes('Dark'), 'struct + enum');
ok(m.env_locale().includes('Europe/Zurich') && m.env_locale().includes('uses_24h_clock: true'), 'string struct');
globalThis.__nvLocaleFail = true; ok(m.env_locale() === 'Err(NotFound)', 'thrown code');
const env = globalThis.__nvEnv;
ok(env.emit({ colorScheme: 1, contrast: 0, reducedMotion: false, reducedTransparency: true, accentRgba: 5, fontScaleX1000: 1000, scaleFactorX100: 100 }) === 0, 'event delivered');
ok(env.emit({ colorScheme: 9 }) === env.status.Codec, 'bad event -> Codec');
env.setTheme({ colorScheme: 7, contrast: 0, reducedMotion: false, reducedTransparency: false, accentRgba: 0, fontScaleX1000: 0, scaleFactorX100: 0 });
ok(m.env_theme() === 'Err(Codec)', 'bad enum -> Codec: ' + m.env_theme());
env.setTheme({ colorScheme: 1, contrast: 0, reducedMotion: false, reducedTransparency: false, accentRgba: -1, fontScaleX1000: 0, scaleFactorX100: 0 });
ok(m.env_theme() === 'Err(Codec)', 'u32 range -> Codec');
console.log(m.take_log().join('\n'));
// ---- review hardening ----
ok(m.probe_keep_then_overwrite() === 'Ok(10)', 'host-kept bytes are a copy: ' + m.probe_keep_then_overwrite());
ok(m.probe_volume(0.1) === 'Ok(0.1)', 'f32 0.1 round-trips: ' + m.probe_volume(0.1));
ok(m.probe_volume(5) === 'Ok(1.0)', 'the Rust contract transforms arguments before JS: ' + m.probe_volume(5));
ok(m.probe_config_scale() === 'Ok(3)', 'web_config reaches the factory: ' + m.probe_config_scale());
ok(m.probe_returns() === 'Ok(7)|Ok("ok")|Ok(None)|Ok(true)', 'well-typed returns: ' + m.probe_returns());
const probe = globalThis.__nvProbe;
probe.ret = { count: 300, label: 42, maybe: '1', flag: Promise.resolve(true) };
ok(m.probe_returns() === 'Err(Codec)|Err(Codec)|Err(Codec)|Err(Codec)', 'wrong-typed returns are Codec: ' + m.probe_returns());
probe.ret = { count: undefined, label: 'a\uD800b', maybe: 3.5, flag: 1 };
ok(m.probe_returns() === 'Err(Codec)|Err(Codec)|Err(Codec)|Err(Codec)', 'undefined / lone surrogate / fraction / 1 are Codec: ' + m.probe_returns());
probe.ret = {};
ok(probe.events.changed(5n, 9) === 0, 'surface-scoped event delivered');
ok(probe.events.changed(5n, -1) === probe.status.Codec, 'event arg validated');
ok(m.faulty_ping() === 'Err(Unsupported)', 'throwing factory -> its code, no unwind: ' + m.faulty_ping());
ok(m.batch_total() === 'Ok(())|Ok(42)', 'batchable host executes per op: ' + m.batch_total());
const evLog = m.take_log().join('|');
ok(evLog.includes('event 1'), 'surface event recorded: ' + evLog);

globalThis.__nvLocaleFail = false;
m.clip_write('x');
env.setTheme({ colorScheme: 2, contrast: 1, reducedMotion: true, reducedTransparency: false, accentRgba: 0x11223344, fontScaleX1000: 1250, scaleFactorX100: 200 });
const N = 200_000;
const perCall = (f) => {
  f(N);
  const t0 = process.hrtime.bigint();
  ok(f(N) === N, 'loop result');
  return Number(process.hrtime.bigint() - t0) / N;
};
const rows = [
  ['has_text: generated glue', perCall(m.glue_has_loop)],
  ['has_text: hand-written inline_js', perCall(m.inline_has_loop)],
  ['7-field struct: generated (nv_rd_ reader)', perCall(m.glue_theme_loop)],
  ['7-field struct: hand-flattened slice', perCall(m.flat_theme_loop)],
];
for (const [k, v] of rows) console.log(`BENCH ${k}: ${v.toFixed(1)} ns/call`);
await (await import('./app_scene.mjs')).runAppScene(m, ok);
console.log(process.exitCode ? 'E2E_FAIL' : 'E2E_OK');
