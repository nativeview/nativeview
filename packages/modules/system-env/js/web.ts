import { createHybridHostRuntime, NvLocalEventHub, NvServiceRegistry, WireWriter } from '@nativeview/host';
import {
  SystemEnvClient,
  SystemEnvEvents,
  encodeLocaleSnapshotWire,
  encodeRawThemeSnapshotWire,
  type LocaleSnapshot,
  type RawThemeSnapshot,
  type SystemEnvProvider,
} from '../web/ts/system_env_hybrid.generated.ts';
import { createSystemEnvHost } from '../web/js/host.js';

export * from '../web/ts/system_env_hybrid.generated.ts';
/** The browser `SystemEnvProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createSystemEnvHost };

const RETAINED_EVENT_FLAG = 1;

interface DefaultBrowserSystemEnv {
  readonly host: SystemEnvProvider;
  readonly hub: NvLocalEventHub;
}

let _defaultBrowserSystemEnv: DefaultBrowserSystemEnv | null = null;

function createWiredBrowserSystemEnv(): DefaultBrowserSystemEnv {
  const hub = new NvLocalEventHub();
  const emitTheme = (snapshot: RawThemeSnapshot): number => {
    const w = new WireWriter();
    encodeRawThemeSnapshotWire(w, snapshot);
    hub.emit(SystemEnvClient.SERVICE_ID, SystemEnvEvents.themeChanged, RETAINED_EVENT_FLAG, w.toBytes());
    return 0;
  };
  const emitLocale = (snapshot: LocaleSnapshot): number => {
    const w = new WireWriter();
    encodeLocaleSnapshotWire(w, snapshot);
    hub.emit(SystemEnvClient.SERVICE_ID, SystemEnvEvents.localeChanged, RETAINED_EVENT_FLAG, w.toBytes());
    return 0;
  };
  const host = createSystemEnvHost(
    {
      themeChanged: emitTheme,
      localeChanged: emitLocale,
    },
    createHybridHostRuntime(),
  ) as unknown as SystemEnvProvider;
  emitTheme(host.getTheme());
  emitLocale(host.getLocale());
  return { host, hub };
}

function ensureDefaultBrowserSystemEnv(): DefaultBrowserSystemEnv {
  if (!_defaultBrowserSystemEnv) {
    _defaultBrowserSystemEnv = createWiredBrowserSystemEnv();
  }
  return _defaultBrowserSystemEnv;
}

/** Registers the browser `SystemEnvProvider` and its local event hub explicitly. */
export function registerBrowserSystemEnvProvider(): SystemEnvProvider {
  const wired = createWiredBrowserSystemEnv();
  NvServiceRegistry.registerProvider(SystemEnvClient.SERVICE_ID, wired.host);
  NvServiceRegistry.registerEventTransport(SystemEnvClient.SERVICE_ID, wired.hub);
  return wired.host;
}

NvServiceRegistry.registerDefaultProviderFactory(
  SystemEnvClient.SERVICE_ID,
  () => ensureDefaultBrowserSystemEnv().host,
);
NvServiceRegistry.registerDefaultEventTransportFactory(
  SystemEnvClient.SERVICE_ID,
  () => ensureDefaultBrowserSystemEnv().hub,
);
