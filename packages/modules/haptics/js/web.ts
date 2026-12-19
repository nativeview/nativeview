import { createHybridHostRuntime, NvServiceRegistry, type HybridHostRuntime } from '@nativeview/host';
import { HapticsClient, type HapticsProvider } from '../web/ts/haptics_hybrid.generated.ts';
import { createHapticsHost } from '../web/js/host.js';

export * from '../web/ts/haptics_hybrid.generated.ts';
/** The browser `HapticsProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createHapticsHost };

/** Registers the browser `HapticsProvider` as the default in-process provider for `new HapticsClient()`. */
export function registerBrowserHapticsProvider(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): HapticsProvider {
  const provider = createHapticsHost(undefined, rt);
  NvServiceRegistry.registerProvider(HapticsClient.SERVICE_ID, provider);
  return provider;
}

/** Creates an in-process `HapticsClient` backed by `createHapticsHost` (zero FFI hop). */
export function createBrowserHapticsClient(
  rt: HybridHostRuntime = createHybridHostRuntime(),
): HapticsClient {
  return HapticsClient.fromProvider(createHapticsHost(undefined, rt));
}

let _defaultHapticsHost: HapticsProvider | null = null;
NvServiceRegistry.registerDefaultProviderFactory(HapticsClient.SERVICE_ID, () => {
  if (!_defaultHapticsHost) {
    _defaultHapticsHost = createHapticsHost(undefined, createHybridHostRuntime());
  }
  return _defaultHapticsHost;
});
