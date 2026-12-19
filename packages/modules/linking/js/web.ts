import {
  createHybridHostRuntime,
  ModStatus,
  NvLocalEventHub,
  NvServiceRegistry,
  type HybridHostRuntime,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  LinkingClient,
  LinkingEvents,
  type HybridLinkingEvents,
  type LinkingProvider,
} from '../web/ts/linking_hybrid.generated.ts';
import { createLinkingHost } from '../web/js/host.js';

export * from '../ts/nv_linking_tables.generated.ts';
export * from '../web/ts/linking_hybrid.generated.ts';
/** The browser `LinkingProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createLinkingHost };

const noopEvents: HybridLinkingEvents = { urlReceived: () => 0 };

interface DefaultBrowserLinking {
  readonly host: LinkingProvider;
  readonly hub: NvLocalEventHub;
}

let _defaultBrowserLinking: DefaultBrowserLinking | null = null;

function createWiredBrowserLinking(rt: HybridHostRuntime = createHybridHostRuntime()): DefaultBrowserLinking {
  const hub = new NvLocalEventHub();
  const host = createLinkingHost(
    {
      urlReceived: () => {
        hub.emit(LinkingClient.SERVICE_ID, LinkingEvents.urlReceived, 0, new Uint8Array(0));
        return ModStatus.Ok;
      },
    },
    rt,
  );
  return { host, hub };
}

function ensureDefaultBrowserLinking(): DefaultBrowserLinking {
  if (!_defaultBrowserLinking) {
    _defaultBrowserLinking = createWiredBrowserLinking();
  }
  return _defaultBrowserLinking;
}

/** Registers the browser `LinkingProvider` as the default in-process provider for `new LinkingClient()`. */
export function registerBrowserLinkingProvider(
  events?: HybridLinkingEvents,
  rt: HybridHostRuntime = createHybridHostRuntime(),
): LinkingProvider {
  if (events) {
    const provider = createLinkingHost(events, rt);
    NvServiceRegistry.registerProvider(LinkingClient.SERVICE_ID, provider);
    return provider;
  }
  const wired = createWiredBrowserLinking(rt);
  NvServiceRegistry.registerProvider(LinkingClient.SERVICE_ID, wired.host);
  NvServiceRegistry.registerEventTransport(LinkingClient.SERVICE_ID, wired.hub);
  return wired.host;
}

/** Creates an in-process `LinkingClient` backed by `createLinkingHost` (zero FFI hop). */
export function createBrowserLinkingClient(
  events: HybridLinkingEvents = noopEvents,
  eventTransport: NvServiceTransport | null = null,
  rt: HybridHostRuntime = createHybridHostRuntime(),
): LinkingClient {
  return LinkingClient.fromProvider(createLinkingHost(events, rt), eventTransport);
}

NvServiceRegistry.registerDefaultProviderFactory(
  LinkingClient.SERVICE_ID,
  () => ensureDefaultBrowserLinking().host,
);
NvServiceRegistry.registerDefaultEventTransportFactory(
  LinkingClient.SERVICE_ID,
  () => ensureDefaultBrowserLinking().hub,
);
