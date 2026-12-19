import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  createSystemEnvHost,
  encodeLocaleSnapshotWire,
  encodeRawThemeSnapshotWire,
  RawColorScheme,
  RawContrastLevel,
  SystemEnvClient,
  SystemEnvEvents,
  SystemEnvMethods,
  TextDirection,
  type HybridSystemEnvEvents,
  type LocaleSnapshot,
  type RawThemeSnapshot,
} from '../index.ts';

/**
 * In-memory wire-level `NvServiceTransport` backed by `NvEventChannel` with retained-event replay,
 * configurable bounded buffering (`maxBuffer`), multi-subscriber fan-out, and dispose accounting.
 */
class MemorySystemEnvTransport implements NvServiceTransport {
  theme: RawThemeSnapshot = {
    colorScheme: RawColorScheme.Dark,
    contrast: RawContrastLevel.High,
    reducedMotion: true,
    reducedTransparency: false,
    accentRgba: 0x007a_ffff,
    fontScaleX1000: 1250,
    scaleFactorX100: 200,
  };
  locale: LocaleSnapshot = {
    tag: 'de-DE',
    language: 'de',
    region: 'DE',
    textDirection: TextDirection.Ltr,
    uses24hClock: true,
    timezone: 'Europe/Berlin',
  };

  private readonly channels = new Set<_nv.NvEventChannel<NvRawHostEvent>>();
  private readonly retained = new Map<number, NvRawHostEvent>();
  readonly maxBuffer: number;
  disposedCount = 0;

  constructor(maxBuffer = 0) {
    this.maxBuffer = maxBuffer;
  }

  get activeSubscribers(): number {
    return this.channels.size;
  }

  invokeSync(serviceId: number, methodId: number, _request: Uint8Array): Uint8Array {
    if (serviceId !== SystemEnvClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === SystemEnvMethods.getTheme) {
      encodeRawThemeSnapshotWire(w, this.theme);
    } else if (methodId === SystemEnvMethods.getLocale) {
      encodeLocaleSnapshotWire(w, this.locale);
    } else {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
    return w.toBytes();
  }

  async invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: { signal?: AbortSignal },
  ): Promise<Uint8Array> {
    if (options?.signal?.aborted) {
      throw new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted');
    }
    return this.invokeSync(serviceId, methodId, request);
  }

  events(serviceId: number, signal?: AbortSignal): _nv.NvEventChannel<NvRawHostEvent> {
    let ch!: _nv.NvEventChannel<NvRawHostEvent>;
    ch = new _nv.NvEventChannel<NvRawHostEvent>(
      () => {
        if (this.channels.delete(ch)) {
          this.disposedCount += 1;
        }
      },
      signal,
      { maxBuffer: this.maxBuffer },
    );
    if (serviceId === SystemEnvClient.SERVICE_ID && !signal?.aborted) {
      this.channels.add(ch);
      for (const ev of this.retained.values()) {
        ch.push(ev);
      }
    }
    return ch;
  }

  emitRaw(eventId: number, payload: Uint8Array, retained = true): void {
    const flags = retained ? _nv.NV_DIRECT_EVENT_FLAG_RETAINED : 0;
    const ev: NvRawHostEvent = {
      serviceId: SystemEnvClient.SERVICE_ID,
      eventId,
      flags,
      payload,
    };
    if (retained) this.retained.set(eventId, ev);
    for (const ch of [...this.channels]) {
      ch.push(ev);
    }
  }

  emitTheme(snapshot: RawThemeSnapshot, retained = true): void {
    const w = new _nv.WireWriter();
    encodeRawThemeSnapshotWire(w, snapshot);
    this.emitRaw(SystemEnvEvents.themeChanged, w.toBytes(), retained);
  }

  emitLocale(locale: LocaleSnapshot, retained = true): void {
    const w = new _nv.WireWriter();
    encodeLocaleSnapshotWire(w, locale);
    this.emitRaw(SystemEnvEvents.localeChanged, w.toBytes(), retained);
  }

  closeAll(): void {
    for (const ch of [...this.channels]) {
      ch.close();
    }
  }
}

test('SystemEnvClient.fromHost calls browser host in process and bridges web events to transport', async () => {
  const tx = new MemorySystemEnvTransport();
  const eventsBridge: HybridSystemEnvEvents = {
    themeChanged(snapshot: RawThemeSnapshot): number {
      tx.emitTheme(snapshot);
      return _nv.ModStatus.Ok;
    },
    localeChanged(locale: LocaleSnapshot): number {
      tx.emitLocale(locale);
      return _nv.ModStatus.Ok;
    },
  };
  const host = createSystemEnvHost(eventsBridge, {
    ..._nv.ModStatus,
    fail(code: _nv.ModStatus, message: string): _nv.HostError {
      return Object.assign(new Error(message), { code });
    },
    fromDomError(err: unknown, fallback: _nv.ModStatus): _nv.HostError {
      return Object.assign(new Error(String(err)), { code: fallback });
    },
    utf8ByteLen: _nv.utf8ByteLen,
    ownedSession: _nv.ownedSession,
  });

  const inProcess = SystemEnvClient.fromProvider(host, tx);
  const theme = inProcess.getTheme();
  assert.ok(theme.colorScheme === RawColorScheme.Light || theme.colorScheme === RawColorScheme.Dark);
  assert.ok(theme.fontScaleX1000 >= 500 && theme.fontScaleX1000 <= 3500);
  const loc = inProcess.getLocale();
  assert.ok(loc.language.length > 0);
  assert.ok(loc.timezone.length > 0);

  // Trigger bridged web host event and verify it arrives directly on `SystemEnvClient.fromProvider(host, tx)`.
  const ac = new AbortController();
  const iter = inProcess.themeChanged(ac.signal)[Symbol.asyncIterator]();
  eventsBridge.themeChanged({ ...theme, colorScheme: RawColorScheme.Dark });
  const first = await iter.next();
  assert.equal(first.done, false);
  assert.equal(first.value.snapshot.colorScheme, RawColorScheme.Dark);
  ac.abort();
  const end = await iter.next();
  assert.equal(end.done, true);
  assert.equal(tx.activeSubscribers, 0);

  host.dispose?.();
});

test('SystemEnvClient AsyncIterable supports multi-subscriber, retained replay, AbortSignal, early break, and malformed resilience', async () => {
  const tx = new MemorySystemEnvTransport();
  const client = SystemEnvClient.fromTransport(tx);

  assert.equal(client.getTheme().colorScheme, RawColorScheme.Dark);
  assert.equal(client.getLocale().tag, 'de-DE');

  // Seed retained event before subscribing.
  tx.emitTheme({
    colorScheme: RawColorScheme.Dark,
    contrast: RawContrastLevel.Standard,
    reducedMotion: false,
    reducedTransparency: false,
    accentRgba: 0x1122_33ff,
    fontScaleX1000: 1100,
    scaleFactorX100: 200,
  });

  const seenA: RawColorScheme[] = [];
  const seenB: RawColorScheme[] = [];
  const seenLoc: string[] = [];

  const acB = new AbortController();
  const pA = (async () => {
    for await (const ev of client.themeChanged()) {
      seenA.push(ev.snapshot.colorScheme);
      if (seenA.length === 1) break; // Early `break` unsubscribes A while B continues.
    }
  })();
  const pB = (async () => {
    for await (const ev of client.themeChanged(acB.signal)) {
      seenB.push(ev.snapshot.colorScheme);
      if (seenB.length === 3) acB.abort();
    }
  })();
  const pLoc = (async () => {
    for await (const ev of client.localeChanged()) {
      seenLoc.push(ev.locale.tag);
      if (seenLoc.length === 1) break;
    }
  })();

  assert.equal(tx.activeSubscribers, 3);

  // Malformed payload is skipped cleanly without terminating the AsyncIterable.
  tx.emitRaw(SystemEnvEvents.themeChanged, new Uint8Array([99, 0]), false);
  tx.emitTheme({
    colorScheme: RawColorScheme.Light,
    contrast: RawContrastLevel.High,
    reducedMotion: true,
    reducedTransparency: false,
    accentRgba: 0x4455_66ff,
    fontScaleX1000: 1200,
    scaleFactorX100: 200,
  }, false);
  tx.emitLocale({
    tag: 'ar-EG',
    language: 'ar',
    region: 'EG',
    textDirection: TextDirection.Rtl,
    uses24hClock: true,
    timezone: 'Africa/Cairo',
  });
  tx.emitTheme({
    colorScheme: RawColorScheme.Unspecified,
    contrast: RawContrastLevel.Standard,
    reducedMotion: false,
    reducedTransparency: false,
    accentRgba: 0x7788_99ff,
    fontScaleX1000: 1300,
    scaleFactorX100: 200,
  }, false);

  await Promise.all([pA, pB, pLoc]);

  assert.deepEqual(seenA, [RawColorScheme.Dark]);
  assert.deepEqual(seenB, [RawColorScheme.Dark, RawColorScheme.Light, RawColorScheme.Unspecified]);
  assert.deepEqual(seenLoc, ['ar-EG']);
  assert.equal(tx.activeSubscribers, 0);
  assert.equal(tx.disposedCount, 3);
});

test('NvEventChannel bounded maxBuffer drops oldest under burst backpressure and cleans up AbortSignal listeners', async () => {
  const ac = new AbortController();
  let disposed = 0;
  const ch = new _nv.NvEventChannel<number>(() => { disposed += 1; }, ac.signal, { maxBuffer: 2 });

  for (let i = 1; i <= 5; i += 1) {
    ch.push(i);
  }
  assert.equal(ch.droppedCount, 3);
  assert.equal(ch.bufferedCount, 2);

  const received: number[] = [];
  for await (const v of ch) {
    received.push(v);
    if (received.length === 2) break;
  }
  assert.deepEqual(received, [4, 5]);
  assert.equal(disposed, 1);
  // Aborting after early-break close must be an idempotent no-op.
  ac.abort();
  assert.equal(disposed, 1);

  // Stress: 500 subscribe/close cycles sharing one long-lived AbortSignal must remove listeners cleanly.
  const sharedAc = new AbortController();
  let stressDisposed = 0;
  for (let i = 0; i < 500; i += 1) {
    const c = new _nv.NvEventChannel<number>(() => { stressDisposed += 1; }, sharedAc.signal, { maxBuffer: 4 });
    c.push(i);
    c.close();
  }
  assert.equal(stressDisposed, 500);
  sharedAc.abort();
  assert.equal(stressDisposed, 500);
});

test('SystemEnvClient.fromTransport over live Node-API libnv_runtime + libnv_os_modules native OS theme/locale and retained push events', async (t) => {
  if (!_nv.loadNapiAddon()) {
    t.skip('nv_host_napi.node not built; run `node packages/core/host-ts/napi/build.mjs`');
    return;
  }
  const rtPath = _nv.resolveRuntimeLibraryPath();
  if (!rtPath) {
    t.skip('libnv_runtime not built; run `cargo build -p nativeview-runtime-cdylib`');
    return;
  }
  const here = dirname(fileURLToPath(import.meta.url));
  const ext = process.platform === 'darwin' ? 'dylib' : process.platform === 'win32' ? 'dll' : 'so';
  const prefix = process.platform === 'win32' ? '' : 'lib';
  const osModCandidates = [
    process.env.NV_OS_MODULES_LIB,
    resolve(here, `../../../../../target/os-modules-build/${prefix}nv_os_modules.${ext}`),
    resolve(here, `../../../../../target/release/${prefix}nv_os_modules.${ext}`),
    resolve(here, `../../../../../target/debug/${prefix}nv_os_modules.${ext}`),
  ].filter((p): p is string => typeof p === 'string' && p.length > 0);
  const osModPath = osModCandidates.find((p) => existsSync(p));
  if (!osModPath) {
    t.skip('libnv_os_modules not built; set NV_OS_MODULES_LIB or build cxx/os-modules');
    return;
  }

  const session = _nv.NapiRuntimeSession.open(rtPath);
  const osMods = session.attachOsModules(osModPath, { watchSystemEnv: true });
  const tx = session.createTransport(4104n);
  const client = SystemEnvClient.fromTransport(tx);

  try {
    const theme = client.getTheme();
    assert.ok(theme.fontScaleX1000 >= 500 && theme.fontScaleX1000 <= 3500);
    assert.ok(theme.scaleFactorX100 >= 50 && theme.scaleFactorX100 <= 800);
    assert.notEqual(theme.accentRgba, 0);

    const locale = client.getLocale();
    assert.ok(locale.tag.length > 0);
    assert.ok(locale.language.length > 0);

    // Retained `themeChanged` and `localeChanged` snapshots seeded by OS watcher arrive over
    // DirectEventHub -> NvOwnedBuf -> zero-copy external ArrayBuffer.
    const ac = new AbortController();
    const themeIter = client.themeChanged(ac.signal)[Symbol.asyncIterator]();
    const firstTheme = await themeIter.next();
    assert.equal(firstTheme.done, false);
    assert.equal(firstTheme.value.snapshot.colorScheme, theme.colorScheme);
    assert.equal(firstTheme.value.snapshot.fontScaleX1000, theme.fontScaleX1000);

    const locIter = client.localeChanged(ac.signal)[Symbol.asyncIterator]();
    const firstLoc = await locIter.next();
    assert.equal(firstLoc.done, false);
    assert.equal(firstLoc.value.locale.tag, locale.tag);
    ac.abort();
  } finally {
    tx.dispose();
    osMods.dispose();
    session.dispose();
  }
});
