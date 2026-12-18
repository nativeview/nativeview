import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  createSystemEnvHost,
  encodeRawThemeSnapshotWire,
  RawColorScheme,
  RawContrastLevel,
  SystemEnvClient,
  SystemEnvEvents,
  type RawThemeSnapshot,
} from '../../js/index.ts';

/** Minimal event-capable transport for standalone execution (in apps, use the runtime transport). */
class ExampleSystemEnvTransport implements NvServiceTransport {
  private readonly channels = new Set<_nv.NvEventChannel<NvRawHostEvent>>();

  invokeSync(): Uint8Array {
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'use in-process host');
  }

  async invokeAsync(): Promise<Uint8Array> {
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'use in-process host');
  }

  events(_serviceId: number, signal?: AbortSignal): AsyncIterable<NvRawHostEvent> {
    let ch!: _nv.NvEventChannel<NvRawHostEvent>;
    ch = new _nv.NvEventChannel<NvRawHostEvent>(() => this.channels.delete(ch), signal);
    this.channels.add(ch);
    return ch;
  }

  pushTheme(snapshot: RawThemeSnapshot): void {
    const w = new _nv.WireWriter();
    encodeRawThemeSnapshotWire(w, snapshot);
    const ev: NvRawHostEvent = {
      serviceId: SystemEnvClient.SERVICE_ID,
      eventId: SystemEnvEvents.themeChanged,
      flags: _nv.NV_DIRECT_EVENT_FLAG_RETAINED,
      payload: w.toBytes(),
    };
    for (const ch of this.channels) ch.push(ev);
  }
}

async function main(): Promise<void> {
  // Register the web provider and event transport at app startup.
  const host = createSystemEnvHost(
    { themeChanged: () => _nv.ModStatus.Ok, localeChanged: () => _nv.ModStatus.Ok },
    {
      ..._nv.ModStatus,
      fail: (code, msg) => Object.assign(new Error(msg), { code }),
      fromDomError: (err, fallback) => Object.assign(new Error(String(err)), { code: fallback }),
      utf8ByteLen: _nv.utf8ByteLen,
      ownedSession: _nv.ownedSession,
    },
  );
  const transport = new ExampleSystemEnvTransport();
  _nv.NvServiceRegistry.registerProvider(SystemEnvClient.SERVICE_ID, host);
  _nv.NvServiceRegistry.setDefaultTransport(transport);

  // #region quickstart
  const systemEnv = new SystemEnvClient();
  const locale = systemEnv.getLocale();
  const ac = new AbortController();
  const got: RawColorScheme[] = [];

  const consumer = (async () => {
    for await (const ev of systemEnv.themeChanged(ac.signal)) {
      got.push(ev.snapshot.colorScheme);
      ac.abort();
    }
  })();
  // #endregion quickstart

  if (!locale.language) throw new Error('expected locale language');
  transport.pushTheme({
    colorScheme: RawColorScheme.Dark,
    contrast: RawContrastLevel.High,
    reducedMotion: true,
    reducedTransparency: false,
    accentRgba: 0x007a_ffff,
    fontScaleX1000: 1200,
    scaleFactorX100: 200,
  });
  await consumer;
  host.dispose?.();

  if (got.length !== 1 || got[0] !== RawColorScheme.Dark) {
    throw new Error(`unexpected theme events: ${JSON.stringify(got)}`);
  }
  console.log(`TypeScript SystemEnvClient example passed: locale=${locale.tag}`);
}

await main();
