import { createHybridHostRuntime, NvServiceRegistry, type HybridHostRuntime, type NvServiceTransport } from '@nativeview/host';
import { LinkingClient, type HybridLinkingEvents, type LinkingProvider } from '../web/ts/linking_hybrid.generated.ts';
import { createLinkingHost } from '../web/js/host.js';

export * from '../ts/nv_linking_tables.generated.ts';
export * from '../web/ts/linking_hybrid.generated.ts';
/** The browser `LinkingProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createLinkingHost };

const noopEvents: HybridLinkingEvents = { urlReceived: () => 0 };

/** Registers the browser `LinkingProvider` as the default in-process provider for `new LinkingClient()`. */
export function registerBrowserLinkingProvider(
  events: HybridLinkingEvents = noopEvents,
  rt: HybridHostRuntime = createHybridHostRuntime(),
): LinkingProvider {
  const provider = createLinkingHost(events, rt);
  NvServiceRegistry.registerProvider(LinkingClient.SERVICE_ID, provider);
  return provider;
}

/** Creates an in-process `LinkingClient` backed by `createLinkingHost` (zero FFI hop). */
export function createBrowserLinkingClient(
  events: HybridLinkingEvents = noopEvents,
  eventTransport: NvServiceTransport | null = null,
  rt: HybridHostRuntime = createHybridHostRuntime(),
): LinkingClient {
  return LinkingClient.fromProvider(createLinkingHost(events, rt), eventTransport);
}
